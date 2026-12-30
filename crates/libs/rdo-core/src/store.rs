//! What an owner must keep: accepted revision chains and duplicate-request
//! records, changed together in one transaction. [`RecordStore`] is the same
//! store seen by lookups.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard};

use crate::identity::{sha256, Destination, Digest, PublicIdentity};
use crate::owner::{RequestId, Status};
use crate::revision::{collect_named_into, Revision};

mod memory_records;
mod records;
#[cfg(feature = "sqlite")]
mod sqlite;
#[cfg(feature = "sqlite")]
pub use sqlite::SqliteStore;

use memory_records::Records;
pub use records::{Provenance, RecordStore, ReplicaLimits, Scope, Terms};

/// Bytes charged for one replay record on top of its request: key, result,
/// expiry and index entries.
const REPLAY_OVERHEAD: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("the store holds no such object")]
    UnknownObject,
    #[error("the store already holds this object")]
    ObjectExists,
    /// Another owner of the same store committed first. Nothing was stored.
    #[error("another owner changed the object or answered the request")]
    Conflict,
    /// The replay record does not fit [`ReplayLimits`]. Nothing was stored.
    #[error("replay records reached their limit")]
    ReplayFull,
    #[error("stored owner state is corrupt: {0}")]
    Corrupt(String),
    /// I/O or database failure. A failed commit may still have taken effect.
    #[error("owner store failed: {0}")]
    Failed(String),
}

pub type StoreResult<T> = std::result::Result<T, StoreError>;

/// Requests are indexed by the authenticated Identity hash, object and ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReplayKey {
    pub initiator: Destination,
    pub object: Destination,
    pub id: RequestId,
}

/// The exact request and its result, retained until `expires`. An APPLIED
/// result carries the revision `version`; the chain keeps those bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replay {
    pub request: Vec<u8>,
    pub status: Status,
    pub version: Option<Digest>,
    pub expires: u64,
}

/// One owner decision: everything in it becomes durable, or nothing does.
#[derive(Debug, Clone, Copy)]
pub struct Commit<'a> {
    pub key: ReplayKey,
    /// The head this decision was based on.
    pub expected: Digest,
    pub successor: Option<&'a Revision>,
    pub replay: &'a Replay,
}

/// The recorded head and every accepted revision's exact bytes, oldest first.
/// The owner verifies it; a store only reports what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    pub head: Digest,
    pub revisions: Vec<Vec<u8>>,
    /// The object's key, if it is a binding v2 object known to the store.
    pub key: Option<PublicIdentity>,
    /// Encoded owner statement to attach to the object's record.
    pub statement: Option<Vec<u8>>,
}

/// Storage for the objects of one or more [`Owner`](crate::Owner)s. Calls may
/// block on disk I/O.
pub trait OwnerStore: Send + Sync {
    /// Stores a new object with its accepted chain, genesis first. `key` is
    /// `None` for a legacy v1 object, which has no record and is not listed in
    /// lookups. An owned object replaces its replica.
    fn create(
        &self,
        object: &Destination,
        key: Option<&PublicIdentity>,
        chain: &[Revision],
    ) -> StoreResult<()>;

    /// The object's chain; [`StoreError::UnknownObject`] if it was never created.
    fn load(&self, object: &Destination) -> StoreResult<Chain>;

    /// Adds the key to an object that was stored without it, so that lookups
    /// can return the object.
    fn set_key(&self, object: &Destination, key: &PublicIdentity) -> StoreResult<()>;

    /// Replaces the object's owner statement.
    fn set_statement(&self, object: &Destination, statement: Option<&[u8]>) -> StoreResult<()>;

    /// The unexpired record of an earlier request, if any.
    fn replay(&self, key: &ReplayKey, now: u64) -> StoreResult<Option<Replay>>;

    /// Atomically compares the head with `expected`, appends the successor and
    /// adds the replay record, dropping expired records. It returns `Ok` only
    /// once all of it is as durable as this store gets, and `Conflict` when
    /// the head differs or the key already has a record.
    fn commit(&self, commit: &Commit<'_>, now: u64) -> StoreResult<()>;
}

/// A bounded suffix of an object's accepted revision chain, ending at `head`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryWindow {
    pub head: Digest,
    /// Sequence number of `head` (0-based; genesis is 0).
    pub head_seq: u64,
    /// Accepted revisions ordered oldest-to-newest, up to `window` entries ending at `head_seq`.
    pub revisions: Vec<Vec<u8>>,
    /// The object's key, if it is a binding v2 object known to the store.
    pub key: Option<PublicIdentity>,
    /// Encoded owner statement to attach to the object's record.
    pub statement: Option<Vec<u8>>,
}

