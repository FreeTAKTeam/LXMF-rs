//! The network under test: client -> relay-near -> relay-far -> owner on
//! loopback TCP, configured with the calls `reticulumd` makes.

use std::net::{Ipv4Addr, TcpListener as StdTcpListener};
use std::sync::Arc;
use std::time::Duration;

use rand_core::OsRng;
use rns_core::stamp::{AnnounceStampPolicy, PathRequestStampPolicy, StampCost};
use rns_transport::destination_stamp::AnnounceStampEmission;
use rns_transport::hash::AddressHash;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::iface::{InterfaceSharedConfig, InterfaceTrafficSnapshot};
use rns_transport::transport::{
    InboundTrafficClass, LinkRequestStampSettings, Transport, TransportConfig,
};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::{drops, Case, Res};

pub const NEAR: &str = "relay-near";
pub const FAR: &str = "relay-far";

/// One node; `uplink` is the interface it dialled towards the owner.
pub struct Node {
    pub name: &'static str,
    pub identity: PrivateIdentity,
    pub transport: Arc<Transport>,
    /// Bitrate and `announce_cap` of each interface.
    pacing: (u64, u64),
    uplink: Option<AddressHash>,
}

impl Node {
    /// `StampPolicyConfig::apply_to_transport` of `reticulumd` for
    /// `docs/examples/network-stamps/private-mesh.toml` (`stamps` false), or
    /// for the default profile with `always_stamp_lrs = false`.
    pub fn new(name: &'static str, case: &Case, relay: bool) -> Self {
        let stamps = case.stamps;
        let identity = PrivateIdentity::new_from_rand(OsRng);
        let mut config = TransportConfig::new(name, &identity, true);
        config.set_transport_enabled(relay);
        config.set_path_request_timeout_secs(case.relay_wait);
        config.set_announce_stamp_policy(AnnounceStampPolicy {
            required: StampCost::DESTINATION_COST,
            enforced: false,
        });
        config.set_path_request_stamp_policy(PathRequestStampPolicy {
            required: StampCost::PATH_REQUEST_COST,
            enforced: false,
        });
        config.set_announce_stamp_emission(stamps.then(AnnounceStampEmission::default));
        config.set_path_request_stamp_emission(stamps.then_some(StampCost::PATH_REQUEST_VALUE));
        config.set_link_request_stamps(LinkRequestStampSettings {
            stamp_requests: stamps,
            always: false,
            enforced: false,
            timeout: Duration::from_secs(15),
        });
        let transport = Arc::new(Transport::new(config));
        Self { name, identity, transport, pacing: (case.bitrate, case.cap), uplink: None }
    }

    async fn listen(&self, shared: &InterfaceSharedConfig) -> Res<u16> {
        let port = StdTcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
        let manager = self.transport.iface_manager();
        let (server, started) =
            TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()).with_startup_result();
        {
            let mut guard = manager.lock().await;
            let address = guard.spawn(server, TcpServer::spawn);
            guard.set_shared_config(address, shared.clone());
            guard.set_announce_pacing(address, self.pacing.0, self.pacing.1);
        }
        // A client refused before the bind waits five seconds to dial again.
        started.await??;
        Ok(port)
    }

    pub async fn dial(&mut self, port: u16, shared: &InterfaceSharedConfig) {
        let manager = self.transport.iface_manager();
        let mut guard = manager.lock().await;
        let address = guard.spawn(TcpClient::new(format!("127.0.0.1:{port}")), TcpClient::spawn);
        guard.set_shared_config(address, shared.clone());
        guard.set_announce_pacing(address, self.pacing.0, self.pacing.1);
        self.uplink = Some(address);
    }

    pub async fn requests_sent(&self) -> u64 {
        self.traffic().await.1
    }

    /// Every interface, and the path requests sent towards the owner.
    async fn traffic(&self) -> (Vec<InterfaceTrafficSnapshot>, u64) {
        let all = self.transport.interface_traffic_snapshots().await;
        let sent = all
            .iter()
            .filter(|iface| Some(iface.address) == self.uplink)
            .map(|iface| iface.path_request_tx_count)
            .sum();
        (all, sent)
    }

    /// What this node did with the path requests it received. On a relay,
    /// `waiting` is the remainder: a request for this hash was still thought to
    /// be on its way, or the relay already knew the path.
    pub async fn report(&self) -> Value {
        let (all, sent) = self.traffic().await;
        // A listener's counters already include those of the clients it accepted.
        let sum = |count: fn(&InterfaceTrafficSnapshot) -> u64| {
            all.iter().filter(|iface| iface.parent.is_none()).map(count).sum::<u64>()
        };
        let received = sum(|iface| iface.path_request_rx_count);
        let queues = self.transport.inbound_queue_snapshot().await;
        let limited = queues.dropped(InboundTrafficClass::IngressLimited);
        let seen = drops::of(self.name);
        json!({
            "received": received,
            "relayed": sent,
            "queue_full": limited,
            "queue_full_other": queues.dropped.iter().sum::<u64>() - limited,
            // Tried, but the uplink's announce budget (or full queue) refused it.
            "over_budget": seen.tried.saturating_sub(sent),
            "capped": seen.capped,
            "waiting": received.saturating_sub(limited + seen.tried + seen.capped),
            "violations": sum(|iface| iface.protocol_violations),
        })
    }
}

