//! Durable owner commits: restarts, crashes, races, corrupt data and bounds.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use rdo_core::cbor::Value;
use rdo_core::revision::ONTOLOGY;
use rdo_core::store::{Chain, Commit, Replay, ReplayKey, ReplayLimits, StoreResult};
use rdo_core::{
    object_destination, Destination, Digest, MemoryStore, OpResult, Owner, OwnerStore, Policy,
    PublicIdentity, RdoError, Request, Revision, SigningIdentity, SqliteStore, Status, StoreError,
};
use rusqlite::Connection;

const NOW: u64 = 1_800_000_000;
const EDITOR: PublicIdentity = PublicIdentity([1; 64]);
const OTHER: PublicIdentity = PublicIdentity([2; 64]);

struct Everyone;

impl Policy for Everyone {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
}

struct Nobody;

impl Policy for Nobody {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
}

fn key(seed: u8) -> SigningIdentity {
    SigningIdentity::from_private_bytes(&[seed; 64])
}

fn body(value: u64) -> BTreeMap<u64, Value> {
    BTreeMap::from([(0, Value::Uint(value))])
}

fn genesis(seed: u8) -> Revision {
    let object = object_destination(&key(seed).public(), &[seed; 16]);
    Revision::sign(&key(seed), object, None, &format!("{ONTOLOGY}Object"), body(0))
        .expect("genesis")
}

fn sqlite(path: &Path) -> Arc<SqliteStore> {
    Arc::new(SqliteStore::open(path).expect("open store"))
}

/// A database with object 1 at genesis, and its path.
fn database() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("rdo.db");
    Owner::create(key(1), vec![genesis(1)], sqlite(&path)).expect("create");
    (dir, path)
}

fn open(path: &Path) -> Owner {
    Owner::open(key(1), &genesis(1).object, sqlite(path)).expect("open owner")
}

fn propose(id: u8, expected: Digest, value: u64) -> Vec<u8> {
    Request::propose([id; 16], genesis(1).object, expected, body(value), NOW + 60).encode()
}

fn read(id: u8) -> Vec<u8> {
    Request::read([id; 16], genesis(1).object, NOW + 60).encode()
}

fn send_at(owner: &mut Owner, who: &PublicIdentity, request: &[u8], now: u64) -> OpResult {
    let link = owner.object();
    let result = owner.handle(Some(who), &link, request, now, &Everyone).expect("result");
    OpResult::decode(&result).expect("decodes")
}

fn send(owner: &mut Owner, request: &[u8]) -> OpResult {
    send_at(owner, &EDITOR, request, NOW)
}

#[test]
fn lost_response_is_replayed_after_a_restart() {
    let (_dir, path) = database();
    let request = propose(1, genesis(1).id, 7);
    let applied = send(&mut open(&path), &request);
    assert_eq!(applied.status, Status::Applied);

    let mut owner = open(&path);
    assert_eq!(Some(owner.head().id), applied.version);
    assert_eq!(send(&mut owner, &request), applied, "identical bytes return the retained result");
    let conflicting = send(&mut owner, &propose(1, genesis(1).id, 8));
    assert_eq!((conflicting.status, conflicting.version), (Status::Rejected, None));
    assert_eq!(send(&mut owner, &read(1)).status, Status::Rejected, "one ID, one request");

    // The result stays the one of that commit when the head moves on.
    let head = owner.head().id;
    assert_eq!(send(&mut owner, &propose(2, head, 9)).status, Status::Applied);
    assert_eq!(send(&mut open(&path), &request), applied);

    // Current authorization comes before replay.
    let link = owner.object();
    let denied = owner.handle(Some(&EDITOR), &link, &request, NOW, &Nobody).expect("result");
    let denied = OpResult::decode(&denied).expect("decodes");
    assert_eq!((denied.status, denied.version), (Status::NotAuthorized, None));

    // An expired request is refused, not replayed and not executed again.
    assert_eq!(send_at(&mut owner, &EDITOR, &request, NOW + 60).status, Status::Rejected);
    assert_eq!(open(&path).history().len(), 3);
}

