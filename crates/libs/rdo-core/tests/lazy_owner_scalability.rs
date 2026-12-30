//! Tier 1 end-to-end tests for lazy destination resolution, lease-bounded
//! `OwnerService`, singleflight activation, pre-activation authorization,
//! keyless `RecordService`/`ReferenceService`/`Outbox`, and restart durability.

use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use rand_core::{OsRng, RngCore};
use rdo_core::batch::{self, Outcome};
use rdo_core::cbor::Value as Cbor;
use rdo_core::relation::{Relationship, RELATIONSHIP};
use rdo_core::revision::ONTOLOGY;
use rdo_core::rns::offers::Outbox;
use rdo_core::rns::records::{FetchLimits, RecordFetch, RecordService};
use rdo_core::rns::references::ReferenceService;
use rdo_core::rns::{
    call, object, public_identity, system_clock, KeyError, KeyProvider, LazyOwnerConfig,
    OwnerService, RdoDestinationResolver,
};
use rdo_core::store::{BoundedOwnerStore, Provenance, RecordStore, ReplicaLimits, Scope, Terms};
use rdo_core::{
    Destination, ObjectIdentity, Owner, Policy, PublicIdentity, Request, Revision, SigningIdentity,
    SqliteStore, Status,
};
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{LazyDestinationConfig, Transport, TransportConfig};
use tempfile::tempdir;

const TIMEOUT: Duration = Duration::from_secs(20);

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind free port");
    listener.local_addr().expect("local addr").port()
}

fn signer(id: &PrivateIdentity) -> SigningIdentity {
    SigningIdentity::from_private_bytes(&id.to_private_key_bytes())
}

fn obj_dest(id: &PrivateIdentity) -> Destination {
    ObjectIdentity::new(signer(id).public()).destination()
}

fn req_id(seed: u8) -> [u8; 16] {
    [seed; 16]
}

fn rand_req_id() -> [u8; 16] {
    let mut id = [0u8; 16];
    OsRng.fill_bytes(&mut id);
    id
}

fn body(seq: u64) -> BTreeMap<u64, Cbor> {
    BTreeMap::from([(0, Cbor::Uint(seq)), (1, Cbor::Text(format!("rev-{seq}")))])
}

fn seed_object(
    store: &Arc<SqliteStore>,
    revisions: usize,
) -> (PrivateIdentity, Destination, Revision) {
    let key = PrivateIdentity::new_from_rand(OsRng);
    let sig = signer(&key);
    let dest = ObjectIdentity::new(sig.public()).destination();
    let kind = format!("{ONTOLOGY}Object");
    let mut chain = Vec::with_capacity(revisions);
    let mut current = Revision::sign(&sig, dest, None, &kind, body(0)).expect("genesis");
    chain.push(current.clone());
    for seq in 1..revisions {
        current = current.successor(&sig, body(seq as u64)).expect("successor");
        chain.push(current.clone());
    }
    let _owner = Owner::create_object(sig, chain, store.clone()).expect("create object");
    (key, dest, current)
}

fn total_stored_revisions(store: &SqliteStore, dest: &Destination) -> usize {
    store.load_records_page(dest, 0, 10_000).expect("load_records_page").len()
}

struct InstrumentedKeys {
    keys: StdMutex<HashMap<Destination, [u8; 64]>>,
    lookups: AtomicUsize,
    delay: Duration,
}

impl InstrumentedKeys {
    fn new() -> Self {
        Self {
            keys: StdMutex::new(HashMap::new()),
            lookups: AtomicUsize::new(0),
            delay: Duration::ZERO,
        }
    }

    fn with_delay(delay: Duration) -> Self {
        Self { keys: StdMutex::new(HashMap::new()), lookups: AtomicUsize::new(0), delay }
    }

    fn insert(&self, dest: Destination, id: &PrivateIdentity) {
        self.keys.lock().expect("keys").insert(dest, id.to_private_key_bytes());
    }

