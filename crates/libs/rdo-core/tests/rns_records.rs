//! Batch reads over real RNS: an owner answering on the Link of one of its
//! objects, and a replica node answering under its own Identity.

mod common;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use common::net::free_port;
use rand_core::OsRng;
use rdo_core::batch::Outcome;
use rdo_core::cbor::Value;
use rdo_core::rns::records::{
    open_node_link, register_node, FetchLimits, RecordFetch, RecordService, RecordSource,
};
use rdo_core::rns::{call, object, public_identity, system_clock, OwnerService};
use rdo_core::{
    Destination, ObjectIdentity, Owner, Policy, PublicIdentity, Request, Result, Revision,
    SigningIdentity, Status,
};
use rns_transport::destination::link::Link;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{Transport, TransportConfig};
use tokio::sync::Mutex;

const TIMEOUT: Duration = Duration::from_secs(20);
/// The basic RNS MTU: requests and results travel as Resources.
const MTU: usize = 500;

/// One reader, who may not read the listed objects.
struct Except(PublicIdentity, Vec<Destination>);

impl Policy for Except {
    fn may_read(&self, who: &PublicIdentity, object: &Destination) -> bool {
        *who == self.0 && !self.1.contains(object)
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
}

fn new_owner() -> (PrivateIdentity, Owner) {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let signer = SigningIdentity::from_private_bytes(&identity.to_private_key_bytes());
    let object = ObjectIdentity::new(signer.public()).destination();
    let body = BTreeMap::from([(0, Value::Text("value ".repeat(80)))]);
    let genesis = Revision::sign(&signer, object, None, "urn:example:type", body).expect("genesis");
    (identity, Owner::for_object(signer, vec![genesis]).expect("owner"))
}

async fn serve(name: &str, port: u16) -> Arc<Transport> {
    let me = PrivateIdentity::new_from_rand(OsRng);
    let transport = Arc::new(Transport::new(TransportConfig::new(name, &me, false)));
    let manager = transport.iface_manager();
    manager
        .lock()
        .await
        .spawn(TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()), TcpServer::spawn);
    // A client refused before the bind waits five seconds to dial again.
    tokio::time::sleep(Duration::from_millis(300)).await;
    transport
}

async fn dial(me: &PrivateIdentity, port: u16, mtu: usize) -> Arc<Transport> {
    let transport = Arc::new(Transport::new(TransportConfig::new("reader", me, false)));
    transport
        .iface_manager()
        .lock()
        .await
        .spawn(TcpClient::new(format!("127.0.0.1:{port}")).with_mtu(mtu), TcpClient::spawn);
    transport
}

fn spawn_service(service: RecordService) {
    tokio::spawn(async move { service.run().await });
}