#[test]
fn an_expired_record_frees_its_request_id() {
    let (_dir, path) = database();
    let mut owner = open(&path);
    assert_eq!(send(&mut owner, &read(1)).status, Status::Applied);
    let later = NOW + 60;
    let reused = Request::read([1; 16], owner.object(), later + 60).encode();
    assert_eq!(send(&mut owner, &reused).status, Status::Rejected, "still retained");
    assert_eq!(send_at(&mut owner, &EDITOR, &reused, later).status, Status::Applied);
    let rows = "SELECT COUNT(*) FROM rdo_replay";
    let rows: i64 = raw(&path).query_row(rows, [], |row| row.get(0)).expect("count");
    assert_eq!(rows, 1, "the expired record is deleted");
}

#[test]
fn requests_outside_their_lifetime_leave_no_record() {
    let (_dir, path) = database();
    let mut owner = open(&path);
    let endless = Request::read([1; 16], owner.object(), u64::MAX).encode();
    assert_eq!(send(&mut owner, &endless).status, Status::Rejected);
    assert_eq!(send_at(&mut owner, &EDITOR, &read(2), NOW + 60).status, Status::Rejected);
    let rows = "SELECT COUNT(*) FROM rdo_replay";
    let rows: i64 = raw(&path).query_row(rows, [], |row| row.get(0)).expect("count");
    assert_eq!(rows, 0);
}

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    BeforeCommit,
    AfterCommit,
}

/// Fails the next commit, before or after the inner store made it durable.
struct Faulty<S> {
    inner: S,
    fault: Mutex<Fault>,
}

impl<S: OwnerStore> OwnerStore for Faulty<S> {
    fn create(
        &self,
        object: &Destination,
        key: Option<&PublicIdentity>,
        chain: &[Revision],
    ) -> StoreResult<()> {
        self.inner.create(object, key, chain)
    }
    fn set_key(&self, object: &Destination, key: &PublicIdentity) -> StoreResult<()> {
        self.inner.set_key(object, key)
    }
    fn load(&self, object: &Destination) -> StoreResult<Chain> {
        self.inner.load(object)
    }
    fn set_statement(&self, object: &Destination, statement: Option<&[u8]>) -> StoreResult<()> {
        self.inner.set_statement(object, statement)
    }
    fn replay(&self, key: &ReplayKey, now: u64) -> StoreResult<Option<Replay>> {
        self.inner.replay(key, now)
    }
    fn commit(&self, commit: &Commit<'_>, now: u64) -> StoreResult<()> {
        let fault = std::mem::replace(&mut *self.fault.lock().expect("fault"), Fault::None);
        if fault != Fault::BeforeCommit {
            self.inner.commit(commit, now)?;
        }
        match fault {
            Fault::None => Ok(()),
            _ => Err(StoreError::Failed("injected".into())),
        }
    }
}

fn failed_commit_is_not_applied(store: impl OwnerStore + 'static) {
    let store = Arc::new(Faulty { inner: store, fault: Mutex::new(Fault::None) });
    let mut owner = Owner::create(key(1), vec![genesis(1)], store.clone()).expect("create");
    for (round, fault) in [Fault::BeforeCommit, Fault::AfterCommit].into_iter().enumerate() {
        let (id, head, length) = (round as u8, owner.head().id, owner.history().len());
        let request = propose(id, head, round as u64 + 1);
        *store.fault.lock().expect("fault") = fault;
        let failed = send(&mut owner, &request);
        assert_eq!((failed.status, failed.version, failed.value), (Status::Error, None, None));
        assert_eq!(owner.head().id, head, "nothing changes in memory");
        // The retry commits it, or finds that it was committed after all.
        let applied = send(&mut owner, &request);
        assert_eq!(applied.status, Status::Applied);
        assert_eq!(applied.version, Some(owner.head().id));
        assert_eq!(owner.history().len(), length + 1, "exactly one commit");
    }
}

#[test]
fn failed_commits_are_not_applied() {
    failed_commit_is_not_applied(MemoryStore::default());
    let dir = tempfile::tempdir().expect("tempdir");
    failed_commit_is_not_applied(SqliteStore::open(dir.path().join("rdo.db")).expect("store"));
}

fn raw(path: &Path) -> Connection {
    Connection::open(path).expect("raw connection")
}

