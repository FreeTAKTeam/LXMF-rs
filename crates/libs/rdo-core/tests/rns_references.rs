//! Relationships between the objects of three twins over loopback TCP and a
//! relay: offered to both ends, found from one end's address alone, changed,
//! withdrawn while a node is down, and forged.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rand_core::OsRng;
use rdo_core::batch::Outcome;
use rdo_core::cbor::{self, Value};
use rdo_core::offers::{check_result, OFFER_PATH};
use rdo_core::references::{Query, RELATIONSHIP_SOURCE};
use rdo_core::relation::RELATIONSHIP;
use rdo_core::revision::ONTOLOGY;
use rdo_core::rns::offers::{offer, Outbox};
use rdo_core::rns::records::{FetchLimits, RecordFetch, RecordService};
use rdo_core::rns::references::{ReferenceLookup, ReferenceService};
use rdo_core::rns::{call, object, public_identity, system_clock, OwnerService};
use rdo_core::{
    Destination, ObjectIdentity, OpResult, Owner, OwnerStatement, Policy, PublicIdentity, Record,
    Relation, Relationship, Request, Revision, SigningIdentity, SqliteStore, Status,
};
use rns_transport::destination::link::{unpack_response_envelope, Link};
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::iface::InterfaceSharedConfig;
use rns_transport::transport::{Transport, TransportConfig};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

const TIMEOUT: Duration = Duration::from_secs(20);
/// For contacting a node that is down.
const SHORT: Duration = Duration::from_secs(3);

/// The twins accept offers from each other. The editor may change and withdraw.
struct Members {
    twins: Vec<PublicIdentity>,
    editor: PublicIdentity,
}

impl Policy for Members {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        *who == self.editor
    }
    fn may_withdraw(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        *who == self.editor
    }
    fn may_offer(&self, sender: &PublicIdentity) -> bool {
        self.twins.contains(sender)
    }
}

fn signer(identity: &PrivateIdentity) -> SigningIdentity {
    SigningIdentity::from_private_bytes(&identity.to_private_key_bytes())
}

fn id(identity: &PrivateIdentity) -> Destination {
    ObjectIdentity::new(signer(identity).public()).destination()
}

/// What a twin keeps across a restart: its Identity, its database and the keys
/// of its objects.
struct Twin {
    identity: PrivateIdentity,
    database: PathBuf,
    objects: Vec<PrivateIdentity>,
    /// Never offered.
    private: Vec<Destination>,
}

impl Twin {
    fn new(dir: &std::path::Path, name: &str) -> Self {
        let identity = PrivateIdentity::new_from_rand(OsRng);
        Self { identity, database: dir.join(name), objects: Vec::new(), private: Vec::new() }
    }

    /// Publishes an object with an owner statement, or without one.
    fn publish(&mut self, kind: &str, body: BTreeMap<u64, Value>, stated: bool) -> Destination {
        let key = PrivateIdentity::new_from_rand(OsRng);
        let genesis = Revision::sign(&signer(&key), id(&key), None, kind, body).expect("genesis");
        let store = Arc::new(SqliteStore::open(&self.database).expect("store"));
        let mut owner = Owner::create_object(signer(&key), vec![genesis], store).expect("owner");
        if stated {
            let statement = OwnerStatement::issue(&signer(&key), &signer(&self.identity), 1);
            owner.set_statement(Some(statement)).expect("statement");
        }
        let object = id(&key);
        self.objects.push(key);
        object
    }

    async fn start(&self, policy: &Arc<Members>, hub: u16) -> Node {
        let transport =
            Arc::new(Transport::new(TransportConfig::new("twin", &self.identity, false)));
        dial(&transport, hub).await;
        let store = Arc::new(SqliteStore::open(&self.database).expect("store"));
        let owners = Arc::new(OwnerService::new(transport.clone(), policy.clone(), system_clock));
        for key in &self.objects {
            owners.add(Owner::open_object(signer(key), store.clone()).expect("open"));
            let destination = object::register(&transport, key).await;
            // Replaces the relay's path to a node that was here before.
            transport.send_announce(&destination, None).await;
        }
        let operations = owners.clone();
        let batches = RecordService::for_owner(owners.clone());
        let references = ReferenceService::for_owner(owners.clone(), store);
        let services = vec![
            tokio::spawn(async move { drop(operations.run().await) }),
            tokio::spawn(async move { drop(batches.run().await) }),
            tokio::spawn(async move { drop(references.run().await) }),
        ];
        let mut outbox = Outbox::new(owners.clone(), self.identity.clone());
        let objects = self.objects.iter().map(id);
        objects.filter(|id| !self.private.contains(id)).for_each(|id| outbox.add(&id));
        Node { transport, owners, outbox, services }
    }
}