    fn lookup_count(&self) -> usize {
        self.lookups.load(Ordering::SeqCst)
    }

    fn reset_count(&self) {
        self.lookups.store(0, Ordering::SeqCst);
    }
}

impl KeyProvider for InstrumentedKeys {
    fn object_key(
        &self,
        object: &Destination,
    ) -> std::result::Result<Option<PrivateIdentity>, KeyError> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        let Some(bytes) = self.keys.lock().expect("keys").get(object).copied() else {
            return Ok(None);
        };
        PrivateIdentity::from_private_key_bytes(&bytes)
            .map(Some)
            .map_err(|e| KeyError(format!("{e:?}")))
    }
}

struct AllowAll;

impl Policy for AllowAll {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_withdraw(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
}

struct PeerPolicy {
    reader: PublicIdentity,
    editor: PublicIdentity,
}

impl Policy for PeerPolicy {
    fn may_read(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        *who == self.reader || *who == self.editor
    }
    fn may_propose(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        *who == self.editor
    }
    fn may_withdraw(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        *who == self.editor
    }
}

async fn start_lazy_server(
    store: Arc<SqliteStore>,
    keys: Arc<InstrumentedKeys>,
    policy: Arc<dyn Policy + Send + Sync>,
    max_active_destinations: usize,
    max_active_owners: usize,
    history_window: usize,
) -> (u16, Arc<Transport>, Arc<OwnerService>, tokio::task::JoinHandle<()>) {
    let mut cfg = LazyOwnerConfig::new(store, keys);
    cfg.max_active_owners = max_active_owners;
    cfg.history_window = history_window;
    start_server(cfg, policy, max_active_destinations).await
}

async fn start_server(
    cfg: LazyOwnerConfig,
    policy: Arc<dyn Policy + Send + Sync>,
    max_active_destinations: usize,
) -> (u16, Arc<Transport>, Arc<OwnerService>, tokio::task::JoinHandle<()>) {
    let port = free_port();
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Arc::new(Transport::new(TransportConfig::new("lazy-owner", &node_id, false)));
    let resolver = Arc::new(RdoDestinationResolver::new(cfg.store.clone(), cfg.keys.clone()));
    transport.set_destination_resolver(
        resolver,
        LazyDestinationConfig { max_active_destinations, ..LazyDestinationConfig::default() },
    );
    let manager = transport.iface_manager();
    let (server, started) =
        TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()).with_startup_result();
    manager.lock().await.spawn(server, TcpServer::spawn);
    started.await.expect("server start task").expect("server start");

    let service = Arc::new(OwnerService::with_lazy(transport.clone(), policy, system_clock, cfg));
    let runner = service.clone();
    let handle = tokio::spawn(async move {
        let _ = runner.run().await;
    });
    (port, transport, service, handle)
}

