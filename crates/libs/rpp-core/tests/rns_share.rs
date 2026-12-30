//! REM/RCH sharing over real RNS: publish, Offer to one peer, verified fetch;
//! a peer that was not offered the Package is refused.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use rand_core::OsRng;
use rdo_core::cbor::Value;
use rdo_core::rns::{call, open_object_link, resolve_object};
use rdo_core::{Request, Status};
use rns_transport::destination::link::{unpack_response_envelope, Link};
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::packet::PacketContext;
use rns_transport::transport::{Transport, TransportConfig};
use rpp_core::control::OfferDecision;
use rpp_core::manifest::OwnerBinding;
use rpp_core::publication::Publication;
use rpp_core::receiver::{Pull, PullConfig};
use rpp_core::rns::{public_identity, system_clock};
use rpp_core::rns_share::ShareNode;
use rpp_core::store::FsStore;
use rpp_core::RppError;
use tokio::sync::Mutex;

const TIMEOUT: Duration = Duration::from_secs(20);

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("port");
    listener.local_addr().expect("addr").port()
}

async fn node(
    name: &str,
    port: u16,
    server: bool,
    replay_dir: Option<&std::path::Path>,
) -> (
    Arc<ShareNode>,
    PrivateIdentity,
    tokio::sync::mpsc::UnboundedReceiver<rpp_core::rns_share::ReceivedOffer>,
) {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let transport = Arc::new(Transport::new(TransportConfig::new(name, &identity, server)));
    let manager = transport.iface_manager();
    if server {
        manager
            .lock()
            .await
            .spawn(TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()), TcpServer::spawn);
    } else {
        manager.lock().await.spawn(TcpClient::new(format!("127.0.0.1:{port}")), TcpClient::spawn);
    }
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let on_offer = move |offer| {
        let _ = tx.send(offer);
    };
    let node = match replay_dir {
        Some(dir) => ShareNode::start_with_replay_dir(
            transport,
            identity.clone(),
            system_clock,
            dir,
            on_offer,
        )
        .await
        .expect("replay state"),
        None => ShareNode::start(transport, identity.clone(), system_clock, on_offer).await,
    };
    (node, identity, rx)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offered_peer_fetches_a_verified_file_and_others_are_refused() {
    let port = free_port();
    let replays = tempfile::tempdir().expect("replay dir");
    let (sent, received) = (replays.path().join("a"), replays.path().join("b"));
    let (sender, _, _) = node("share-a", port, true, Some(&sent)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (receiver, receiver_identity, mut offers) =
        node("share-b", port, false, Some(&received)).await;
    let (outsider, _, _) = node("share-c", port, false, None).await;
    tokio::time::sleep(Duration::from_secs(1)).await;

    let dir = tempfile::tempdir().expect("dir");
    let source = dir.path().join("plan.pdf");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&source, &data).expect("source");
    let shared =
        sender.publish_file(&source, "plan.pdf", Some("application/pdf")).await.expect("publish");

    let inbox = ShareNode::inbox_of(*receiver_identity.as_identity());
    let decision = sender.offer(&shared, receiver.me(), inbox, TIMEOUT).await.expect("offer");
    assert_eq!(decision, OfferDecision::Defer, "the operator decides later");
    let offer =
        tokio::time::timeout(TIMEOUT, offers.recv()).await.expect("offer event").expect("offer");
    assert_eq!(offer.sender, sender.me());

    let store = tempfile::tempdir().expect("store");
    let fetched =
        receiver.fetch(offer.package_destination, store.path(), TIMEOUT).await.expect("fetch");
    assert_eq!(fetched.name, "plan.pdf");
    assert_eq!(fetched.media_type.as_deref(), Some("application/pdf"));
    assert_eq!(std::fs::read(&fetched.path).expect("file"), data);
    let records = |file: std::path::PathBuf| std::fs::metadata(file).map_or(0, |m| m.len());
    assert!(records(sent.join("publisher.replay")) > 32, "served pulls survive a restart");
    assert!(records(received.join("inbox.replay")) > 32, "answered Offers survive a restart");

    let other = tempfile::tempdir().expect("store");
    let refused = outsider.fetch(offer.package_destination, other.path(), TIMEOUT).await;
    assert!(matches!(refused, Err(RppError::NotAuthorized)), "{refused:?}");
}

#[tokio::test]
async fn inbox_announce_advertises_the_exact_offer_destination_after_interface_start() {
    use rns_transport::destination::DestinationAnnounce;

    let identity = PrivateIdentity::new_from_rand(OsRng);
    let inbox = ShareNode::inbox_of(*identity.as_identity());
    let transport = Arc::new(Transport::new(TransportConfig::new("inbox", &identity, false)));
    let receiver = ShareNode::start(transport.clone(), identity, system_clock, |_| {}).await;
    let mut iface = transport.iface_manager().lock().await.new_channel(8);
    receiver.announce_inbox().await.expect("announce");
    let message = tokio::time::timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("inbox announcement")
        .expect("interface open");
    let announce = DestinationAnnounce::validate(&message.packet).expect("signed announcement");
    assert_eq!(announce.destination.desc.address_hash, inbox.address_hash);
    assert!(announce.app_data.is_empty());
}

