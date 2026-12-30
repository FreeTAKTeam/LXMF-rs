//! Bounded-history owner windowing, out-of-window replay, head-consistent
//! withdrawal parity, two-connection CAS contention, pagination, and SQLite
//! schema v4 migration tests (LXMF-rs #912 Step 2).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rdo_core::cbor::Value;
use rdo_core::relation::{Relationship, RELATIONSHIP};
use rdo_core::revision::{MAX_NAMED, ONTOLOGY};
use rdo_core::store::{
    BoundedOwnerStore, Commit, HistoryWindow, Replay, ReplayKey, StoreError, StoreResult,
};
use rdo_core::{
    Destination, Digest, MemoryStore, ObjectIdentity, OpResult, Owner, OwnerStatement, OwnerStore,
    Policy, PublicIdentity, RdoError, Request, Revision, SigningIdentity, Status,
    DEFAULT_HISTORY_WINDOW,
};

const NOW: u64 = 1_800_000_000;
const EDITOR: PublicIdentity = PublicIdentity([1; 64]);

struct Everyone;

impl Policy for Everyone {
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

fn key(seed: u8) -> SigningIdentity {
    SigningIdentity::from_private_bytes(&[seed; 64])
}

fn object_id(seed: u8) -> Destination {
    ObjectIdentity::new(key(seed).public()).destination()
}

fn obj_body(value: u64) -> BTreeMap<u64, Value> {
    BTreeMap::from([(0, Value::Uint(value))])
}

fn obj_genesis(seed: u8) -> Revision {
    let dest = object_id(seed);
    Revision::sign(&key(seed), dest, None, &format!("{ONTOLOGY}Object"), obj_body(0))
        .expect("genesis")
}

fn dest_num(number: usize) -> Destination {
    let mut dest = [0u8; 16];
    dest[8..].copy_from_slice(&(number as u64).to_be_bytes());
    dest
}

fn rel_body(source: Destination, destination: Destination) -> BTreeMap<u64, Value> {
    Relationship {
        source,
        kind: "urn:example:dependsOn".into(),
        destination,
        source_role: None,
        destination_role: None,
    }
    .into_body()
}

fn req_id(n: u64) -> [u8; 16] {
    let mut id = [0u8; 16];
    id[..8].copy_from_slice(&n.to_be_bytes());
    id
}

fn send(owner: &mut Owner, who: &PublicIdentity, request: &[u8]) -> OpResult {
    let link = owner.object();
    let bytes = owner.handle(Some(who), &link, request, NOW, &Everyone).expect("result");
    OpResult::decode(&bytes).expect("decodes")
}

/// Wrapper around a `BoundedOwnerStore` that lets tests override `load_window`
/// or inject a head advancement right before `withdrawal_targets`.
struct OverrideWindowStore {
    inner: Arc<dyn BoundedOwnerStore>,
    window_override: Option<HistoryWindow>,
    on_withdrawal_targets: Option<Box<dyn Fn() + Send + Sync>>,
}

impl OwnerStore for OverrideWindowStore {
    fn create(
        &self,
        object: &Destination,
        key: Option<&PublicIdentity>,
        chain: &[Revision],
    ) -> StoreResult<()> {
        self.inner.create(object, key, chain)
    }
    fn load(&self, object: &Destination) -> StoreResult<rdo_core::store::Chain> {
        self.inner.load(object)
    }
    fn set_key(&self, object: &Destination, key: &PublicIdentity) -> StoreResult<()> {
        self.inner.set_key(object, key)
    }
    fn set_statement(&self, object: &Destination, statement: Option<&[u8]>) -> StoreResult<()> {
        self.inner.set_statement(object, statement)
    }
    fn replay(&self, key: &ReplayKey, now: u64) -> StoreResult<Option<Replay>> {
        self.inner.replay(key, now)
    }
    fn commit(&self, commit: &Commit<'_>, now: u64) -> StoreResult<()> {
        self.inner.commit(commit, now)
    }
}

impl BoundedOwnerStore for OverrideWindowStore {
    fn exists(&self, object: &Destination) -> StoreResult<bool> {
        self.inner.exists(object)
    }
    fn load_window(
        &self,
        object: &Destination,
        window: usize,
    ) -> StoreResult<Option<HistoryWindow>> {
        if window == 0 {
            return Err(StoreError::Failed("history window must be at least 1".into()));
        }
        if let Some(custom) = &self.window_override {
            return Ok(Some(custom.clone()));
        }
        self.inner.load_window(object, window)
    }
    fn load_revision(&self, object: &Destination, id: &Digest) -> StoreResult<Option<Vec<u8>>> {
        self.inner.load_revision(object, id)
    }
    fn withdrawal_targets(
        &self,
        object: &Destination,
        expected_head: &Digest,
        limit: usize,
    ) -> StoreResult<Vec<Destination>> {
        if let Some(hook) = &self.on_withdrawal_targets {
            hook();
        }
        self.inner.withdrawal_targets(object, expected_head, limit)
    }
    fn load_records_page(
        &self,
        object: &Destination,
        from_seq: u64,
        limit: usize,
    ) -> StoreResult<Vec<(u64, Vec<u8>)>> {
        self.inner.load_records_page(object, from_seq, limit)
    }
}

#[test]
fn window_bounds_and_validation_invariants() {
    assert_eq!(DEFAULT_HISTORY_WINDOW, 2);

    let store = Arc::new(MemoryStore::default());
    let g = obj_genesis(1);
    let r1 = g.successor(&key(1), obj_body(1)).expect("r1");
    let r2 = r1.successor(&key(1), obj_body(2)).expect("r2");
    let r3 = r2.successor(&key(1), obj_body(3)).expect("r3");
    Owner::create_object(
        key(1),
        vec![g.clone(), r1.clone(), r2.clone(), r3.clone()],
        store.clone(),
    )
    .expect("create");

    // W = 0 rejected by both store and Owner.
    assert!(store.load_window(&g.object, 0).is_err());
    assert!(Owner::open_object_window(key(1), store.clone(), 0).is_err());

    // W = 1 and W = 2 open cleanly with exact resident counts.
    let w1 = Owner::open_object_window(key(1), store.clone(), 1).expect("w1");
    assert!(w1.is_windowed());
    assert_eq!(w1.resident_revisions(), 1);
    assert_eq!(w1.resident_revision_bytes(), r3.bytes.len());
    assert_eq!(w1.head().id, r3.id);

    let w2 = Owner::open_object_window(key(1), store.clone(), 2).expect("w2");
    assert!(w2.is_windowed());
    assert_eq!(w2.resident_revisions(), 2);
    assert_eq!(w2.resident_revision_bytes(), r2.bytes.len() + r3.bytes.len());
    assert_eq!(w2.history()[0].id, r2.id);
    assert_eq!(w2.history()[1].id, r3.id);

    // Wrong key -> UnknownObject because v2 destination derives from key.
    assert!(matches!(
        Owner::open_object_window(key(2), store.clone(), 2).err(),
        Some(RdoError::Store(StoreError::UnknownObject))
    ));

    // Helper to test corrupted HistoryWindow shapes.
    let check_bad = |custom: HistoryWindow, window: usize, label: &str| {
        let wrapped = Arc::new(OverrideWindowStore {
            inner: store.clone(),
            window_override: Some(custom),
            on_withdrawal_targets: None,
        });
        assert!(
            Owner::open_object_window(key(1), wrapped, window).is_err(),
            "expected error for {label}"
        );
    };

    // Wrong signature (signed by key 2).
    let wrong_sig =
        Revision::sign(&key(2), g.object, None, &format!("{ONTOLOGY}Object"), obj_body(0))
            .expect("wrong sig");
    check_bad(
        HistoryWindow {
            head: wrong_sig.id,
            head_seq: 0,
            revisions: vec![wrong_sig.bytes],
            key: Some(key(1).public()),
            statement: None,
        },
        2,
        "wrong signature",
    );

    // Wrong object (valid v1 revision signed by key 1 for another destination).
    let foreign_obj = rdo_core::object_destination(&key(1).public(), &[9u8; 16]);
    let wrong_obj =
        Revision::sign(&key(1), foreign_obj, None, &format!("{ONTOLOGY}Object"), obj_body(0))
            .expect("wrong obj");
    check_bad(
        HistoryWindow {
            head: wrong_obj.id,
            head_seq: 0,
            revisions: vec![wrong_obj.bytes],
            key: Some(key(1).public()),
            statement: None,
        },
        2,
        "wrong object",
    );

    // Wrong head digest.
    check_bad(
        HistoryWindow {
            head: [0xff; 32],
            head_seq: 3,
            revisions: vec![r2.bytes.clone(), r3.bytes.clone()],
            key: Some(key(1).public()),
            statement: None,
        },
        2,
        "wrong head",
    );

    // Broken parent->child adjacency (r1 -> r3 skipping r2).
    check_bad(
        HistoryWindow {
            head: r3.id,
            head_seq: 3,
            revisions: vec![r1.bytes.clone(), r3.bytes.clone()],
            key: Some(key(1).public()),
            statement: None,
        },
        2,
        "broken adjacency",
    );

    // Short window that does not reach genesis.
    check_bad(
        HistoryWindow {
            head: r3.id,
            head_seq: 3,
            revisions: vec![r3.bytes.clone()],
            key: Some(key(1).public()),
            statement: None,
        },
        2,
        "short window missing genesis",
    );

    // Genesis appearing past seq 0.
    check_bad(
        HistoryWindow {
            head: g.id,
            head_seq: 2,
            revisions: vec![g.bytes.clone()],
            key: Some(key(1).public()),
            statement: None,
        },
        1,
        "genesis past seq 0",
    );

    // Empty window.
    check_bad(
        HistoryWindow {
            head: r3.id,
            head_seq: 3,
            revisions: Vec::new(),
            key: Some(key(1).public()),
            statement: None,
        },
        2,
        "empty window",
    );

    // Window exceeding requested cap.
    check_bad(
        HistoryWindow {
            head: r3.id,
            head_seq: 3,
            revisions: vec![r1.bytes.clone(), r2.bytes.clone(), r3.bytes.clone()],
            key: Some(key(1).public()),
            statement: None,
        },
        2,
        "oversized window",
    );

    // Malformed owner statement.
    check_bad(
        HistoryWindow {
            head: r3.id,
            head_seq: 3,
            revisions: vec![r2.bytes.clone(), r3.bytes.clone()],
            key: Some(key(1).public()),
            statement: Some(vec![0xde, 0xad, 0xbe, 0xef]),
        },
        2,
        "malformed statement",
    );

    // Valid statement is preserved.
    let stmt = OwnerStatement::issue(&key(1), &key(9), NOW);
    store.set_statement(&g.object, Some(stmt.as_bytes())).expect("set stmt");
    let reopened = Owner::open_object_window(key(1), store.clone(), 2).expect("reopen");
    assert_eq!(reopened.statement(), Some(&stmt));

    // Withdrawal terminality inside window.
    let withdrawn = Revision::withdrawal(&key(1), &[g.clone(), r1.clone(), r2.clone(), r3.clone()])
        .expect("withdraw");
    let after_withdrawn = Revision::sign(
        &key(1),
        g.object,
        Some(withdrawn.id),
        &format!("{ONTOLOGY}Object"),
        obj_body(99),
    )
    .expect("after withdrawn");
    check_bad(
        HistoryWindow {
            head: after_withdrawn.id,
            head_seq: 5,
            revisions: vec![withdrawn.bytes.clone(), after_withdrawn.bytes.clone()],
            key: Some(key(1).public()),
            statement: None,
        },
        2,
        "revision after withdrawal",
    );
}

fn check_out_of_window_replay(store: Arc<dyn BoundedOwnerStore>) {
    let g = obj_genesis(1);
    Owner::create_object(key(1), vec![g.clone()], store.clone()).expect("create");
    let mut owner = Owner::open_object_window(key(1), store.clone(), 2).expect("open window");

    // Issue an initial READ at genesis (seq 0).
    let read0 = Request::read(req_id(100), g.object, NOW + 120).encode();
    let read0_res = send(&mut owner, &EDITOR, &read0);
    assert_eq!(read0_res.status, Status::Applied);
    assert_eq!(read0_res.version, Some(g.id));

    // Append 9 proposals (total 10 revisions: seq 0..=9).
    let mut propose_reqs = Vec::new();
    let mut propose_results = Vec::new();
    for i in 1u64..=9 {
        let req =
            Request::propose(req_id(i), g.object, owner.head().id, obj_body(i), NOW + 120).encode();
        let res = send(&mut owner, &EDITOR, &req);
        assert_eq!(res.status, Status::Applied);
        assert!(owner.resident_revisions() <= 2, "resident count bounded by W=2");
        propose_reqs.push(req);
        propose_results.push(res);
    }

    // Reopen fresh windowed owner and verify exact replay of out-of-window READ and PROPOSE.
    let mut reopened = Owner::open_object_window(key(1), store.clone(), 2).expect("reopen");
    assert_eq!(reopened.resident_revisions(), 2);

    let replayed_read0 = send(&mut reopened, &EDITOR, &read0);
    assert_eq!(replayed_read0, read0_res);
    assert_eq!(reopened.resident_revisions(), 2);

    let replayed_p1 = send(&mut reopened, &EDITOR, &propose_reqs[0]);
    assert_eq!(replayed_p1, propose_results[0]);
    assert_eq!(reopened.resident_revisions(), 2);

    let replayed_p3 = send(&mut reopened, &EDITOR, &propose_reqs[2]);
    assert_eq!(replayed_p3, propose_results[2]);
    assert_eq!(reopened.resident_revisions(), 2);

    // Total stored revisions must remain 10 (0 duplicate commits).
    let full = Owner::open_object(key(1), store.clone()).expect("full open");
    assert_eq!(full.history().len(), 10);
}

#[test]
fn out_of_window_replay_memory() {
    check_out_of_window_replay(Arc::new(MemoryStore::default()));
}

#[cfg(feature = "sqlite")]
#[test]
fn out_of_window_replay_sqlite_and_tamper_fails_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("rdo.db");
    let store = Arc::new(rdo_core::SqliteStore::open(&path).expect("open"));
    check_out_of_window_replay(store.clone());