async fn start_client(port: u16, id: &PrivateIdentity) -> Arc<Transport> {
    let client = Arc::new(Transport::new(TransportConfig::new("lazy-client", id, false)));
    client
        .iface_manager()
        .lock()
        .await
        .spawn(TcpClient::new(format!("127.0.0.1:{port}")), TcpClient::spawn);
    tokio::time::sleep(Duration::from_millis(150)).await;
    client
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cold_lookup_propose_and_withdraw_over_loopback_transport() {
    let dir = tempdir().expect("tempdir");
    let store = Arc::new(SqliteStore::open(dir.path().join("owner.db")).expect("store"));
    let keys = Arc::new(InstrumentedKeys::new());
    let (key, dest, genesis) = seed_object(&store, 1);
    keys.insert(dest, &key);

    let (port, transport, service, task) =
        start_lazy_server(store.clone(), keys, Arc::new(AllowAll), 16, 16, 2).await;
    // Zero pre-registration.
    assert_eq!(transport.lazy_destination_stats().pinned_destinations, 0);
    assert_eq!(service.memory_stats().pinned_owners, 0);
    assert!(service.owner(&dest).is_none());

    let client_id = PrivateIdentity::new_from_rand(OsRng);
    let client = start_client(port, &client_id).await;
    let resolved = object::resolve(&client, &dest, TIMEOUT).await.expect("resolve cold");
    let link = object::open_link(&client, &client_id, &resolved, TIMEOUT).await.expect("link");

    let now = system_clock();
    let read_res = call(&client, &link, &Request::read(req_id(1), dest, now + 60), TIMEOUT)
        .await
        .expect("read");
    assert_eq!(read_res.status, Status::Applied);
    assert_eq!(read_res.version, Some(genesis.id));
    assert_eq!(read_res.value.as_deref(), Some(genesis.bytes.as_slice()));
    // Lazy owner is never exposed by OwnerService::owner().
    assert!(service.owner(&dest).is_none());
    assert_eq!(service.memory_stats().lazy_active_owners, 1);
    assert_eq!(service.memory_stats().cold_hits, 1);

    let prop_req = Request::propose(req_id(2), dest, genesis.id, body(1), now + 60);
    let prop_res = call(&client, &link, &prop_req, TIMEOUT).await.expect("propose");
    assert_eq!(prop_res.status, Status::Applied);
    let rev1 = resolved
        .verify_revision(prop_res.value.as_deref().expect("rev1 bytes"))
        .expect("verify rev1");
    assert_eq!(prop_res.version, Some(rev1.id));

    let withdraw_req = Request::withdraw(req_id(3), dest, rev1.id, now + 60);
    let w_res = call(&client, &link, &withdraw_req, TIMEOUT).await.expect("withdraw");
    assert_eq!(w_res.status, Status::Applied);
    let w_rev = resolved
        .verify_revision(w_res.value.as_deref().expect("withdrawal bytes"))
        .expect("verify withdrawal");
    assert!(w_rev.is_withdrawal());
    assert_eq!(total_stored_revisions(&store, &dest), 3);

    // After withdrawal, further proposals are rejected.
    let after = Request::propose(req_id(4), dest, w_rev.id, body(2), now + 60);
    let after_res = call(&client, &link, &after, TIMEOUT).await.expect("after withdraw");
    assert_eq!(after_res.status, Status::Rejected);

    let _ = client.teardown_link(&link).await;
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_cold_activation_singleflight_cas_and_replay() {
    let dir = tempdir().expect("tempdir");
    let store = Arc::new(SqliteStore::open(dir.path().join("owner.db")).expect("store"));
    // Add a small key lookup delay so concurrent cold requests overlap on singleflight.
    let keys = Arc::new(InstrumentedKeys::with_delay(Duration::from_millis(60)));
    let (key, dest, genesis) = seed_object(&store, 1);
    keys.insert(dest, &key);

    let (port, _transport, service, task) =
        start_lazy_server(store.clone(), keys, Arc::new(AllowAll), 16, 16, 2).await;

    let client_id = PrivateIdentity::new_from_rand(OsRng);
    let client = start_client(port, &client_id).await;
    let resolved = object::resolve(&client, &dest, TIMEOUT).await.expect("resolve");
    let link = object::open_link(&client, &client_id, &resolved, TIMEOUT).await.expect("link");

    let now = system_clock();
    let shared_req = Request::propose(req_id(99), dest, genesis.id, body(42), now + 120);

    // Launch 16 concurrent requests against the same COLD owner (10 identical replays + 6 distinct).
    let mut handles = Vec::new();
    for i in 0..16u8 {
        let client = client.clone();
        let link = link.clone();
        let req = if i < 10 {
            shared_req.clone()
        } else {
            Request::propose(req_id(100 + i), dest, genesis.id, body(100 + i as u64), now + 120)
        };
        handles.push(tokio::spawn(async move {
            (i, call(&client, &link, &req, TIMEOUT).await.expect("call"))
        }));
    }

    let mut applied_versions = Vec::new();
    let mut replay_results = Vec::new();
    let mut stale_count = 0usize;
    for h in handles {
        let (i, res) = h.await.expect("join");
        if i < 10 {
            replay_results.push(res.clone());
        }
        match res.status {
            Status::Applied => applied_versions.push(res.version.expect("version")),
            Status::Stale => stale_count += 1,
            other => panic!("unexpected status for task {i}: {other:?}"),
        }
    }

    // Exactly one winning proposal committed; all others are either exact replays or Stale.
    assert_eq!(total_stored_revisions(&store, &dest), 2, "must not duplicate commit");
    let first_ver = applied_versions[0];
    assert!(applied_versions.iter().all(|v| *v == first_ver));

    // If the shared_req won, all 10 copies must have identical Applied bytes.
    if replay_results.iter().any(|r| r.status == Status::Applied) {
        let first = replay_results.iter().find(|r| r.status == Status::Applied).unwrap().clone();
        for r in &replay_results {
            assert_eq!(r.status, Status::Applied);
            assert_eq!(r.version, first.version);
            assert_eq!(r.value, first.value);
        }
        assert_eq!(stale_count, 6);
    } else {
        // One distinct proposal won; all 10 shared_req copies must be Stale (and wait: same RequestId replayed!).
        assert_eq!(stale_count, 15);
    }

    let stats = service.memory_stats();
    assert_eq!(stats.cold_hits, 1, "only one cold owner load should happen");
    assert!(
        stats.singleflight_coalesced >= 1,
        "expected concurrent cold activations to coalesce, got {}",
        stats.singleflight_coalesced
    );
    assert_eq!(stats.lazy_active_owners, 1);

    let _ = client.teardown_link(&link).await;
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hard_cap_eviction_and_out_of_window_replay() {
    let dir = tempdir().expect("tempdir");
    let store = Arc::new(SqliteStore::open(dir.path().join("owner.db")).expect("store"));
    let keys = Arc::new(InstrumentedKeys::new());
    let mut objects = Vec::new();
    for _ in 0..30 {
        let (key, dest, genesis) = seed_object(&store, 1);
        keys.insert(dest, &key);
        objects.push((dest, genesis));
    }

    let (port, transport, service, task) =
        start_lazy_server(store.clone(), keys, Arc::new(AllowAll), 8, 8, 2).await;
    let client_id = PrivateIdentity::new_from_rand(OsRng);
    let client = start_client(port, &client_id).await;

    // On object 0, submit 10 sequential revisions and remember revision #1's request & result.
    let (target, genesis0) = objects[0].clone();
    let resolved0 = object::resolve(&client, &target, TIMEOUT).await.expect("resolve 0");
    let link0 = object::open_link(&client, &client_id, &resolved0, TIMEOUT).await.expect("link 0");
    let now = system_clock();
    let mut head = genesis0.id;
    let mut first_prop_req = None;
    let mut first_prop_res = None;
    for seq in 1..=10u64 {
        let req = Request::propose(rand_req_id(), target, head, body(seq), now + 180);
        let res = call(&client, &link0, &req, TIMEOUT).await.expect("propose");
        assert_eq!(res.status, Status::Applied);
        head = res.version.expect("version");
        if seq == 1 {
            first_prop_req = Some(req);
            first_prop_res = Some(res);
        }
        let s = service.memory_stats();
        assert!(s.resident_revisions <= 16, "resident_revisions={}", s.resident_revisions);
    }
    let _ = client.teardown_link(&link0).await;
    assert_eq!(total_stored_revisions(&store, &target), 11);

    // Churn all 30 objects, checking hard caps after each.
    for &(dest, _) in &objects {
        let resolved = object::resolve(&client, &dest, TIMEOUT).await.expect("resolve churn");
        let link =
            object::open_link(&client, &client_id, &resolved, TIMEOUT).await.expect("link churn");
        let read = call(&client, &link, &Request::read(rand_req_id(), dest, now + 180), TIMEOUT)
            .await
            .expect("read churn");
        assert_eq!(read.status, Status::Applied);
        let _ = client.teardown_link(&link).await;

        let ds = transport.lazy_destination_stats();
        let os = service.memory_stats();
        assert!(
            ds.lazy_active_destinations <= 8,
            "lazy_active_destinations exceeded cap: {}",
            ds.lazy_active_destinations
        );
        assert!(
            os.lazy_active_owners <= 8,
            "lazy_active_owners exceeded cap: {}",
            os.lazy_active_owners
        );
        assert!(
            os.resident_revisions <= 16,
            "resident_revisions exceeded cap: {}",
            os.resident_revisions
        );
    }

    assert!(transport.lazy_destination_stats().evictions > 0);
    assert!(service.memory_stats().owner_evictions > 0);

    // Out-of-window replay for revision #1 on object 0 (now evicted and 9 revisions behind head).
    // Closed Links keep their slot until the next sweep, and a Link request is not repeated.
    tokio::time::timeout(TIMEOUT, async {
        while transport.lazy_destination_stats().live_destination_leases >= 8 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("a free slot");
    let link0 =
        object::open_link(&client, &client_id, &resolved0, TIMEOUT).await.expect("reopen 0");
    let replay_res = call(&client, &link0, first_prop_req.as_ref().unwrap(), TIMEOUT)
        .await
        .expect("out-of-window replay");
    assert_eq!(replay_res, first_prop_res.unwrap(), "exact retained bytes must match");
    assert_eq!(total_stored_revisions(&store, &target), 11, "zero duplicate commits");

    let _ = client.teardown_link(&link0).await;
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unauthorized_peer_does_not_activate_cold_owner() {
    let dir = tempdir().expect("tempdir");
    let store = Arc::new(SqliteStore::open(dir.path().join("owner.db")).expect("store"));
    let keys = Arc::new(InstrumentedKeys::new());
    let (key, dest, genesis) = seed_object(&store, 1);
    keys.insert(dest, &key);

    let reader = PrivateIdentity::new_from_rand(OsRng);
    let editor = PrivateIdentity::new_from_rand(OsRng);
    let stranger = PrivateIdentity::new_from_rand(OsRng);
    let policy = Arc::new(PeerPolicy {
        reader: public_identity(reader.as_identity()),
        editor: public_identity(editor.as_identity()),
    });

    let (port, _transport, service, task) = start_lazy_server(store, keys, policy, 16, 16, 2).await;

    let stranger_client = start_client(port, &stranger).await;
    let resolved = object::resolve(&stranger_client, &dest, TIMEOUT).await.expect("resolve");
    let s_link =
        object::open_link(&stranger_client, &stranger, &resolved, TIMEOUT).await.expect("link");
    let now = system_clock();

    for req in [
        Request::read(req_id(1), dest, now + 60),
        Request::propose(req_id(2), dest, genesis.id, body(1), now + 60),
        Request::withdraw(req_id(3), dest, genesis.id, now + 60),
    ] {
        let res = call(&stranger_client, &s_link, &req, TIMEOUT).await.expect("call");
        assert_eq!(res.status, Status::NotAuthorized);
        assert_eq!(res.value, None);
    }
    assert_eq!(service.memory_stats().cold_hits, 0, "unauthorized peer must not activate owner");
    assert_eq!(service.memory_stats().lazy_active_owners, 0);

    // Reader can READ (1 activation), cannot PROPOSE or WITHDRAW.
    let reader_client = start_client(port, &reader).await;
    let r_resolved = object::resolve(&reader_client, &dest, TIMEOUT).await.expect("reader resolve");
    let r_link = object::open_link(&reader_client, &reader, &r_resolved, TIMEOUT)
        .await
        .expect("reader link");
    let denied_prop = call(
        &reader_client,
        &r_link,
        &Request::propose(req_id(4), dest, genesis.id, body(1), now + 60),
        TIMEOUT,
    )
    .await
    .expect("reader propose");
    assert_eq!(denied_prop.status, Status::NotAuthorized);
    assert_eq!(service.memory_stats().cold_hits, 0);

    let denied_w = call(
        &reader_client,
        &r_link,
        &Request::withdraw(req_id(5), dest, genesis.id, now + 60),
        TIMEOUT,
    )
    .await
    .expect("reader withdraw");
    assert_eq!(denied_w.status, Status::NotAuthorized);
    assert_eq!(service.memory_stats().cold_hits, 0);

    let _ = stranger_client.teardown_link(&s_link).await;
    let _ = reader_client.teardown_link(&r_link).await;
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn keyless_record_service_and_outbox_do_not_call_key_provider() {
    let dir = tempdir().expect("tempdir");
    let store = Arc::new(SqliteStore::open(dir.path().join("owner.db")).expect("store"));
    let keys = Arc::new(InstrumentedKeys::new());
    let (target_key, target_dest, _) = seed_object(&store, 1);
    let (rel_key, rel_dest) = {
        let remote_obj = obj_dest(&PrivateIdentity::new_from_rand(OsRng));
        let k = PrivateIdentity::new_from_rand(OsRng);
        let sig = signer(&k);
        let d = ObjectIdentity::new(sig.public()).destination();
        let rel = Relationship {
            source: target_dest,
            kind: "urn:example:tracks".into(),
            destination: remote_obj,
            source_role: None,
            destination_role: None,
        };
        let genesis =
            Revision::sign(&sig, d, None, RELATIONSHIP, rel.into_body()).expect("rel genesis");
        let _owner = Owner::create_object(sig, vec![genesis], store.clone()).expect("create rel");
        (k, d)
    };
    // Also insert a replica for a third object (a Relationship naming `target_dest`) into
    // `rdo_replicas`; OwnerService must NOT expose it as a RecordSource.
    let (replica_dest, replica_record) = {
        let remote_obj = obj_dest(&PrivateIdentity::new_from_rand(OsRng));
        let rk = PrivateIdentity::new_from_rand(OsRng);
        let sig = signer(&rk);
        let rd = ObjectIdentity::new(sig.public()).destination();
        let rel = Relationship {
            source: target_dest,
            kind: "urn:example:replica".into(),
            destination: remote_obj,
            source_role: None,
            destination_role: None,
        };
        let rev = Revision::sign(&sig, rd, None, RELATIONSHIP, rel.into_body()).expect("rep");
        let rec = Owner::for_object(sig, vec![rev]).expect("rep owner").record().expect("rec");
        (rd, rec)
    };
    let sender = signer(&PrivateIdentity::new_from_rand(OsRng)).public().hash();
    store
        .keep(
            &[replica_record],
            &Terms {
                sender,
                now: system_clock(),
                scope: Scope::NamesHeld,
                limits: ReplicaLimits::default(),
            },
        )
        .expect("keep replica");
    assert!(store.record(&replica_dest).expect("store record").is_some());

    keys.insert(target_dest, &target_key);
    keys.insert(rel_dest, &rel_key);

    let (port, transport, service, op_task) =
        start_lazy_server(store.clone(), keys.clone(), Arc::new(AllowAll), 16, 16, 2).await;
    let rec_svc = RecordService::for_owner(service.clone());
    let ref_svc = ReferenceService::for_owner(service.clone(), store.clone());
    let rec_task = tokio::spawn(async move {
        let _ = rec_svc.run().await;
    });
    let ref_task = tokio::spawn(async move {
        let _ = ref_svc.run().await;
    });

    // Resolve the entry object once (this calls KeyProvider for destination resolution).
    let client_id = PrivateIdentity::new_from_rand(OsRng);
    let client = start_client(port, &client_id).await;
    let resolved = object::resolve(&client, &target_dest, TIMEOUT).await.expect("resolve target");
    let link = object::open_link(&client, &client_id, &resolved, TIMEOUT).await.expect("link");

    // Reset KeyProvider counter BEFORE RecordService + Outbox checks.
    keys.reset_count();
    assert_eq!(service.memory_stats().lazy_active_owners, 0);

    // Fetch target_dest, rel_dest (cold owned), and replica_dest (replica only) over /rdo/1/batch.
    let mut fetch = RecordFetch::new(vec![target_dest, rel_dest, replica_dest]);
    let limits = FetchLimits { timeout: TIMEOUT, ..FetchLimits::default() };
    let mut outcomes = HashMap::new();
    while let Some(results) = fetch.next(&client, &link, &limits).await.expect("batch next") {
        outcomes.extend(results);
    }
    assert!(
        matches!(outcomes.get(&target_dest), Some(Outcome::Record(_))),
        "target owned record served"
    );
    assert!(matches!(outcomes.get(&rel_dest), Some(Outcome::Record(_))), "rel owned record served");
    assert!(
        matches!(outcomes.get(&replica_dest), Some(Outcome::NotSupplied)),
        "replica must NOT be exposed by OwnerService RecordSource"
    );
    assert_eq!(keys.lookup_count(), 0, "RecordService must not call KeyProvider");
    assert_eq!(
        service.memory_stats().lazy_active_owners,
        0,
        "RecordService must not hydrate Owner"
    );

    // Outbox recipient computation on cold owned `rel_dest` must also be keyless.
    let mut outbox = Outbox::new(service.clone(), PrivateIdentity::new_from_rand(OsRng));
    outbox.add(&rel_dest);
    let waiting: Vec<Destination> = outbox.waiting().copied().collect();
    // `target_dest` is owned locally so it must NOT be queued; only the remote object is queued.
    assert_eq!(waiting.len(), 1, "expected only remote target in outbox, got {waiting:?}");
    assert_ne!(waiting[0], target_dest);
    assert_eq!(keys.lookup_count(), 0, "Outbox::add must not call KeyProvider");
    assert_eq!(service.memory_stats().lazy_active_owners, 0, "Outbox::add must not hydrate Owner");

    let _ = batch::BATCH_PATH;
    let _ = Provenance { sender, received: 0 };
    let _ = client.teardown_link(&link).await;
    op_task.abort();
    rec_task.abort();
    ref_task.abort();
    drop(transport);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restart_durability_without_preregistration() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("owner.db");
    let keys = Arc::new(InstrumentedKeys::new());
    let (key, dest, genesis) = {
        let store = Arc::new(SqliteStore::open(&db_path).expect("store"));
        seed_object(&store, 1)
    };
    keys.insert(dest, &key);

    let now = system_clock();
    let prop_req = Request::propose(req_id(77), dest, genesis.id, body(1), now + 180);
    let client_id = PrivateIdentity::new_from_rand(OsRng);

    // Instance 1: cold resolve + PROPOSE.
    let first_res = {
        let store = Arc::new(SqliteStore::open(&db_path).expect("store 1"));
        let (port, _transport, _service, task) =
            start_lazy_server(store, keys.clone(), Arc::new(AllowAll), 8, 8, 2).await;
        let client = start_client(port, &client_id).await;
        let resolved = object::resolve(&client, &dest, TIMEOUT).await.expect("resolve 1");
        let link =
            object::open_link(&client, &client_id, &resolved, TIMEOUT).await.expect("link 1");
        let res = call(&client, &link, &prop_req, TIMEOUT).await.expect("propose 1");
        assert_eq!(res.status, Status::Applied);
        let _ = client.teardown_link(&link).await;
        task.abort();
        res
    };

    // Instance 2: reopen same DB with zero pre-registration.
    let store2 = Arc::new(SqliteStore::open(&db_path).expect("store 2"));
    let (port2, transport2, service2, task2) =
        start_lazy_server(store2.clone(), keys, Arc::new(AllowAll), 8, 8, 2).await;
    assert_eq!(transport2.lazy_destination_stats().pinned_destinations, 0);
    assert_eq!(service2.memory_stats().pinned_owners, 0);

    let client2 = start_client(port2, &client_id).await;
    let resolved2 = object::resolve(&client2, &dest, TIMEOUT).await.expect("resolve 2");
    let link2 = object::open_link(&client2, &client_id, &resolved2, TIMEOUT).await.expect("link 2");

    // Pre-restart RequestId replay returns exact retained bytes.
    let replay = call(&client2, &link2, &prop_req, TIMEOUT).await.expect("replay after restart");
    assert_eq!(replay, first_res);
    assert_eq!(total_stored_revisions(&store2, &dest), 2);

    // Head CAS continuity: old genesis is Stale, new head succeeds.
    let stale = call(
        &client2,
        &link2,
        &Request::propose(req_id(78), dest, genesis.id, body(2), now + 180),
        TIMEOUT,
    )
    .await
    .expect("stale check");
    assert_eq!(stale.status, Status::Stale);
    assert_eq!(stale.version, first_res.version);

    let next = call(
        &client2,
        &link2,
        &Request::propose(req_id(79), dest, first_res.version.unwrap(), body(2), now + 180),
        TIMEOUT,
    )
    .await
    .expect("propose 2");
    assert_eq!(next.status, Status::Applied);
    assert_eq!(total_stored_revisions(&store2, &dest), 3);

    let _ = client2.teardown_link(&link2).await;
    task2.abort();
}

/// A change that did not fit the queue must still reach the objects it names.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn outbox_offers_changes_that_overflowed_the_queue() {
    let dir = tempdir().expect("tempdir");
    let store = Arc::new(SqliteStore::open(dir.path().join("owner.db")).expect("store"));
    let keys = Arc::new(InstrumentedKeys::new());
    let [source, before, after] =
        [(); 3].map(|()| obj_dest(&PrivateIdentity::new_from_rand(OsRng)));
    let tracks = |destination| {
        Relationship {
            source,
            kind: "urn:example:tracks".into(),
            destination,
            source_role: None,
            destination_role: None,
        }
        .into_body()
    };
    let key = PrivateIdentity::new_from_rand(OsRng);
    let record = obj_dest(&key);
    let genesis =
        Revision::sign(&signer(&key), record, None, RELATIONSHIP, tracks(before)).expect("genesis");
    let head = genesis.id;
    Owner::create_object(signer(&key), vec![genesis], store.clone()).expect("create");
    keys.insert(record, &key);

    let mut cfg = LazyOwnerConfig::new(store, keys);
    cfg.max_changed_queue = 0;
    let (port, _transport, service, task) = start_server(cfg, Arc::new(AllowAll), 16).await;
    let mut outbox = Outbox::new(service.clone(), PrivateIdentity::new_from_rand(OsRng));
    outbox.add(&record);
    assert!(!outbox.waiting().any(|object| *object == after));

    let client_id = PrivateIdentity::new_from_rand(OsRng);
    let client = start_client(port, &client_id).await;
    let resolved = object::resolve(&client, &record, TIMEOUT).await.expect("resolve");
    let link = object::open_link(&client, &client_id, &resolved, TIMEOUT).await.expect("link");
    let change = Request::propose(req_id(1), record, head, tracks(after), system_clock() + 60);
    let result = call(&client, &link, &change, TIMEOUT).await.expect("propose");
    assert_eq!(result.status, Status::Applied);
    tokio::time::timeout(TIMEOUT, service.changed()).await.expect("reported");
    assert!(service.memory_stats().changed_overflowed);

    // No node answers for these objects, so all of them keep waiting.
    outbox.deliver(Duration::from_millis(200)).await;
    assert!(outbox.waiting().any(|object| *object == after), "the change was lost");
    assert!(!service.memory_stats().changed_overflowed);
    task.abort();
}