#[test]
fn an_interrupted_transaction_leaves_nothing_behind() {
    let (_dir, path) = database();
    let mut owner = open(&path);
    // The replay record is the last write: the revision and head precede it.
    raw(&path)
        .execute_batch(
            "CREATE TRIGGER fail BEFORE INSERT ON rdo_replay
             BEGIN SELECT RAISE(ABORT, 'injected'); END;",
        )
        .expect("trigger");
    let request = propose(1, genesis(1).id, 7);
    assert_eq!(send(&mut owner, &request).status, Status::Error);
    let count = "SELECT (SELECT COUNT(*) FROM rdo_revisions), (SELECT COUNT(*) FROM rdo_replay)";
    let rows: (i64, i64) =
        raw(&path).query_row(count, [], |r| Ok((r.get(0)?, r.get(1)?))).expect("count");
    assert_eq!(rows, (1, 0));
    assert_eq!(open(&path).head().id, genesis(1).id);
    raw(&path).execute_batch("DROP TRIGGER fail").expect("drop trigger");
    assert_eq!(send(&mut owner, &request).status, Status::Applied);
    assert_eq!(open(&path).history().len(), 2);
}

#[test]
fn two_owners_cannot_commit_on_the_same_head() {
    let (_dir, path) = database();
    let (mut first, mut second) = (open(&path), open(&path));
    let request = propose(1, genesis(1).id, 7);
    let applied = send(&mut first, &request);
    assert_eq!(applied.status, Status::Applied);
    assert_eq!(second.head().id, genesis(1).id, "it has not seen the commit");

    let stale = send(&mut second, &propose(2, genesis(1).id, 8));
    assert_eq!((stale.status, stale.version), (Status::Stale, applied.version));
    assert_eq!(send(&mut second, &request), applied, "either owner returns the retained result");

    // The same without a prior conflict, and for READ.
    let request = propose(3, second.head().id, 9);
    let second_change = send(&mut second, &request);
    assert_eq!(second_change.status, Status::Applied);
    assert_eq!(send(&mut first, &request), second_change);
    let mut third = open(&path);
    let request = propose(4, third.head().id, 10);
    let third_change = send(&mut third, &request);
    assert_eq!(send(&mut second, &read(5)).version, third_change.version, "READ is current");
}

#[test]
fn concurrent_owners_commit_each_head_once() {
    const OWNERS: u8 = 4;
    const PROPOSALS: u8 = 25;
    let (_dir, path) = database();
    let applied: usize = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..OWNERS)
            .map(|worker| {
                let mut owner = open(&path);
                scope.spawn(move || {
                    let who = PublicIdentity([10 + worker; 64]);
                    let mut applied = 0;
                    for id in 0..PROPOSALS {
                        let expected = owner.head().id;
                        let request = propose(id, expected, u64::from(worker) << 8 | 1);
                        let result = send_at(&mut owner, &who, &request, NOW);
                        match result.status {
                            Status::Applied => applied += 1,
                            Status::Stale => assert_ne!(result.version, Some(expected)),
                            // Lost the race COMMIT_ATTEMPTS times in a row.
                            other => assert_eq!(other, Status::Error),
                        }
                    }
                    applied
                })
            })
            .collect();
        workers.into_iter().map(|worker| worker.join().expect("worker")).sum()
    });
    assert!(applied >= usize::from(PROPOSALS), "{applied}");
    assert_eq!(open(&path).history().len(), applied + 1, "every APPLIED is one revision");
}

#[test]
fn missing_or_altered_rows_are_errors() {
    let object = genesis(1).object;
    let damage = [
        "DELETE FROM rdo_revisions WHERE seq = 0",
        "DELETE FROM rdo_revisions WHERE seq = 1",
        "DELETE FROM rdo_revisions WHERE seq = 2",
        "DELETE FROM rdo_revisions",
        "DELETE FROM rdo_objects",
        "UPDATE rdo_objects SET head = zeroblob(32)",
        "UPDATE rdo_revisions SET bytes = x'00' WHERE seq = 1",
        "UPDATE rdo_revisions SET bytes = 'text' WHERE seq = 1",
        "UPDATE rdo_revisions SET bytes =
            CAST(substr(bytes, 1, length(bytes) - 1) || x'00' AS BLOB) WHERE seq = 2",
    ];
    for sql in damage {
        let (_dir, path) = database();
        let mut owner = open(&path);
        for id in 1..=2 {
            let request = propose(id, owner.head().id, id.into());
            assert_eq!(send(&mut owner, &request).status, Status::Applied);
        }
        assert!(raw(&path).execute(sql, []).expect(sql) > 0, "{sql}");
        let error = Owner::open(key(1), &object, sqlite(&path)).err().expect(sql);
        assert_ne!(error, RdoError::Store(StoreError::UnknownObject), "{sql}");
    }
}