    let g = obj_genesis(1);
    let read0 = Request::read(req_id(100), g.object, NOW + 120).encode();
    let p1 = Request::propose(req_id(1), g.object, g.id, obj_body(1), NOW + 120).encode();
    let mut owner = Owner::open_object_window(key(1), store.clone(), 2).expect("open window");

    // Corrupt seq 0 bytes (out of window) while keeping revision_id intact.
    let raw = rusqlite::Connection::open(&path).expect("raw");
    raw.execute("UPDATE rdo_revisions SET bytes = x'010203' WHERE seq = 0", []).expect("corrupt");
    let res = send(&mut owner, &EDITOR, &read0);
    assert_eq!(res.status, Status::Error, "corrupt out-of-window row must fail closed");
    assert!(Owner::open_object(key(1), store.clone()).is_err());

    // Delete seq 1 (out of window) so point lookup returns None.
    raw.execute("DELETE FROM rdo_revisions WHERE seq = 1", []).expect("delete");
    let res = send(&mut owner, &EDITOR, &p1);
    assert_eq!(res.status, Status::Error, "deleted out-of-window row must fail closed");
    let count: i64 =
        raw.query_row("SELECT COUNT(*) FROM rdo_revisions", [], |r| r.get(0)).expect("count");
    assert_eq!(count, 9, "no duplicate commit executed on missing replay target");
}