struct Node {
    transport: Arc<Transport>,
    owners: Arc<OwnerService>,
    outbox: Outbox,
    services: Vec<JoinHandle<()>>,
}

impl Node {
    /// Dropping the last handle on the transport closes its connection.
    async fn stop(self) {
        for service in self.services {
            service.abort();
            let _ = service.await;
        }
        drop((self.outbox, self.owners));
        assert_eq!(Arc::strong_count(&self.transport), 1, "nothing keeps the node alive");
    }

    /// Offers what waits, which must all be kept.
    async fn deliver(&mut self) -> usize {
        let deliveries = self.outbox.deliver(TIMEOUT).await;
        for delivery in &deliveries {
            assert!(delivery.error.is_none() && delivery.refused.is_empty(), "{delivery:?}");
        }
        assert_eq!(self.outbox.waiting().count(), 0);
        deliveries.len()
    }
}

async fn dial(transport: &Transport, port: u16) {
    let client = TcpClient::new(format!("127.0.0.1:{port}"));
    transport.iface_manager().lock().await.spawn(client, TcpClient::spawn);
}

/// A relay that searches for paths it does not know.
async fn relay() -> (Transport, u16) {
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("reserve port");
    let port = port.local_addr().expect("local addr").port();
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("relay", &identity, true);
    config.set_transport_enabled(true);
    let transport = Transport::new(config);
    let manager = transport.iface_manager();
    let mut guard = manager.lock().await;
    let server = TcpServer::new(format!("127.0.0.1:{port}"), manager.clone());
    let server = guard.spawn(server, TcpServer::spawn);
    let searching = InterfaceSharedConfig { recursive_prs: Some(true), ..Default::default() };
    assert!(guard.set_shared_config(server, searching));
    drop(guard);
    // A client refused before the bind waits five seconds to dial again.
    tokio::time::sleep(Duration::from_millis(300)).await;
    (transport, port)
}

struct Client {
    transport: Arc<Transport>,
    me: PrivateIdentity,
}

impl Client {
    /// Starts from the object's address alone.
    async fn link(&self, wanted: &Destination) -> Arc<Mutex<Link>> {
        let resolved = object::resolve(&self.transport, wanted, TIMEOUT).await.expect("resolve");
        object::open_link(&self.transport, &self.me, &resolved, TIMEOUT).await.expect("link")
    }

    /// The records that the node of `query.object` returns, by RDO ID.
    async fn lookup(&self, query: Query) -> BTreeMap<Destination, Record> {
        let link = self.link(&query.object).await;
        let mut lookup = ReferenceLookup::new(query);
        let mut found = BTreeMap::new();
        while let Some(page) =
            lookup.next(&self.transport, &link, TIMEOUT).await.expect("lookup page")
        {
            assert_eq!(page.ignored, 0);
            found.extend(page.records.into_iter().map(|r| (r.object().destination(), r)));
        }
        self.transport.teardown_link(&link).await.expect("closes");
        found
    }

    async fn ask(&self, object: &Destination, request: Request) -> OpResult {
        let link = self.link(object).await;
        call(&self.transport, &link, &request, TIMEOUT).await.expect("answered")
    }
}

fn keys(found: &BTreeMap<Destination, Record>) -> Vec<Destination> {
    found.keys().copied().collect()
}

fn sorted<const N: usize>(mut objects: [Destination; N]) -> Vec<Destination> {
    objects.sort();
    objects.to_vec()
}

fn reports_to(source: Destination, destination: Destination, role: &str) -> Relationship {
    Relationship {
        source,
        kind: "urn:example:reportsTo".into(),
        destination,
        source_role: Some(role.into()),
        destination_role: Some("manager".into()),
    }
}