#[tokio::test]
async fn restored_package_can_be_announced_after_an_interface_connects() {
    use rns_transport::destination::DestinationAnnounce;

    let identity = PrivateIdentity::new_from_rand(OsRng);
    let transport = Arc::new(Transport::new(TransportConfig::new("owner", &identity, false)));
    let owner = ShareNode::start(transport.clone(), identity, system_clock, |_| {}).await;
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("report.txt");
    std::fs::write(&path, b"report").expect("write report");
    let package = owner.prepare_file(&path, "report.txt", Some("text/plain")).expect("package");
    assert!(matches!(owner.announce_package(&package).await, Err(RppError::NotFound)));
    owner.serve(&package, path, []).await.expect("restore offline");

    let mut iface = transport.iface_manager().lock().await.new_channel(8);
    owner.announce_package(&package).await.expect("refresh");
    let message = tokio::time::timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("package announcement")
        .expect("interface open");
    let announce = DestinationAnnounce::validate(&message.packet).expect("signed announcement");
    assert_eq!(
        announce.destination.desc.address_hash.as_slice(),
        owner.package_destination(&package)
    );
    assert_eq!(announce.app_data, rdo_core::lookup::announce_app_data(&package.package_token));
}

/// Sends `data` for `path` as a Resource, whatever its size, and returns every
/// response that arrives until one second after the first.
async fn responses_to_resource(
    client: &Transport,
    link: &Arc<Mutex<Link>>,
    path: &str,
    data: Vec<u8>,
) -> Vec<Vec<u8>> {
    let mut events = client.received_data_events();
    let link_id = *link.lock().await.id();
    let request = Link::request_payload(path, rmpv::Value::Binary(data)).expect("payload");
    let id = request.resource_request_id;
    client
        .send_request_resource(&link_id, id.to_vec(), request.packed, None)
        .await
        .expect("send Resource");
    let mut responses = Vec::new();
    let mut wait = Duration::from_secs(3);
    while let Ok(event) = tokio::time::timeout(wait, events.recv()).await {
        let event = event.expect("data events");
        if event.context == Some(PacketContext::Response) {
            let (answered, value) =
                unpack_response_envelope(event.data.as_slice()).expect("envelope");
            assert_eq!(answered, id);
            responses.push(value.as_slice().expect("bytes").to_vec());
            wait = Duration::from_secs(1);
        }
    }
    responses
}

/// The owner, publisher and inbox services share one transport and see every
/// Resource request on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_resource_request_is_answered_only_by_its_own_service() {
    let port = free_port();
    let (sender, sender_identity, _) = node("share-a", port, true, None).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let me = PrivateIdentity::new_from_rand(OsRng);
    let client = Transport::new(TransportConfig::new("share-b", &me, false));
    let tcp = TcpClient::new(format!("127.0.0.1:{port}")).with_mtu(500);
    client.iface_manager().lock().await.spawn(tcp, TcpClient::spawn);

    let dir = tempfile::tempdir().expect("dir");
    let source = dir.path().join("plan.pdf");
    std::fs::write(&source, b"plan").expect("source");
    let shared = sender.publish_file(&source, "plan.pdf", None).await.expect("publish");
    let reader = public_identity(me.as_identity());
    sender.allow(&shared, reader.hash());
    let package = sender.package_destination(&shared);

    let (owner, desc) = resolve_object(&client, &package, TIMEOUT).await.expect("resolve");
    let link = open_object_link(&client, &me, desc, TIMEOUT).await.expect("package link");
    let body = BTreeMap::from([(0, Value::Bytes(vec![7; 40_000]))]);
    let propose = Request::propose([1; 16], package, [0; 32], body, system_clock() + 60);
    let refused = call(&client, &link, &propose, TIMEOUT).await.expect("owner answers");
    assert_eq!(refused.status, Status::NotAuthorized, "recipients may only read");
    let answers =
        responses_to_resource(&client, &link, rdo_core::owner::REQUEST_PATH, propose.encode())
            .await;
    assert_eq!(answers, [refused.encode()], "one answer, from the owner service");

    let publication = Publication::verify(&shared.publication, &owner.owner).expect("record");
    let binding = OwnerBinding {
        owner: owner.owner,
        package_destination: package,
        manifest_destination: publication.manifest_destination,
    };
    let store = FsStore::open(dir.path().join("store")).expect("store");
    let config = PullConfig::default();
    let mut pull = Pull::new(store, &reader, binding, publication, config).expect("pull");
    let request = pull.next_requests(system_clock()).expect("requests").remove(0);
    let answers =
        responses_to_resource(&client, &link, rpp_core::REQUEST_PATH, request.clone()).await;
    assert_eq!(answers.len(), 1, "one answer, from the publisher service");
    pull.on_response(&answers[0], system_clock()).expect("a valid RPP response");

    // The inbox is neither a Package nor an owned object.
    let inbox = ShareNode::inbox_of(*sender_identity.as_identity());
    let mut announces = client.recv_announces().await;
    sender.announce_inbox().await.expect("announce");
    tokio::time::timeout(TIMEOUT, async {
        while announces.recv().await.expect("announces").destination.lock().await.desc.address_hash
            != inbox.address_hash
        {}
    })
    .await
    .expect("inbox announce");
    let link = open_object_link(&client, &me, inbox, TIMEOUT).await.expect("inbox link");
    for (path, data) in
        [(rdo_core::owner::REQUEST_PATH, propose.encode()), (rpp_core::REQUEST_PATH, request)]
    {
        let answers = responses_to_resource(&client, &link, path, data).await;
        assert!(answers.is_empty(), "{path} answered on the inbox");
    }
}