fn check_withdrawal_parity(make_store: impl Fn() -> Arc<dyn BoundedOwnerStore>, extra_revs: usize) {
    let dest = object_id(1);
    let mut history =
        vec![Revision::sign(&key(1), dest, None, RELATIONSHIP, rel_body(dest_num(0), dest_num(1)))
            .expect("genesis")];
    for i in 2..=(1 + extra_revs) {
        let head = history.last().expect("head");
        let next = head.successor(&key(1), rel_body(dest_num(0), dest_num(i))).expect("next");
        history.push(next);
    }

    let full_store = make_store();
    let win_store = make_store();
    let mut full_owner =
        Owner::create_object(key(1), history.clone(), full_store).expect("create full");
    Owner::create_object(key(1), history.clone(), win_store.clone()).expect("create win");
    let mut win_owner = Owner::open_object_window(key(1), win_store.clone(), 2).expect("open win");

    let head_id = full_owner.head().id;
    let withdraw_req = Request::withdraw(req_id(999_999), dest, head_id, NOW + 60).encode();
    let full_res = send(&mut full_owner, &EDITOR, &withdraw_req);
    let win_res = send(&mut win_owner, &EDITOR, &withdraw_req);
    assert_eq!(full_res.status, Status::Applied);
    assert_eq!(win_res, full_res, "withdrawal result bytes must match byte-for-byte");
    assert_eq!(win_owner.head().bytes, full_owner.head().bytes);
    assert_eq!(win_owner.head().withdrawn_from.len(), (2 + extra_revs).min(MAX_NAMED));
    assert_eq!(win_owner.resident_revisions(), 2.min(history.len() + 1));
}