#[test]
fn an_unreadable_retained_result_is_not_executed_again() {
    for sql in ["UPDATE rdo_replay SET version = NULL", "UPDATE rdo_replay SET status = 99"] {
        let (_dir, path) = database();
        let request = propose(1, genesis(1).id, 7);
        assert_eq!(send(&mut open(&path), &request).status, Status::Applied);
        raw(&path).execute(sql, []).expect(sql);
        assert_eq!(send(&mut open(&path), &request).status, Status::Error, "{sql}");
        assert_eq!(open(&path).history().len(), 2);
    }
}

#[test]
fn opening_refuses_other_objects_keys_and_databases() {
    let (dir, path) = database();
    let object = genesis(1).object;
    let unknown = Owner::open(key(2), &genesis(2).object, sqlite(&path)).err();
    assert_eq!(unknown, Some(RdoError::Store(StoreError::UnknownObject)));
    let wrong_key = Owner::open(key(2), &object, sqlite(&path)).err();
    assert_eq!(wrong_key, Some(RdoError::InvalidSignature));
    let again = Owner::create(key(1), vec![genesis(1)], sqlite(&path)).err();
    assert_eq!(again, Some(RdoError::Store(StoreError::ObjectExists)));

    raw(&path).pragma_update(None, "user_version", 99).expect("version");
    assert!(matches!(SqliteStore::open(&path), Err(StoreError::Failed(_))), "newer schema");
    let foreign = dir.path().join("foreign.db");
    raw(&foreign).execute_batch("CREATE TABLE theirs(x)").expect("foreign");
    assert!(matches!(SqliteStore::open(&foreign), Err(StoreError::Failed(_))));
    let garbage = dir.path().join("garbage.db");
    std::fs::write(&garbage, [7u8; 8192]).expect("garbage");
    assert!(matches!(SqliteStore::open(&garbage), Err(StoreError::Corrupt(_))));
    assert!(SqliteStore::open(":memory:").is_err(), "a memory database is not durable");
}

/// The first schema had no owner statements.
#[test]
fn a_database_of_the_first_schema_is_upgraded() {
    let (_dir, path) = database();
    let request = propose(1, genesis(1).id, 7);
    let applied = send(&mut open(&path), &request);
    raw(&path)
        .execute_batch(
            "DROP TABLE rdo_replicas; DROP TABLE rdo_references; DROP TABLE rdo_replica_usage;
             ALTER TABLE rdo_objects DROP COLUMN key;
             ALTER TABLE rdo_objects DROP COLUMN statement;
             PRAGMA user_version = 1;",
        )
        .expect("downgrade");
    let mut owner = open(&path);
    assert_eq!((owner.history().len(), owner.statement()), (2, None));
    assert_eq!(send(&mut owner, &request), applied, "replay records are kept");
    let version: i64 =
        raw(&path).pragma_query_value(None, "user_version", |row| row.get(0)).expect("version");
    assert_eq!(version, 4);
    let has_index: bool = raw(&path)
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name='idx_rdo_revisions_object_id')",
            [],
            |row| row.get(0),
        )
        .expect("index");
    assert!(has_index);
}

#[test]
fn one_database_holds_independent_objects() {
    let (_dir, path) = database();
    let store = sqlite(&path);
    let mut second = Owner::create(key(2), vec![genesis(2)], store.clone()).expect("second");
    let request = propose(1, genesis(1).id, 7);
    assert_eq!(send(&mut open(&path), &request).status, Status::Applied);
    // The same caller and request ID on another object is another request.
    let own = Request::read([1; 16], second.object(), NOW + 60).encode();
    assert_eq!(send(&mut second, &own).version, Some(genesis(2).id));
    assert_eq!(second.history().len(), 1);
}

