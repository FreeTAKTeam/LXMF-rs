//! What an owner must keep: accepted revision chains and duplicate-request
//! records, changed together in one transaction.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use crate::identity::{Destination, Digest};
use crate::owner::{RequestId, Status};
use crate::revision::Revision;

#[cfg(feature = "sqlite")]
mod sqlite;
#[cfg(feature = "sqlite")]
pub use sqlite::SqliteStore;

/// Bytes charged for one replay record on top of its request: key, result,
/// expiry and index entries.
const REPLAY_OVERHEAD: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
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
    /// Encoded owner statement to attach to the object's record.
    pub statement: Option<Vec<u8>>,
}

/// Storage for the objects of one or more [`Owner`](crate::Owner)s. Calls may
/// block on disk I/O.
pub trait OwnerStore: Send + Sync {
    /// Stores a new object with its accepted chain, genesis first.
    fn create(&self, object: &Destination, chain: &[Revision]) -> StoreResult<()>;

    /// The object's chain; [`StoreError::UnknownObject`] if it was never created.
    fn load(&self, object: &Destination) -> StoreResult<Chain>;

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
}

impl MemoryStore {
    pub fn with_limits(limits: ReplayLimits) -> Self {
        Self { limits, state: Mutex::default() }
    }
}

impl OwnerStore for MemoryStore {
    fn create(&self, object: &Destination, chain: &[Revision]) -> StoreResult<()> {
        let mut state = lock(&self.state);
        if state.chains.contains_key(object) {
            return Err(StoreError::ObjectExists);
        }
        state.chains.insert(*object, to_chain(chain)?);
        Ok(())
    }

    fn load(&self, object: &Destination) -> StoreResult<Chain> {
        lock(&self.state).chains.get(object).cloned().ok_or(StoreError::UnknownObject)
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
        let MemoryState { chains, replays } = &mut *state;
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
            chain.revisions.push(successor.bytes.clone());
            chain.head = successor.id;
        }
        replays.insert(commit.key, commit.replay.clone());
        Ok(())
    }
}

fn to_chain(revisions: &[Revision]) -> StoreResult<Chain> {
    let head = revisions.last().ok_or_else(|| StoreError::Corrupt("empty history".into()))?.id;
    let revisions = revisions.iter().map(|r| r.bytes.clone()).collect();
    Ok(Chain { head, revisions, statement: None })
}

fn replay_cost(replay: &Replay) -> usize {
    replay.request.len() + REPLAY_OVERHEAD
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // No code between a store's own writes panics, and SQLite rolls back an
    // unfinished transaction, so a poisoned guard still holds valid state.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