/// Collects every outcome; each object must get exactly one.
async fn fetch_all(
    fetch: &mut RecordFetch,
    transport: &Arc<Transport>,
    link: &Arc<Mutex<Link>>,
    limits: &FetchLimits,
    found: &mut HashMap<Destination, Outcome>,
) -> Result<()> {
    while let Some(batch) = fetch.next(transport, link, limits).await? {
        for (object, outcome) in batch {
            assert!(found.insert(object, outcome).is_none(), "one outcome per object");
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owner_answers_for_all_its_objects_on_the_link_of_one() {
    let reader = PrivateIdentity::new_from_rand(OsRng);
    let port = free_port();
    let server = serve("owner", port).await;
    let (first_key, first) = new_owner();
    let (_, second) = new_owner();
    let (_, denied) = new_owner();
    let entry = first.object();
    let supplied = [first.record().expect("record"), second.record().expect("record")];
    let withheld = [denied.object(), [9; 16]];
    let policy = Except(public_identity(reader.as_identity()), vec![denied.object()]);
    let owners = Arc::new(OwnerService::new(server.clone(), Arc::new(policy), system_clock));
    [first, second, denied].into_iter().for_each(|owner| owners.add(owner));
    object::register(&server, &first_key).await;
    let operations = owners.clone();
    tokio::spawn(async move { operations.run().await });
    spawn_service(RecordService::for_owner(owners));

    let client = dial(&reader, port, TcpClient::DEFAULT_MTU).await;
    let resolved = object::resolve(&client, &entry, TIMEOUT).await.expect("resolve");
    let link = object::open_link(&client, &reader, &resolved, TIMEOUT).await.expect("link");
    let wanted = supplied.iter().map(|record| record.object().destination()).chain(withheld);
    let mut fetch = RecordFetch::new(wanted);
    let mut found = HashMap::new();
    let limits = FetchLimits { timeout: TIMEOUT, ..FetchLimits::default() };
    fetch_all(&mut fetch, &client, &link, &limits, &mut found).await.expect("fetch");

    assert_eq!(found.len(), 4);
    for record in supplied {
        let object = record.object().destination();
        assert_eq!(found[&object], Outcome::Record(Box::new(record)));
    }
    for object in withheld {
        assert_eq!(found[&object], Outcome::NotSupplied, "denied and unknown look alike");
    }
    // The same Link still carries the object's own operations.
    let read = Request::read([1; 16], entry, system_clock() + 60);
    let read = call(&client, &link, &read, TIMEOUT).await.expect("READ on the same Link");
    assert_eq!(read.status, Status::Applied);
}

struct Replica(HashMap<Destination, Vec<u8>>);

impl RecordSource for Replica {
    fn record(&self, object: &Destination) -> Result<Option<Vec<u8>>> {
        Ok(self.0.get(object).cloned())
    }
}

/// Over a Link with the basic RNS MTU, with answers that stop at the size
/// limit, a record that does not belong to its object, and a Link that closes
/// in the middle.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replica_node_serves_records_and_a_fetch_continues_on_a_new_link() {
    const OBJECTS: usize = 250;
    let reader = PrivateIdentity::new_from_rand(OsRng);
    let port = free_port();
    let server = serve("replica", port).await;
    let mut held: HashMap<Destination, Vec<u8>> = (0..OBJECTS)
        .map(|_| {
            let record = new_owner().1.record().expect("record");
            (record.object().destination(), record.encode())
        })
        .collect();
    let wanted: Vec<Destination> = held.keys().copied().collect();
    let (swapped, other) = (wanted[0], wanted[OBJECTS - 1]);
    let foreign = held[&other].clone();
    held.insert(swapped, foreign);

    let node_identity = PrivateIdentity::new_from_rand(OsRng);
    let node = register_node(&server, &node_identity).await;
    let address = node.lock().await.desc.address_hash;
    let policy = Arc::new(Except(public_identity(reader.as_identity()), Vec::new()));
    let source = Arc::new(Replica(held));
    spawn_service(RecordService::for_node(server.clone(), &node, source, policy).await);

    let client = dial(&reader, port, MTU).await;
    let address: Destination = address.as_slice().try_into().expect("16 bytes");
    let link = open_node_link(&client, &reader, &address, TIMEOUT).await.expect("link");
    assert!(link.lock().await.link_mdu() < MTU, "batches need Resources");
    let limits = FetchLimits { in_flight: 2, timeout: TIMEOUT, ..FetchLimits::default() };
    let mut fetch = RecordFetch::new(wanted.iter().copied().chain(wanted.iter().copied()));
    assert_eq!(fetch.remaining(), OBJECTS, "repeated objects are fetched once");
    let mut found: HashMap<Destination, Outcome> = fetch
        .next(&client, &link, &limits)
        .await
        .expect("first batch")
        .expect("objects are left")
        .into_iter()
        .collect();
    assert!(!found.is_empty() && found.len() < OBJECTS, "the answer stopped at 64 KiB");

    client.teardown_link(&link).await.expect("closes");
    let interrupted = fetch_all(&mut fetch, &client, &link, &limits, &mut found).await;
    assert!(interrupted.is_err(), "the closed Link is reported");
    assert_eq!(found.len() + fetch.remaining(), OBJECTS, "nothing is lost or repeated");

    let link = open_node_link(&client, &reader, &address, TIMEOUT).await.expect("new link");
    fetch_all(&mut fetch, &client, &link, &limits, &mut found).await.expect("rest of the fetch");
    assert_eq!((found.len(), fetch.remaining()), (OBJECTS, 0));
    for object in wanted {
        match &found[&object] {
            Outcome::Record(record) => assert_eq!(record.object().destination(), object),
            Outcome::Invalid(_) => assert_eq!(object, swapped),
            Outcome::NotSupplied => panic!("the node holds every object"),
        }
    }
    assert!(matches!(found[&swapped], Outcome::Invalid(_)), "a foreign record is refused");
}