#[test]
fn withdrawal_parity_below_at_and_above_max_named_memory() {
    // Distinct targets = 2 + extra_revs.
    check_withdrawal_parity(|| Arc::new(MemoryStore::default()), 3); // 5 < MAX_NAMED
    check_withdrawal_parity(|| Arc::new(MemoryStore::default()), MAX_NAMED - 2); // == MAX_NAMED
    check_withdrawal_parity(|| Arc::new(MemoryStore::default()), MAX_NAMED + 1);
    // > MAX_NAMED
}

#[cfg(feature = "sqlite")]
#[test]
fn withdrawal_parity_below_at_and_above_max_named_sqlite() {
    let dir = tempfile::tempdir().expect("tempdir");
    let counter = std::sync::atomic::AtomicUsize::new(0);
    let make = || {
        let n = counter.fetch_add(1, Ordering::Relaxed);
        Arc::new(rdo_core::SqliteStore::open(dir.path().join(format!("w{n}.db"))).expect("open"))
            as Arc<dyn BoundedOwnerStore>
    };
    check_withdrawal_parity(make, 3);
    check_withdrawal_parity(make, MAX_NAMED - 2);
    check_withdrawal_parity(make, MAX_NAMED + 1);
}

#[test]
fn withdrawal_retries_on_conflict_when_head_advances() {
    let dest = object_id(1);
    let genesis =
        Revision::sign(&key(1), dest, None, RELATIONSHIP, rel_body(dest_num(0), dest_num(1)))
            .expect("genesis");
    let store = Arc::new(MemoryStore::default());
    Owner::create_object(key(1), vec![genesis.clone()], store.clone()).expect("create");

    // Direct store check: wrong expected_head -> Conflict.
    assert_eq!(store.withdrawal_targets(&dest, &[0xaa; 32], MAX_NAMED), Err(StoreError::Conflict));
    assert_eq!(
        store.withdrawal_targets(&dest_num(999), &genesis.id, MAX_NAMED),
        Err(StoreError::UnknownObject)
    );
    let targets = store.withdrawal_targets(&dest, &genesis.id, MAX_NAMED).expect("targets");
    assert_eq!(targets, BTreeSet::from([dest_num(0), dest_num(1)]).into_iter().collect::<Vec<_>>());

    // Simulate a concurrent owner advancing head right before withdrawal_targets runs.
    let fired = Arc::new(AtomicBool::new(false));
    let fired_hook = fired.clone();
    let store_hook = store.clone();
    let g_clone = genesis.clone();
    let hook_store = Arc::new(OverrideWindowStore {
        inner: store.clone(),
        window_override: None,
        on_withdrawal_targets: Some(Box::new(move || {
            if !fired_hook.swap(true, Ordering::SeqCst) {
                let mut rival = Owner::open_object(key(1), store_hook.clone()).expect("rival");
                let req = Request::propose(
                    req_id(77),
                    dest,
                    g_clone.id,
                    rel_body(dest_num(0), dest_num(2)),
                    NOW + 60,
                )
                .encode();
                let res = send(&mut rival, &EDITOR, &req);
                assert_eq!(res.status, Status::Applied);
            }
        })),
    });

    let mut owner = Owner::open_object_window(key(1), hook_store, 2).expect("open window");
    let withdraw = Request::withdraw(req_id(88), dest, genesis.id, NOW + 60).encode();
    let res = send(&mut owner, &EDITOR, &withdraw);
    assert!(fired.load(Ordering::SeqCst), "conflict hook fired");
    assert_eq!(res.status, Status::Stale, "reloaded head turned stale withdrawal into Stale");
    assert_ne!(res.version, Some(genesis.id));
    assert_eq!(res.version, Some(owner.head().id));
    assert!(!owner.head().is_withdrawal());
}