/// Storage extension for bounded-memory owner operation: point revision lookup,
/// suffix window loading, head-consistent withdrawal target scans, and paging.
pub trait BoundedOwnerStore: OwnerStore + Send + Sync {
    /// Whether the store holds an owned object with this ID.
    fn exists(&self, object: &Destination) -> StoreResult<bool>;

    /// Loads up to the last `window` revisions ending at the current head.
    /// Returns an error if `window == 0`, or `Ok(None)` if the object is absent.
    fn load_window(
        &self,
        object: &Destination,
        window: usize,
    ) -> StoreResult<Option<HistoryWindow>>;

    /// Loads the exact stored bytes of one revision by its 32-byte ID, scoped to `object`.
    fn load_revision(&self, object: &Destination, id: &Digest) -> StoreResult<Option<Vec<u8>>>;

    /// Collects up to `limit` distinct destinations named across `object`'s
    /// revision history, scanning newest-first in a single read snapshot asserted
    /// against `expected_head`. Returns [`StoreError::Conflict`] if the stored
    /// head differs from `expected_head`, or [`StoreError::UnknownObject`] if the
    /// object is absent. Returned destinations are sorted and deduplicated.
    fn withdrawal_targets(
        &self,
        object: &Destination,
        expected_head: &Digest,
        limit: usize,
    ) -> StoreResult<Vec<Destination>>;

    /// Pages stored revision bytes ordered `seq ASC`, returning `(seq, bytes)`
    /// rows where `seq >= from_seq`, up to `limit` rows. Genesis is at `seq = 0`.
    fn load_records_page(
        &self,
        object: &Destination,
        from_seq: u64,
        limit: usize,
    ) -> StoreResult<Vec<(u64, Vec<u8>)>>;
}

/// Bounds unexpired replay records in one store, by request bytes plus 256 per
/// record. At a bound the owner refuses new work until records expire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayLimits {
    /// Keeps one busy or hostile caller from using up `total`.
    pub per_initiator: usize,
    pub total: usize,
}

impl Default for ReplayLimits {
    fn default() -> Self {
        Self { per_initiator: 8 * 1024 * 1024, total: 64 * 1024 * 1024 }
    }
}

/// Keeps everything in memory: nothing survives a restart.
#[derive(Default)]
pub struct MemoryStore {
    limits: ReplayLimits,
    state: Mutex<MemoryState>,
}

#[derive(Default)]
struct MemoryState {
    chains: HashMap<Destination, Chain>,
    replays: HashMap<ReplayKey, Replay>,
    records: Records,
}

impl MemoryStore {
    pub fn with_limits(limits: ReplayLimits) -> Self {
        Self { limits, state: Mutex::default() }
    }
}

impl OwnerStore for MemoryStore {
    fn create(
        &self,
        object: &Destination,
        key: Option<&PublicIdentity>,
        chain: &[Revision],
    ) -> StoreResult<()> {
        let mut state = lock(&self.state);
        if state.chains.contains_key(object) {
            return Err(StoreError::ObjectExists);
        }
        state.records.remove(object)?;
        state.chains.insert(*object, to_chain(key, chain)?);
        state.list_head(object)
    }

    fn load(&self, object: &Destination) -> StoreResult<Chain> {
        lock(&self.state).chains.get(object).cloned().ok_or(StoreError::UnknownObject)
    }

    fn set_key(&self, object: &Destination, key: &PublicIdentity) -> StoreResult<()> {
        let mut state = lock(&self.state);
        let chain = state.chains.get_mut(object).ok_or(StoreError::UnknownObject)?;
        chain.key = Some(*key);
        state.list_head(object)
    }

    fn set_statement(&self, object: &Destination, statement: Option<&[u8]>) -> StoreResult<()> {
        let mut state = lock(&self.state);
        let chain = state.chains.get_mut(object).ok_or(StoreError::UnknownObject)?;
        chain.statement = statement.map(<[u8]>::to_vec);
        Ok(())
    }

    fn replay(&self, key: &ReplayKey, now: u64) -> StoreResult<Option<Replay>> {
        Ok(lock(&self.state).replays.get(key).filter(|replay| replay.expires > now).cloned())
    }

