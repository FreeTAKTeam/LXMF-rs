//! `/rdo/1/op` requests and results in both RNS framings (packet up to the
//! Link MDU, Resource above it), and the path requests one lookup sends.

use std::collections::BTreeMap;
use std::future::Future;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use rand_core::{OsRng, RngCore};
use rdo_core::cbor::Value;
use rdo_core::lookup::object_destination;
use rdo_core::owner::MAX_MESSAGE;
use rdo_core::revision::MAX_REVISION;
use rdo_core::rns::{
    call, open_object_link, public_identity, register_object, resolve_object, system_clock,
    OwnerService,
};
use rdo_core::{
    OpResult, Owner, Policy, PublicIdentity, RdoError, Request, Revision, SigningIdentity, Status,
};
use rns_transport::destination::link::{unpack_response_envelope, Link};
use rns_transport::hash::AddressHash;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::packet::PacketContext;
use rns_transport::transport::{Transport, TransportConfig};
use tokio::sync::Mutex;

const TIMEOUT: Duration = Duration::from_secs(20);
/// The basic RNS MTU. TCP's own Links carry 64 KiB in one packet.
const MTU: usize = 500;
const TOKEN: [u8; 16] = [7; 16];
/// Events a transport retains for a slow subscriber.
const EVENT_CAPACITY: usize = 1024;
/// More than one part of a Resource carries.
const RESOURCE_PART: usize = 512;
const BLOB: &str = "https://example.org/vocab#Blob";

struct Anyone;

impl Policy for Anyone {
    fn may_read(&self, _: &PublicIdentity, _: &[u8; 16]) -> bool {
        true
    }
    fn may_propose(&self, _: &PublicIdentity, _: &[u8; 16]) -> bool {
        true
    }
}

/// A body holding `len` random bytes, which bz2 cannot shrink.
fn blob(len: usize) -> BTreeMap<u64, Value> {
    let mut bytes = vec![0u8; len];
    OsRng.fill_bytes(&mut bytes);
    BTreeMap::from([(0, Value::Bytes(bytes))])
}

/// A PROPOSE whose encoding is exactly `size` bytes.
fn propose_of_size(id: u8, object: [u8; 16], head: [u8; 32], size: usize) -> Request {
    let request = |len| Request::propose([id; 16], object, head, blob(len), system_clock() + 60);
    let small = 1_000;
    let request = request(size - (request(small).encode().len() - small));
    assert_eq!(request.encode().len(), size);
    request
}

struct Pair {
    server: Arc<Transport>,
    service: Arc<OwnerService>,
    signer: SigningIdentity,
    genesis: Revision,
    client: Transport,
    link: Arc<Mutex<Link>>,
}

impl Pair {
    fn object(&self) -> [u8; 16] {
        self.genesis.object
    }
    fn commits(&self) -> usize {
        let owner = self.service.owner(&self.object()).expect("owner");
        let owner = owner.lock().expect("lock");
        owner.history().len()
    }
    async fn call(&self, request: &Request) -> rdo_core::Result<OpResult> {
        call(&self.client, &self.link, request, TIMEOUT).await
    }
}

/// An owner of one object and a client with an identified Link to it. The
/// caller runs the service.
async fn pair() -> Pair {
    let owner_identity = PrivateIdentity::new_from_rand(OsRng);
    let signer = SigningIdentity::from_private_bytes(&owner_identity.to_private_key_bytes());
    let object = object_destination(&signer.public(), &TOKEN);
    let genesis = Revision::sign(&signer, object, None, BLOB, blob(8)).expect("genesis");
    let port = {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("reserve port");
        listener.local_addr().expect("local addr").port()
    };
    let server = Arc::new(Transport::new(TransportConfig::new("owner", &owner_identity, false)));
    register_object(&server, &owner_identity, &TOKEN).await;
    let manager = server.iface_manager();
    manager
        .lock()
        .await
        .spawn(TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()), TcpServer::spawn);
    // A client refused before the bind waits five seconds to dial again.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let service = Arc::new(OwnerService::new(server.clone(), Arc::new(Anyone), system_clock));
    let key = SigningIdentity::from_private_bytes(&owner_identity.to_private_key_bytes());
    service.add(Owner::new(key, vec![genesis.clone()]).expect("owner"));

    let me = PrivateIdentity::new_from_rand(OsRng);
    let client = Transport::new(TransportConfig::new("client", &me, false));
    client
        .iface_manager()
        .lock()
        .await
        .spawn(TcpClient::new(format!("127.0.0.1:{port}")).with_mtu(MTU), TcpClient::spawn);
    let (_, desc) = resolve_object(&client, &object, TIMEOUT).await.expect("resolve");
    let link = open_object_link(&client, &me, desc, TIMEOUT).await.expect("link");
    assert!(link.lock().await.link_mdu() < MTU, "large messages need a Resource");
    Pair { server, service, signer, genesis, client, link }
}