#[cfg(feature = "sqlite")]
#[test]
fn two_connection_concurrent_cas_contention_windowed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("cas.db");
    let g = obj_genesis(1);
    Owner::create_object(
        key(1),
        vec![g.clone()],
        Arc::new(rdo_core::SqliteStore::open(&path).expect("init")),
    )
    .expect("create");

    const PROPOSALS: u64 = 30;
    let total_applied: usize = std::thread::scope(|scope| {
        let handles: Vec<_> = (0u8..2)
            .map(|worker| {
                let path = path.clone();
                scope.spawn(move || {
                    // Distinct SqliteStore connection per thread.
                    let store = Arc::new(rdo_core::SqliteStore::open(&path).expect("open conn"));
                    let mut owner = Owner::open_object_window(key(1), store, 2).expect("open win");
                    let who = PublicIdentity([20 + worker; 64]);
                    let mut applied = 0usize;
                    for i in 0..PROPOSALS {
                        let expected = owner.head().id;
                        let req = Request::propose(
                            req_id(i),
                            g.object,
                            expected,
                            obj_body((u64::from(worker) << 16) | i),
                            NOW + 120,
                        )
                        .encode();
                        let res = send(&mut owner, &who, &req);
                        assert!(owner.resident_revisions() <= 2);
                        match res.status {
                            Status::Applied => applied += 1,
                            Status::Stale => assert_ne!(res.version, Some(expected)),
                            Status::Error => {} // Lost COMMIT_ATTEMPTS consecutive races.
                            other => panic!("unexpected status {other:?}"),
                        }
                    }
                    applied
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("worker")).sum()
    });

    assert!(total_applied >= PROPOSALS as usize, "applied={total_applied}");
    let verify_store = Arc::new(rdo_core::SqliteStore::open(&path).expect("verify"));
    let full = Owner::open_object(key(1), verify_store).expect("full");
    assert_eq!(full.history().len(), total_applied + 1, "every APPLIED is exactly one revision");
}

#[test]
fn load_records_page_covers_genesis_and_multiple_pages() {
    let store = Arc::new(MemoryStore::default());
    check_paging(store);
}

#[cfg(feature = "sqlite")]
#[test]
fn load_records_page_sqlite() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Arc::new(rdo_core::SqliteStore::open(dir.path().join("page.db")).expect("open"));
    check_paging(store);
}

fn check_paging(store: Arc<dyn BoundedOwnerStore>) {
    let g = obj_genesis(1);
    let mut chain = vec![g.clone()];
    for i in 1u64..=6 {
        let next = chain.last().expect("last").successor(&key(1), obj_body(i)).expect("next");
        chain.push(next);
    }
    Owner::create_object(key(1), chain.clone(), store.clone()).expect("create");

    assert!(store.exists(&g.object).expect("exists"));
    assert!(!store.exists(&object_id(2)).expect("not exists"));
    assert!(store.load_records_page(&g.object, 0, 0).expect("limit 0").is_empty());
    assert!(store.load_records_page(&g.object, 100, 10).expect("past end").is_empty());
    assert!(store.load_records_page(&object_id(2), 0, 10).expect("unknown").is_empty());

    let mut collected = Vec::new();
    let mut from = 0u64;
    loop {
        let page = store.load_records_page(&g.object, from, 2).expect("page");
        if page.is_empty() {
            break;
        }
        from = page.last().expect("last").0 + 1;
        collected.extend(page);
    }
    assert_eq!(collected.len(), chain.len());
    for (idx, (seq, bytes)) in collected.iter().enumerate() {
        assert_eq!(*seq, idx as u64);
        assert_eq!(*bytes, chain[idx].bytes);
    }
}

#[cfg(feature = "sqlite")]
#[test]
fn schema_v4_migration_from_v3_resume_and_corrupt_rejection() {
    let dir = tempfile::tempdir().expect("tempdir");
    let v3_path = dir.path().join("v3.db");
    let g = obj_genesis(1);
    let r1 = g.successor(&key(1), obj_body(1)).expect("r1");
    let r2 = r1.successor(&key(1), obj_body(2)).expect("r2");
    let req = Request::propose(req_id(1), g.object, g.id, obj_body(1), NOW + 60).encode();

    // Create a fresh DB, commit a revision with replay record, then downgrade to genuine schema v3
    // (no `revision_id` column and no `idx_rdo_revisions_object_id` index).
    let applied = {
        let store = Arc::new(rdo_core::SqliteStore::open(&v3_path).expect("open"));
        let mut owner =
            Owner::create_object(key(1), vec![g.clone()], store.clone()).expect("create");
        let applied = send(&mut owner, &EDITOR, &req);
        assert_eq!(applied.status, Status::Applied);
        let r2_req = Request::propose(req_id(2), g.object, r1.id, obj_body(2), NOW + 60).encode();
        assert_eq!(send(&mut owner, &EDITOR, &r2_req).status, Status::Applied);
        applied
    };

    let downgrade_to_v3 = |path: &std::path::Path| {
        let conn = rusqlite::Connection::open(path).expect("raw");
        conn.execute_batch(
            "CREATE TABLE rdo_revisions_v3 (
                object BLOB NOT NULL, seq INTEGER NOT NULL, bytes BLOB NOT NULL,
                PRIMARY KEY(object, seq)
             );
             INSERT INTO rdo_revisions_v3(object, seq, bytes)
                SELECT object, seq, bytes FROM rdo_revisions;
             DROP TABLE rdo_revisions;
             ALTER TABLE rdo_revisions_v3 RENAME TO rdo_revisions;
             PRAGMA user_version = 3;",
        )
        .expect("downgrade to v3");
    };
    downgrade_to_v3(&v3_path);

    // Reopen migrates v3 -> v4 cleanly.
    {
        let store = Arc::new(rdo_core::SqliteStore::open(&v3_path).expect("migrate v3->v4"));
        let conn = rusqlite::Connection::open(&v3_path).expect("raw");
        let version: i64 =
            conn.pragma_query_value(None, "user_version", |r| r.get(0)).expect("version");
        assert_eq!(version, 4);

        // NOT NULL enforced.
        assert!(conn
            .execute(
                "INSERT INTO rdo_revisions(object, seq, bytes, revision_id) VALUES (?1, 99, ?2, NULL)",
                rusqlite::params![g.object, g.bytes],
            )
            .is_err());
        // UNIQUE (object, revision_id) enforced.
        assert!(conn
            .execute(
                "INSERT INTO rdo_revisions(object, seq, bytes, revision_id) VALUES (?1, 99, ?2, ?3)",
                rusqlite::params![g.object, g.bytes, g.id],
            )
            .is_err());

        // Point lookups, replay, and windowing all work on migrated DB.
        assert_eq!(store.load_revision(&g.object, &g.id).expect("load rev"), Some(g.bytes.clone()));
        assert_eq!(
            store.load_revision(&g.object, &r1.id).expect("load rev"),
            Some(r1.bytes.clone())
        );
        assert_eq!(
            store.load_revision(&g.object, &r2.id).expect("load rev"),
            Some(r2.bytes.clone())
        );
        let mut owner = Owner::open_object_window(key(1), store.clone(), 2).expect("open win");
        assert_eq!(
            send(&mut owner, &EDITOR, &req),
            applied,
            "replay preserved across v4 migration"
        );
    }

    // Resume test: simulate an interrupted partial backfill (`revision_id` column exists,
    // seq 0 filled, seq 1..2 still NULL, user_version = 3).
    let resume_path = dir.path().join("resume.db");
    std::fs::copy(&v3_path, &resume_path).expect("copy");
    downgrade_to_v3(&resume_path);
    {
        let conn = rusqlite::Connection::open(&resume_path).expect("raw");
        conn.execute_batch("ALTER TABLE rdo_revisions ADD COLUMN revision_id BLOB;")
            .expect("add col");
        conn.execute(
            "UPDATE rdo_revisions SET revision_id = ?1 WHERE object = ?2 AND seq = 0",
            rusqlite::params![g.id, g.object],
        )
        .expect("partial fill");
    }
    {
        let store = Arc::new(rdo_core::SqliteStore::open(&resume_path).expect("resume migrate"));
        let conn = rusqlite::Connection::open(&resume_path).expect("raw");
        let version: i64 =
            conn.pragma_query_value(None, "user_version", |r| r.get(0)).expect("version");
        assert_eq!(version, 4);
        assert_eq!(store.load_revision(&g.object, &r1.id).expect("r1"), Some(r1.bytes.clone()));
        assert_eq!(store.load_revision(&g.object, &r2.id).expect("r2"), Some(r2.bytes.clone()));
    }

    // Corrupt row test: migration rejects unparseable revision bytes with StoreError::Corrupt.
    let corrupt_path = dir.path().join("corrupt.db");
    std::fs::copy(&v3_path, &corrupt_path).expect("copy");
    downgrade_to_v3(&corrupt_path);
    {
        let conn = rusqlite::Connection::open(&corrupt_path).expect("raw");
        conn.execute("UPDATE rdo_revisions SET bytes = x'deadbeef' WHERE seq = 1", [])
            .expect("corrupt");
    }
    let err = rdo_core::SqliteStore::open(&corrupt_path).err().expect("must fail");
    assert!(matches!(err, StoreError::Corrupt(_)), "expected Corrupt, got {err:?}");
}