/// Requests of 60 bytes each cost about 320 bytes: two fit one caller, three
/// fit the store.
fn replay_records_are_bounded(open_store: impl Fn(ReplayLimits) -> Arc<dyn OwnerStore>) {
    let cost = read(1).len() + 256;
    let store = open_store(ReplayLimits { per_initiator: 2 * cost, total: 3 * cost });
    let mut owner = Owner::create(key(1), vec![genesis(1)], store).expect("create");
    let mut status = |who: &PublicIdentity, id: u8, now: u64| {
        let request = Request::read([id; 16], genesis(1).object, NOW + 60 + u64::from(id));
        send_at(&mut owner, who, &request.encode(), now).status
    };
    assert_eq!(status(&EDITOR, 1, NOW), Status::Applied);
    assert_eq!(status(&EDITOR, 2, NOW), Status::Applied);
    assert_eq!(status(&EDITOR, 3, NOW), Status::Error, "new work is refused");
    assert_eq!(status(&EDITOR, 1, NOW), Status::Applied, "retained results still answer");
    assert_eq!(status(&OTHER, 4, NOW), Status::Applied, "another caller has its own share");
    assert_eq!(status(&OTHER, 5, NOW), Status::Error, "the store is full");
    assert_eq!(status(&EDITOR, 3, NOW + 61), Status::Applied, "record 1 has expired");
    assert_eq!(status(&EDITOR, 6, NOW + 61), Status::Error);
}

#[test]
fn replay_records_are_bounded_in_both_stores() {
    replay_records_are_bounded(|limits| Arc::new(MemoryStore::with_limits(limits)));
    let dir = tempfile::tempdir().expect("tempdir");
    replay_records_are_bounded(|limits| {
        let path = dir.path().join("rdo.db");
        Arc::new(SqliteStore::open_with_limits(path, limits).expect("store"))
    });
}

/// Child process of [`killed_owner_keeps_every_reported_commit`].
#[test]
#[ignore = "helper process, started by another test"]
fn crash_child() {
    let path = PathBuf::from(std::env::var_os("RDO_CRASH_DB").expect("RDO_CRASH_DB"));
    let mut owner = open(&path);
    for value in 0u64.. {
        let request = crash_request(value, owner.head().id);
        let result = send(&mut owner, &request);
        assert_eq!(result.status, Status::Applied);
        println!("ack {}", hex::encode(result.version.expect("version")));
    }
}

fn crash_request(value: u64, expected: Digest) -> Vec<u8> {
    let mut id = [0; 16];
    id[..8].copy_from_slice(&value.to_be_bytes());
    Request::propose(id, genesis(1).object, expected, body(value), NOW + 60).encode()
}

#[test]
fn killed_owner_keeps_every_reported_commit() {
    let (_dir, path) = database();
    let mut child = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "crash_child", "--ignored", "--nocapture"])
        .env("RDO_CRASH_DB", &path)
        .stdout(Stdio::piped())
        .spawn()
        .expect("child");
    let mut acknowledged = Vec::new();
    for line in BufReader::new(child.stdout.take().expect("stdout")).lines() {
        let Ok(line) = line else { break };
        // The first line follows libtest's "test crash_child ... " prefix.
        if let Some((_, version)) = line.split_once("ack ") {
            acknowledged.push(hex::decode(version).expect("complete line"));
        }
        if acknowledged.len() == 40 {
            child.kill().expect("kill");
        }
    }
    child.wait().expect("wait");
    assert!(acknowledged.len() >= 40);

    let mut owner = open(&path);
    let committed: Vec<_> = owner.history()[1..].iter().map(|r| r.id.to_vec()).collect();
    assert!(committed.starts_with(&acknowledged), "a reported commit is missing");
    assert!(committed.len() <= acknowledged.len() + 1, "one commit can be unreported");
    // Every commit came with its replay record, reported or not.
    for (value, version) in committed.iter().enumerate() {
        let expected = owner.history()[value].id;
        let retry = send(&mut owner, &crash_request(value as u64, expected));
        assert_eq!(retry.version.map(|id| id.to_vec()).as_ref(), Some(version));
    }
    assert_eq!(owner.history().len(), committed.len() + 1);
}