    fn commit(&self, commit: &Commit<'_>, now: u64) -> StoreResult<()> {
        let mut state = lock(&self.state);
        let MemoryState { chains, replays, records } = &mut *state;
        replays.retain(|_, replay| replay.expires > now);
        let chain = chains.get_mut(&commit.key.object).ok_or(StoreError::UnknownObject)?;
        if chain.head != commit.expected || replays.contains_key(&commit.key) {
            return Err(StoreError::Conflict);
        }
        let cost = replay_cost(commit.replay);
        let (mut mine, mut total) = (cost, cost);
        for (key, replay) in replays.iter() {
            total += replay_cost(replay);
            if key.initiator == commit.key.initiator {
                mine += replay_cost(replay);
            }
        }
        if mine > self.limits.per_initiator || total > self.limits.total {
            return Err(StoreError::ReplayFull);
        }
        if let Some(successor) = commit.successor {
            if let (Some(_), Some(head)) = (chain.key, chain.revisions.last()) {
                let head = records::stored(Revision::decode_stored(head))?;
                records.reindex(Some(&head), Some(successor));
            }
            chain.revisions.push(successor.bytes.clone());
            chain.head = successor.id;
        }
        replays.insert(commit.key, commit.replay.clone());
        Ok(())
    }
}

impl BoundedOwnerStore for MemoryStore {
    fn exists(&self, object: &Destination) -> StoreResult<bool> {
        Ok(lock(&self.state).chains.contains_key(object))
    }

    fn load_window(
        &self,
        object: &Destination,
        window: usize,
    ) -> StoreResult<Option<HistoryWindow>> {
        if window == 0 {
            return Err(StoreError::Failed("history window must be at least 1".into()));
        }
        let state = lock(&self.state);
        let Some(chain) = state.chains.get(object) else {
            return Ok(None);
        };
        if chain.revisions.is_empty() {
            return Err(StoreError::Corrupt("empty history".into()));
        }
        let head_seq = (chain.revisions.len() - 1) as u64;
        let start = chain.revisions.len().saturating_sub(window);
        let revisions = chain.revisions[start..].to_vec();
        Ok(Some(HistoryWindow {
            head: chain.head,
            head_seq,
            revisions,
            key: chain.key,
            statement: chain.statement.clone(),
        }))
    }

    fn load_revision(&self, object: &Destination, id: &Digest) -> StoreResult<Option<Vec<u8>>> {
        let state = lock(&self.state);
        let Some(chain) = state.chains.get(object) else {
            return Ok(None);
        };
        Ok(chain.revisions.iter().rev().find(|bytes| sha256(bytes) == *id).cloned())
    }

    fn withdrawal_targets(
        &self,
        object: &Destination,
        expected_head: &Digest,
        limit: usize,
    ) -> StoreResult<Vec<Destination>> {
        let state = lock(&self.state);
        let chain = state.chains.get(object).ok_or(StoreError::UnknownObject)?;
        if chain.head != *expected_head {
            return Err(StoreError::Conflict);
        }
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut named = BTreeSet::new();
        for (idx, bytes) in chain.revisions.iter().rev().enumerate() {
            let revision = records::stored(Revision::decode_stored(bytes))?;
            if idx == 0 && revision.id != *expected_head {
                return Err(StoreError::Corrupt(
                    "head revision bytes do not match recorded head".into(),
                ));
            }
            if collect_named_into(&mut named, &revision, limit) {
                break;
            }
        }
        Ok(named.into_iter().collect())
    }

    fn load_records_page(
        &self,
        object: &Destination,
        from_seq: u64,
        limit: usize,
    ) -> StoreResult<Vec<(u64, Vec<u8>)>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let state = lock(&self.state);
        let Some(chain) = state.chains.get(object) else {
            return Ok(Vec::new());
        };
        let Ok(start) = usize::try_from(from_seq) else {
            return Ok(Vec::new());
        };
        if start >= chain.revisions.len() {
            return Ok(Vec::new());
        }
        Ok(chain.revisions[start..]
            .iter()
            .take(limit)
            .enumerate()
            .map(|(offset, bytes)| ((start + offset) as u64, bytes.clone()))
            .collect())
    }
}

fn to_chain(key: Option<&PublicIdentity>, revisions: &[Revision]) -> StoreResult<Chain> {
    let head = revisions.last().ok_or_else(|| StoreError::Corrupt("empty history".into()))?.id;
    let revisions = revisions.iter().map(|r| r.bytes.clone()).collect();
    Ok(Chain { head, revisions, key: key.copied(), statement: None })
}

fn replay_cost(replay: &Replay) -> usize {
    replay.request.len() + REPLAY_OVERHEAD
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // No code between a store's own writes panics, and SQLite rolls back an
    // unfinished transaction, so a poisoned guard still holds valid state.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