async fn served_pair() -> Pair {
    let pair = pair().await;
    let service = pair.service.clone();
    tokio::spawn(async move { service.run().await });
    pair
}

#[tokio::test]
async fn a_lookup_sends_one_path_request_every_two_seconds() {
    let me = PrivateIdentity::new_from_rand(OsRng);
    let client = Transport::new(TransportConfig::new("client", &me, false));
    let mut iface = client.iface_manager().lock().await.new_channel(8);
    let wanted = object_destination(&public_identity(me.as_identity()), &TOKEN);

    let lookup = resolve_object(&client, &wanted, Duration::from_secs(3)).await;
    assert!(matches!(lookup, Err(RdoError::Transport(_))), "nobody answers");
    let mut requests = 0;
    while let Ok(message) = iface.tx_channel.try_recv() {
        requests += usize::from(message.packet.data.as_slice().starts_with(&wanted));
    }
    assert_eq!(requests, 2, "one at the start, one after two seconds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lookup_asks_for_an_expired_path_although_the_announce_is_cached() {
    let pair = served_pair().await;
    let hash = AddressHash::new(pair.object());
    pair.client.teardown_link(&pair.link).await.expect("close");
    // What the transport does after a Link that nobody answered.
    assert!(pair.client.expire_path(&hash).await);
    assert!(pair.client.cached_announce(&hash).await.is_some());

    let (_, desc) =
        resolve_object(&pair.client, &pair.object(), TIMEOUT).await.expect("resolve again");
    assert!(pair.client.has_path(&hash).await);
    let me = PrivateIdentity::new_from_rand(OsRng);
    open_object_link(&pair.client, &me, desc, TIMEOUT).await.expect("link over the new path");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revision_at_the_size_limit_travels_in_both_directions() {
    let pair = served_pair().await;
    let head = Some(pair.genesis.id);
    let sign = |body| Revision::sign(&pair.signer, pair.object(), head, BLOB, body);
    let small = 40_000;
    let overhead = sign(blob(small)).expect("revision").bytes.len() - small;
    let largest = sign(blob(MAX_REVISION - overhead)).expect("largest revision");
    assert_eq!(largest.bytes.len(), MAX_REVISION);

    let expires = system_clock() + 60;
    let propose = Request::propose(
        [1; 16],
        pair.object(),
        pair.genesis.id,
        largest.body.clone().expect("body"),
        expires,
    );
    let applied = pair.call(&propose).await.expect("large PROPOSE is answered");
    assert_eq!((applied.status, applied.version), (Status::Applied, Some(largest.id)));
    assert_eq!(applied.value.as_deref(), Some(largest.bytes.as_slice()));
    assert_eq!(pair.call(&propose).await.expect("retry"), applied);
    assert_eq!(pair.commits(), 2, "the retry did not commit again");

    let read = Request::read([2; 16], pair.object(), expires);
    let read = pair.call(&read).await.expect("large READ result");
    assert_eq!(read.value.as_deref(), Some(largest.bytes.as_slice()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_over_64_kib_is_refused_before_it_is_received() {
    let pair = served_pair().await;
    let full = propose_of_size(1, pair.object(), pair.genesis.id, MAX_MESSAGE);
    let answer = pair.call(&full).await.expect("a full-size request is answered");
    assert_eq!(answer.status, Status::Rejected, "its revision would exceed 48 KiB");

    let mut received = pair.server.resource_events();
    // Padding hides up to one AES block above the limit.
    let over = propose_of_size(2, pair.object(), pair.genesis.id, MAX_MESSAGE + 16);
    let refused = pair.call(&over).await.expect_err("an oversized request is refused");
    assert!(format!("{refused:?}").contains("Rejected"), "{refused:?}");
    assert!(received.try_recv().is_err(), "no part of it was received");
    assert_eq!(pair.commits(), 1);
}

/// Sends `request` as a Resource although it fits a packet.
async fn call_as_resource(pair: &Pair, request: &Request) -> OpResult {
    let mut answers = pair.client.received_data_events();
    let link_id = *pair.link.lock().await.id();
    let packed =
        Link::request_payload(rdo_core::owner::REQUEST_PATH, rmpv::Value::Binary(request.encode()))
            .expect("payload");
    pair.client
        .send_request_resource(&link_id, packed.resource_request_id.to_vec(), packed.packed, None)
        .await
        .expect("send Resource");
    tokio::time::timeout(TIMEOUT, async {
        loop {
            let event = answers.recv().await.expect("data events");
            if event.context != Some(PacketContext::Response) {
                continue;
            }
            let (id, value) = unpack_response_envelope(event.data.as_slice()).expect("envelope");
            if id == packed.resource_request_id {
                return OpResult::decode(value.as_slice().expect("bytes")).expect("result");
            }
        }
    })
    .await
    .expect("the Resource request is answered")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replay_in_the_other_framing_returns_the_retained_result() {
    let pair = served_pair().await;
    let expires = system_clock() + 60;
    let first = Request::propose([1; 16], pair.object(), pair.genesis.id, blob(8), expires);
    let applied = pair.call(&first).await.expect("as a packet");
    assert_eq!(applied.status, Status::Applied);
    assert_eq!(call_as_resource(&pair, &first).await, applied);

    let head = applied.version.expect("head");
    let second = Request::propose([2; 16], pair.object(), head, blob(8), expires);
    let applied = call_as_resource(&pair, &second).await;
    assert_eq!(applied.status, Status::Applied);
    assert_eq!(pair.call(&second).await.expect("as a packet"), applied);
    assert_eq!(pair.commits(), 3, "each request committed once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_that_lagged_on_both_streams_keeps_serving() {
    let pair = pair().await;
    let mut run = Box::pin(pair.service.run());
    // Subscribe, then leave the service unpolled while both streams overflow.
    std::future::poll_fn(|cx| {
        assert!(run.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    let data = pair.server.received_data_events();
    let resources = pair.server.resource_events();
    let link_id = *pair.link.lock().await.id();
    let flood = async {
        while data.len() <= EVENT_CAPACITY {
            let packet = pair.link.lock().await.data_packet(b"noise").expect("packet");
            pair.client.send_link_packet_on_bound_iface(&pair.link, packet).await;
        }
        // Each part is an event, so one Resource of enough parts overflows the
        // stream and leaves no other work behind.
        let parts = vec![0; (EVENT_CAPACITY + 64) * RESOURCE_PART];
        pair.client
            .send_resource_with_compression(&link_id, parts, None, false)
            .await
            .expect("send Resource");
        while resources.len() <= EVENT_CAPACITY {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(TIMEOUT, flood).await.expect("both streams overflow");

    let read = Request::read([1; 16], pair.object(), system_clock() + 60);
    let large = propose_of_size(2, pair.object(), pair.genesis.id, MAX_MESSAGE);
    let served = async { (pair.call(&read).await, pair.call(&large).await) };
    let (read, large) = tokio::select! {
        ended = &mut run => panic!("the service ended: {ended:?}"),
        served = served => served,
    };
    assert_eq!(read.expect("packet request").status, Status::Applied);
    assert_eq!(large.expect("Resource request").status, Status::Rejected);
}