/// Sends an offer that the typed API refuses to build.
async fn offer_raw(client: &Client, object: &Destination, records: Vec<Vec<u8>>) -> Vec<bool> {
    let count = records.len();
    let records = Value::Array(records.into_iter().map(Value::Bytes).collect());
    let request = cbor::encode(&Value::Array(vec![Value::Uint(1), records]));
    let payload = Link::request_payload(OFFER_PATH, rmpv::Value::Binary(request)).expect("packs");
    let link = client.link(object).await;
    let mut receipt =
        client.transport.send_request_on_link(&link, payload, TIMEOUT, None).await.expect("sent");
    let response = receipt.wait().await.expect("answered");
    let (_, answer) = unpack_response_envelope(&response.data).expect("envelope");
    check_result(count, answer.as_slice().expect("byte string")).expect("answers")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relationships_of_three_twins_are_found_changed_and_withdrawn() {
    let dir = tempfile::tempdir().expect("tempdir");
    let [mut a, mut b, mut c] = ["a", "b", "c"].map(|name| Twin::new(dir.path(), name));
    let object = format!("{ONTOLOGY}Object");
    let x = a.publish(&object, BTreeMap::new(), true);
    let y = b.publish(&object, BTreeMap::new(), false);
    // Four Relationships from X to Y, of three owners.
    let depends = Relationship {
        kind: "urn:example:dependsOn".into(),
        source_role: None,
        destination_role: None,
        ..reports_to(x, y, "-")
    };
    let relate = |twin: &mut Twin, body: Relationship, stated| {
        twin.publish(RELATIONSHIP, body.into_body(), stated)
    };
    let by_c = relate(&mut c, reports_to(x, y, "report"), true);
    let other_by_c = relate(&mut c, reports_to(x, y, "deputy"), true);
    let private_by_c = relate(&mut c, reports_to(x, y, "report"), true);
    c.private.push(private_by_c);
    let same_by_b = relate(&mut b, reports_to(x, y, "report"), false);
    let by_a = relate(&mut a, depends, true);

    let me = PrivateIdentity::new_from_rand(OsRng);
    let policy = Arc::new(Members {
        twins: [&a, &b, &c].map(|twin| public_identity(twin.identity.as_identity())).to_vec(),
        editor: public_identity(me.as_identity()),
    });
    let (_relay, hub) = relay().await;
    let mut node_a = a.start(&policy, hub).await;
    let mut node_b = b.start(&policy, hub).await;
    let mut node_c = c.start(&policy, hub).await;
    let transport = Arc::new(Transport::new(TransportConfig::new("client", &me, false)));
    dial(&transport, hub).await;
    let client = Client { transport, me };
    // Let every hop connect: a request sent before that is lost, not delayed.
    tokio::time::sleep(Duration::from_secs(1)).await;

    assert_eq!(keys(&client.lookup(Query::new(x)).await), [by_a], "only its own so far");
    assert_eq!(node_a.deliver().await, 1, "to Y");
    assert_eq!(node_b.deliver().await, 1, "to X");
    assert_eq!(node_c.deliver().await, 2, "to both");
    assert_eq!(node_c.deliver().await, 0, "nothing is left to offer");

    let all = sorted([by_c, other_by_c, same_by_b, by_a]);
    let from_x = client.lookup(Query::new(x)).await;
    assert_eq!(keys(&from_x), all, "each stays an object of its own");
    assert_eq!(client.lookup(Query::new(y)).await, from_x, "the same from the other end");
    let reports = Query {
        ends: RELATIONSHIP_SOURCE,
        kind: Some("urn:example:reportsTo".into()),
        role: Some("report".into()),
        ..Query::new(x)
    };
    let found = client.lookup(reports.clone()).await;
    assert_eq!(keys(&found), sorted([by_c, same_by_b]), "the same statement of two twins");
    let relation = found[&by_c].revision().relation();
    assert_eq!(relation, Some(Relation::Relationship(reports_to(x, y, "report"))));

    // Which of them does the owner of X make itself?
    let link = client.link(&x).await;
    let mut fetch = RecordFetch::new([x]);
    let limits = FetchLimits { timeout: TIMEOUT, ..FetchLimits::default() };
    let batch = fetch.next(&client.transport, &link, &limits).await.expect("batch");
    let Some((_, Outcome::Record(record))) = batch.and_then(|batch| batch.into_iter().next())
    else {
        panic!("the owner supplies its own record");
    };
    let same_owner = |relationship: &Destination| {
        OwnerStatement::same_owner(from_x[relationship].statement(), record.statement())
    };
    assert_eq!(same_owner(&by_a), Some(true));
    assert_eq!(same_owner(&by_c), Some(false));
    assert_eq!(same_owner(&same_by_b), None, "it has no statement");

    // A change goes to the Relationship's own address, and from its owner to
    // both nodes.
    let head = from_x[&by_c].revision().id;
    let body = reports_to(x, y, "assistant").into_body();
    let expires = system_clock() + 120;
    let changed = client.ask(&by_c, Request::propose([1; 16], by_c, head, body, expires)).await;
    assert_eq!(changed.status, Status::Applied);
    tokio::time::timeout(TIMEOUT, node_c.owners.changed()).await.expect("reported");
    assert_eq!(node_c.deliver().await, 2);
    assert_eq!(keys(&client.lookup(reports.clone()).await), [same_by_b]);
    assert_eq!(client.lookup(Query::new(y)).await.len(), 4);

    // A record that was not added to the outbox stays where it is.
    let read = client.ask(&private_by_c, Request::read([4; 16], private_by_c, expires)).await;
    let body = reports_to(x, y, "assistant").into_body();
    let request =
        Request::propose([5; 16], private_by_c, read.version.expect("head"), body, expires);
    assert_eq!(client.ask(&private_by_c, request).await.status, Status::Applied);
    tokio::time::timeout(TIMEOUT, node_c.owners.changed()).await.expect("reported");
    assert_eq!(node_c.deliver().await, 0);

    // It is withdrawn while the node of Y is down. So is one that the node has
    // never seen.
    node_b.stop().await;
    let missed = relate(&mut c, reports_to(x, y, "report"), true);
    let key = c.objects.last().expect("published");
    let store = Arc::new(SqliteStore::open(&c.database).expect("store"));
    node_c.owners.add(Owner::open_object(signer(key), store).expect("open"));
    object::register(&node_c.transport, key).await;
    node_c.outbox.add(&missed);
    node_c.outbox.deliver(SHORT).await;
    let old_copy = client.lookup(Query::new(x)).await.remove(&missed).expect("X has it");
    let genesis = old_copy.revision().id;
    let gone = client.ask(&missed, Request::withdraw([6; 16], missed, genesis, expires)).await;
    assert_eq!(gone.status, Status::Applied);
    let head = changed.version.expect("new head");
    let withdrawn = client.ask(&by_c, Request::withdraw([2; 16], by_c, head, expires)).await;
    assert_eq!(withdrawn.status, Status::Applied);
    let deliveries = node_c.outbox.deliver(SHORT).await;
    let both = sorted([by_c, missed]);
    assert_eq!(deliveries.iter().filter(|delivery| delivery.kept == both).count(), 1);
    assert_eq!(node_c.outbox.waiting().collect::<Vec<_>>(), [&y]);
    let rest = sorted([other_by_c, same_by_b, by_a]);
    assert_eq!(keys(&client.lookup(Query::new(x)).await), rest);

    // The node comes back with its index and learns of it.
    let _node_b = b.start(&policy, hub).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(keys(&client.lookup(Query::new(y)).await), all, "it has not heard yet");
    assert_eq!(node_c.deliver().await, 1);
    assert_eq!(keys(&client.lookup(Query::new(y)).await), rest);
    let read = client.ask(&by_c, Request::read([3; 16], by_c, expires)).await;
    assert_eq!(read, OpResult { id: [3; 16], ..withdrawn }, "the owner still says so");

    // The client is not accepted. Twin A is, but its records are checked.
    let known = from_x[&by_c].clone();
    let link = client.link(&x).await;
    let refused = offer(&client.transport, &link, std::slice::from_ref(&known), TIMEOUT).await;
    assert_eq!(refused, Ok(vec![false]));
    let as_a = Client { transport: node_a.transport.clone(), me: a.identity.clone() };
    let key = PrivateIdentity::new_from_rand(OsRng);
    let genuine = |body: Relationship| {
        Revision::sign(&signer(&key), id(&key), None, RELATIONSHIP, body.into_body())
            .expect("signs")
            .bytes
    };
    let record = |revision: Vec<u8>, statement: Option<Vec<u8>>| {
        let public = signer(&key).public().0.to_vec();
        let mut items = vec![Value::Uint(1), Value::Bytes(public), Value::Bytes(revision)];
        items.extend(statement.map(Value::Bytes));
        cbor::encode(&Value::Array(items))
    };
    let mut forged = genuine(reports_to(x, y, "report"));
    *forged.last_mut().expect("bytes") ^= 1;
    // Twin C's name on it, without C's signature.
    let stranger = signer(&PrivateIdentity::new_from_rand(OsRng));
    let honest = OwnerStatement::issue(&signer(&key), &stranger, 1);
    let mut claimed = honest.as_bytes().to_vec();
    let name = claimed.windows(64).position(|bytes| bytes == stranger.public().0).expect("twin");
    claimed[name..name + 64].copy_from_slice(&signer(&c.identity).public().0);
    let good = genuine(reports_to(x, y, "report"));
    let offered = vec![
        record(forged, None),
        record(good.clone(), Some(claimed)),
        known.encode(),
        old_copy.encode(),
        record(good, None),
    ];
    let answers = offer_raw(&as_a, &y, offered).await;
    assert_eq!(answers, [false, false, true, true, true], "withdrawn ones are held, not shown");
    let found = client.lookup(Query::new(y)).await;
    assert_eq!(keys(&found), sorted([other_by_c, same_by_b, by_a, id(&key)]));
    assert_eq!(found[&id(&key)].statement(), None);
}
