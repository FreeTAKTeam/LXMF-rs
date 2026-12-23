//! Hash-only lookup over two relays (LXMF-rs #858): client -> relay -> relay ->
//! owner on loopback TCP. Nothing is announced, the relays keep the default 2%
//! announce cap, and the lookups start together, so some are over a relay's
//! budget and have to get through on a retry.

use std::net::{Ipv4Addr, TcpListener};
use std::time::{Duration, Instant};

use rand_core::OsRng;
use rdo_core::lookup::{object_destination, Token};
use rdo_core::rns::{public_identity, register_object, resolve_object};
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::iface::InterfaceSharedConfig;
use rns_transport::transport::{Transport, TransportConfig};

const OBJECTS: usize = 4;
/// Well inside the 30 s a relay used to swallow every retry of a lookup that
/// it had not been able to send.
const TIMEOUT: Duration = Duration::from_secs(20);
/// What `reticulumd` sets for TCP: the Python guess and `ANNOUNCE_CAP`.
const TCP_PACING: (u64, u64) = (10_000_000, 2);

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("reserve port");
    listener.local_addr().expect("local addr").port()
}

async fn listen(transport: &Transport, port: u16) {
    let manager = transport.iface_manager();
    let mut guard = manager.lock().await;
    let server =
        guard.spawn(TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()), TcpServer::spawn);
    let searching = InterfaceSharedConfig { recursive_prs: Some(true), ..Default::default() };
    assert!(guard.set_shared_config(server, searching));
    assert!(guard.set_announce_pacing(server, TCP_PACING.0, TCP_PACING.1));
    drop(guard);
    // A client refused before the bind waits five seconds to dial again.
    tokio::time::sleep(Duration::from_millis(300)).await;
}

async fn dial(transport: &Transport, port: u16) {
    let manager = transport.iface_manager();
    let mut guard = manager.lock().await;
    let client = guard.spawn(TcpClient::new(format!("127.0.0.1:{port}")), TcpClient::spawn);
    assert!(guard.set_announce_pacing(client, TCP_PACING.0, TCP_PACING.1));
}

fn relay(name: &str) -> Transport {
    let mut config = TransportConfig::new(name, &PrivateIdentity::new_from_rand(OsRng), true);
    config.set_transport_enabled(true);
    Transport::new(config)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unannounced_objects_resolve_across_two_relays() {
    let (owner_port, far_port, near_port) = (free_port(), free_port(), free_port());
    let owner_identity = PrivateIdentity::new_from_rand(OsRng);
    let owner = Transport::new(TransportConfig::new("owner", &owner_identity, false));
    let mut wanted = Vec::with_capacity(OBJECTS);
    for index in 0..OBJECTS {
        let token: Token = [index as u8 + 1; 16];
        register_object(&owner, &owner_identity, &token).await;
        wanted.push(object_destination(&public_identity(owner_identity.as_identity()), &token));
    }
    listen(&owner, owner_port).await;
    let far = relay("relay-far");
    listen(&far, far_port).await;
    dial(&far, owner_port).await;
    let near = relay("relay-near");
    listen(&near, near_port).await;
    dial(&near, far_port).await;

    let client_identity = PrivateIdentity::new_from_rand(OsRng);
    let client = std::sync::Arc::new(Transport::new(TransportConfig::new(
        "client",
        &client_identity,
        false,
    )));
    dial(&client, near_port).await;
    // Let every hop connect: a request sent before that is lost, not delayed.
    tokio::time::sleep(Duration::from_secs(1)).await;

    let started = Instant::now();
    let mut lookups = Vec::with_capacity(OBJECTS);
    for object in wanted {
        let client = client.clone();
        lookups.push(tokio::spawn(async move { resolve_object(&client, &object, TIMEOUT).await }));
    }
    for lookup in lookups {
        let (binding, _) = lookup.await.expect("lookup task").expect("resolved over two relays");
        assert_eq!(binding.owner, public_identity(owner_identity.as_identity()));
    }
    assert!(started.elapsed() < TIMEOUT);

    for relay in [&near, &far] {
        for snapshot in relay.iface_manager().lock().await.traffic_snapshots() {
            assert_eq!(snapshot.protocol_violations, 0, "{:?}", snapshot.address);
        }
    }
}
