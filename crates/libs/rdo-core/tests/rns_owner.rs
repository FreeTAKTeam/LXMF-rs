//! RDO owner operations over real RNS: two transports on loopback TCP. The
//! client starts with only the object Destination. Every test runs under the
//! legacy binding v1 and under binding v2.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::net::{free_port, NetObject};
use common::*;
use rand_core::OsRng;
use rdo_core::rns::{call, public_identity, system_clock, OwnerService};
use rdo_core::{Request, Revision, Status};
use rns_transport::hash::AddressHash;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{Transport, TransportConfig};

const TIMEOUT: Duration = Duration::from_secs(20);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn v1_owner_operations_over_an_identified_link() {
    owner_operations(NetObject::v1()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn v2_owner_operations_over_an_identified_link() {
    owner_operations(NetObject::v2()).await;
}

async fn owner_operations(object: NetObject) {
    let NetObject { wanted, ref genesis, ref successor, .. } = object;
    let editor = PrivateIdentity::new_from_rand(OsRng);
    let reader = PrivateIdentity::new_from_rand(OsRng);
    let policy = Arc::new(FixturePolicy {
        reader: public_identity(reader.as_identity()),
        editor: public_identity(editor.as_identity()),
    });

    // Owner process.
    let port = free_port();
    let server =
        Arc::new(Transport::new(TransportConfig::new("rdo-owner", &object.identity, false)));
    let manager = server.iface_manager();
    manager
        .lock()
        .await
        .spawn(TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()), TcpServer::spawn);
    let destination = object.register(&server).await;
    let service = Arc::new(OwnerService::new(server.clone(), policy, system_clock));
    service.add(object.owner());
    let runner = service.clone();
    tokio::spawn(async move { runner.run().await });
    let announcer = server.clone();
    let app_data = object.app_data.clone();
    tokio::spawn(async move {
        loop {
            announcer.send_announce(&destination, app_data.as_deref()).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });

    // Client process: only the Destination is known.
    let client = Transport::new(TransportConfig::new("rdo-client", &editor, false));
    client
        .iface_manager()
        .lock()
        .await
        .spawn(TcpClient::new(format!("127.0.0.1:{port}")), TcpClient::spawn);
    let link = object.connect(&client, &editor, TIMEOUT).await;
    let now = system_clock();
    let read = call(&client, &link, &Request::read([1; 16], wanted, now + 60), TIMEOUT)
        .await
        .expect("read");
    assert_eq!(read.status, Status::Applied);
    assert_eq!(read.value.as_deref(), Some(genesis.bytes.as_slice()));

    let propose = Request::propose(
        [2; 16],
        wanted,
        genesis.id,
        successor.body.clone().expect("body"),
        now + 60,
    );
    let applied = call(&client, &link, &propose, TIMEOUT).await.expect("propose");
    assert_eq!(applied.status, Status::Applied);
    assert_eq!(applied.version, Some(successor.id), "deterministic owner signature");
    let retry = call(&client, &link, &propose, TIMEOUT).await.expect("retry");
    assert_eq!(retry, applied, "identical retry returns the retained result");
    let stale = Request::propose(
        [3; 16],
        wanted,
        genesis.id,
        successor.body.clone().expect("body"),
        now + 60,
    );
    let stale = call(&client, &link, &stale, TIMEOUT).await.expect("stale");
    assert_eq!((stale.status, stale.version), (Status::Stale, Some(successor.id)));

    // A reader, a separate client, may read but not mutate.
    let reader_client = Transport::new(TransportConfig::new("rdo-reader", &reader, false));
    reader_client
        .iface_manager()
        .lock()
        .await
        .spawn(TcpClient::new(format!("127.0.0.1:{port}")), TcpClient::spawn);
    let client = reader_client;
    let reader_link = object.connect(&client, &reader, TIMEOUT).await;
    let foreign = Request::propose(
        [4; 16],
        wanted,
        successor.id,
        genesis.body.clone().expect("body"),
        now + 60,
    );
    let denied = call(&client, &reader_link, &foreign, TIMEOUT).await.expect("foreign");
    assert_eq!((denied.status, denied.version, denied.value), (Status::NotAuthorized, None, None));
    let replica = call(&client, &reader_link, &Request::read([5; 16], wanted, now + 60), TIMEOUT)
        .await
        .expect("reader read");
    let replica_bytes = replica.value.expect("signed revision");
    assert_eq!(service.owner(&wanted).expect("owner").lock().expect("lock").history().len(), 2);

    // Offline replica: the owner's signature alone validates the cached copy.
    drop(service);
    let cached = Revision::verify(&replica_bytes, &object.key()).expect("offline read");
    assert_eq!(cached.id, successor.id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn v1_resolves_an_object_whose_announce_arrived_before_the_lookup() {
    resolves_from_an_earlier_announce(NetObject::v1()).await;
}

/// The announce carries a payload that v2 says to ignore.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn v2_resolves_an_object_whose_announce_arrived_before_the_lookup() {
    let object = NetObject { app_data: Some(b"ignored".to_vec()), ..NetObject::v2() };
    resolves_from_an_earlier_announce(object).await;
}

async fn resolves_from_an_earlier_announce(object: NetObject) {
    let port = free_port();
    let server =
        Arc::new(Transport::new(TransportConfig::new("rdo-owner", &object.identity, false)));
    let manager = server.iface_manager();
    manager
        .lock()
        .await
        .spawn(TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()), TcpServer::spawn);
    let destination = object.register(&server).await;

    let client = Transport::new(TransportConfig::new(
        "rdo-client",
        &PrivateIdentity::new_from_rand(OsRng),
        false,
    ));
    let iface = client
        .iface_manager()
        .lock()
        .await
        .spawn(TcpClient::new(format!("127.0.0.1:{port}")), TcpClient::spawn);
    let mut announces = client.recv_announces().await;
    let hash = AddressHash::new(object.wanted);
    tokio::time::timeout(TIMEOUT, async {
        loop {
            server.send_announce(&destination, object.app_data.as_deref()).await;
            let seen = tokio::time::timeout(Duration::from_millis(500), async {
                while let Ok(event) = announces.recv().await {
                    if event.destination.lock().await.desc.address_hash == hash {
                        return;
                    }
                }
            });
            if seen.await.is_ok() {
                return;
            }
        }
    })
    .await
    .expect("announce reaches the client");

    // The announce arrived before the lookup; with the link cut, no path
    // request can be answered, so only the already-received announce helps.
    assert!(client.stop_interface(iface).await);
    object.resolve(&client, Duration::from_secs(3)).await;
}
