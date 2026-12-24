//! A Reticulum node as `reticulumd` would set it up, on TCP interfaces.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rand_core::OsRng;
use rns_core::stamp::{AnnounceStampPolicy, PathRequestStampPolicy, StampCost};
use rns_transport::destination_stamp::AnnounceStampEmission;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::iface::{InterfaceSharedConfig, InterfaceTrafficSnapshot};
use rns_transport::transport::{
    InboundTrafficClass, LinkRequestStampSettings, Transport, TransportConfig,
};
use serde_json::{json, Value};

use crate::{logging, Res};

/// `reticulumd` gives TCP the Python bitrate guess and a 2% announce share.
const DEFAULT_PACING: (u64, u64) = (10_000_000, 2);
const OPEN_PACING: (u64, u64) = (1_000_000_000, 100);
const OPEN_BURST: f64 = 1e6;

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Stamps {
    /// Private mesh: nothing is stamped (docs/examples/network-stamps/private-mesh.toml).
    Off,
    /// The default profile with always_stamp_lrs = false.
    Default,
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Limits {
    /// As reticulumd sets TCP interfaces.
    Default,
    /// announce_cap 100, bitrate 1000000000, ic_pr_burst_freq(_new) 1000000.
    Open,
}

/// How a node connects. Every node needs at least one `--listen` or `--connect`.
#[derive(Clone, clap::Args)]
pub struct Net {
    /// Accept TCP connections here, for example 0.0.0.0:4242. May be repeated.
    #[arg(long, value_name = "ADDR:PORT")]
    pub listen: Vec<String>,
    /// Connect to this node over TCP. May be repeated.
    #[arg(long, value_name = "HOST:PORT")]
    pub connect: Vec<String>,
    #[arg(long, value_enum, default_value = "off")]
    pub stamps: Stamps,
    #[arg(long, value_enum, default_value = "default")]
    pub limits: Limits,
}

/// Announce stamps mined to `value`.
pub fn emission(value: f64) -> Res<AnnounceStampEmission> {
    let value = StampCost::from_cost(value).map_err(|error| format!("stamp value: {error:?}"))?;
    Ok(AnnounceStampEmission { value, ..Default::default() })
}

/// A transport without interfaces yet, so that nothing is asked of it before
/// it is ready. Its own identity is not the node's Twin or client identity, so
/// several of the client's personas can share one machine.
pub fn create(name: &str, net: &Net, relay: bool, stamps: Option<PathBuf>) -> Arc<Transport> {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    Arc::new(Transport::new(config(name, &identity, net, relay, stamps)))
}

/// Opens the interfaces.
pub async fn attach(transport: &Transport, net: &Net, relay: bool) -> Res<()> {
    if net.listen.is_empty() && net.connect.is_empty() {
        return Err("give --listen or --connect".into());
    }
    let pacing = if net.limits == Limits::Open { OPEN_PACING } else { DEFAULT_PACING };
    let burst = (net.limits == Limits::Open).then_some(OPEN_BURST);
    let shared = InterfaceSharedConfig {
        recursive_prs: relay.then_some(true),
        ic_pr_burst_freq: burst,
        ic_pr_burst_freq_new: burst,
        ..Default::default()
    };
    let manager = transport.iface_manager();
    for address in &net.listen {
        let (server, started) =
            TcpServer::new(address.clone(), manager.clone()).with_startup_result();
        {
            let mut guard = manager.lock().await;
            let iface = guard.spawn(server, TcpServer::spawn);
            guard.set_shared_config(iface, shared.clone());
            guard.set_announce_pacing(iface, pacing.0, pacing.1);
        }
        started.await??;
    }
    for address in &net.connect {
        let mut guard = manager.lock().await;
        let iface = guard.spawn(TcpClient::new(address.clone()), TcpClient::spawn);
        guard.set_shared_config(iface, shared.clone());
        guard.set_announce_pacing(iface, pacing.0, pacing.1);
    }
    Ok(())
}

/// `StampPolicyConfig::apply_to_transport` of `reticulumd` for the profile.
fn config(
    name: &str,
    identity: &PrivateIdentity,
    net: &Net,
    relay: bool,
    stamp_store: Option<PathBuf>,
) -> TransportConfig {
    let stamps = net.stamps == Stamps::Default;
    let mut config = TransportConfig::new(name, identity, true);
    config.set_transport_enabled(relay);
    config.set_announce_stamp_policy(AnnounceStampPolicy {
        required: StampCost::DESTINATION_COST,
        enforced: false,
    });
    config.set_path_request_stamp_policy(PathRequestStampPolicy {
        required: StampCost::PATH_REQUEST_COST,
        enforced: false,
    });
    config.set_announce_stamp_emission(stamps.then(AnnounceStampEmission::default));
    config.set_destination_stamp_store_path(stamp_store);
    config.set_path_request_stamp_emission(stamps.then_some(StampCost::PATH_REQUEST_VALUE));
    config.set_link_request_stamps(LinkRequestStampSettings {
        stamp_requests: stamps,
        always: false,
        enforced: false,
        timeout: Duration::from_secs(15),
    });
    config
}

/// What this node has done with the lookups it received since it started.
pub async fn traffic(transport: &Transport) -> Value {
    let all = transport.interface_traffic_snapshots().await;
    // A listener's counters already include those of the clients it accepted.
    let sum = |count: fn(&InterfaceTrafficSnapshot) -> u64| {
        all.iter().filter(|iface| iface.parent.is_none()).map(count).sum::<u64>()
    };
    let relayed = sum(|iface| iface.path_request_tx_count);
    let queues = transport.inbound_queue_snapshot().await;
    json!({
        "lookups_received": sum(|iface| iface.path_request_rx_count),
        "lookups_tried": logging::lookups_tried(),
        // One lookup goes out as a copy on each other interface that has budget.
        "copies_sent": relayed,
        "lookups_dropped_queue_full": queues.dropped(InboundTrafficClass::IngressLimited),
        "announces_received": sum(|iface| iface.announce_rx_count),
        "protocol_violations": sum(|iface| iface.protocol_violations),
        "received_bytes": sum(|iface| iface.rx_bytes),
        "sent_bytes": sum(|iface| iface.tx_bytes),
    })
}