pub struct Network {
    pub client: Node,
    pub near: Node,
    pub far: Node,
    pub owner: Node,
    pub near_port: u16,
}

impl Network {
    pub async fn start(case: &Case) -> Res<Self> {
        let plain = case.shared_config();
        let relayed =
            InterfaceSharedConfig { recursive_prs: Some(case.recursive), ..plain.clone() };
        let owner = Node::new("owner", case, false);
        let mut far = Node::new(FAR, case, true);
        let mut near = Node::new(NEAR, case, true);
        let mut client = Node::new("client", case, false);

        far.dial(owner.listen(&plain).await?, &relayed).await;
        let mut far_port = far.listen(&relayed).await?;
        if case.rtt_ms > 0 {
            far_port = delay_proxy(far_port, Duration::from_millis(case.rtt_ms) / 2).await?;
        }
        near.dial(far_port, &relayed).await;
        let near_port = near.listen(&relayed).await?;
        client.dial(near_port, &plain).await;
        // Let every hop connect: a request sent before that is lost, not delayed.
        tokio::time::sleep(Duration::from_secs(1)).await;
        Ok(Self { client, near, far, owner, near_port })
    }
}

/// Forwards TCP both ways, holding every chunk for `one_way`. Chunks overlap
/// in flight, so this adds delay without limiting bandwidth.
async fn delay_proxy(target: u16, one_way: Duration) -> Res<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        while let Ok((inbound, _)) = listener.accept().await {
            let outbound = match TcpStream::connect((Ipv4Addr::LOCALHOST, target)).await {
                Ok(outbound) => outbound,
                Err(error) => {
                    eprintln!("delay proxy could not reach port {target}: {error}");
                    continue;
                }
            };
            if let Err(error) = inbound.set_nodelay(true).and(outbound.set_nodelay(true)) {
                eprintln!("delay proxy runs without TCP no-delay: {error}");
            }
            let (in_read, in_write) = inbound.into_split();
            let (out_read, out_write) = outbound.into_split();
            tokio::spawn(delay(in_read, out_write, one_way));
            tokio::spawn(delay(out_read, in_write, one_way));
        }
    });
    Ok(port)
}

async fn delay(
    mut from: impl AsyncReadExt + Unpin + Send + 'static,
    mut to: impl AsyncWriteExt + Unpin,
    one_way: Duration,
) {
    let (sender, mut chunks) = mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
    tokio::spawn(async move {
        let mut buffer = vec![0; 65_536];
        while let Ok(length @ 1..) = from.read(&mut buffer).await {
            if sender.send((Instant::now() + one_way, buffer[..length].to_vec())).is_err() {
                break;
            }
        }
    });
    while let Some((due, chunk)) = chunks.recv().await {
        tokio::time::sleep_until(due).await;
        if to.write_all(&chunk).await.is_err() {
            break;
        }
    }
}
