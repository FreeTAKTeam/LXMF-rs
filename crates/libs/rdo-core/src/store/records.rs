//! What a node keeps to answer lookups: records that others offered (replicas),
//! and an index from each object to the accepted records that name it. The
//! node's own objects are in the same index.

use super::{StoreError, StoreResult};
use crate::identity::{Destination, PublicIdentity};
use crate::record::{Offered, Record};
use crate::references::{references, Query};
use crate::revision::Revision;
use crate::statement::OwnerStatement;

/// Bytes charged for one replica on top of its record: keys, index entries and
/// the bookkeeping of the store.
pub(super) const REPLICA_OVERHEAD: usize = 512;

/// Records by RDO ID and by the objects they name. Calls may block on disk I/O.
///
/// An owned object is in it once its [`Owner`](crate::Owner) was created or
/// opened in this store, from binding v2 only. Its head and its index entries
/// change in one transaction.
pub trait RecordStore: Send + Sync {
    /// The encoded record of the accepted head, a withdrawal included. For an
    /// owned object it carries the statement of the owner. For a replica it
    /// carries the one that counts among those received.
    fn record(&self, object: &Destination) -> StoreResult<Option<Vec<u8>>>;

    /// The RDO IDs of the accepted heads that `query` selects, in increasing
    /// order, at most `most`.
    fn referring(&self, query: &Query, most: usize) -> StoreResult<Vec<Destination>>;

    /// [`Self::record`] if `query` still selects it, whatever its `after` says.
    fn matching_record(&self, query: &Query, object: &Destination) -> StoreResult<Option<Vec<u8>>>;

    /// Handles offered records in order and in one transaction. An entry is true
    /// if the store then holds that revision or a later one. An owned object is
    /// never changed.
    ///
    /// Later is certain for the direct predecessor of the held head and once the
    /// object is withdrawn. Any other older revision counts as not kept, because
    /// a replica has no history to compare it with.
    fn keep(&self, records: &[Record], terms: &Terms) -> StoreResult<Vec<bool>>;

    /// Where a replica came from. `None` for an owned or unknown object.
    fn provenance(&self, object: &Destination) -> StoreResult<Option<Provenance>>;

    /// Drops a replica and its index entries, and frees its share of the limits.
    /// Once a withdrawal is dropped, an older copy can bring the object back.
    /// Returns whether there was one.
    fn forget(&self, object: &Destination) -> StoreResult<bool>;
}

/// Under what terms [`RecordStore::keep`] takes records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    /// Identity hash of the peer that sent the records.
    pub sender: Destination,
    /// UTC Unix seconds at which the records were verified.
    pub now: u64,
    pub scope: Scope,
    pub limits: ReplicaLimits,
}

/// Which new records to keep. Whatever follows a held record is in scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Those that name an object owned in this store.
    NamesOwned,
    /// Those that name an object with a record in this store.
    NamesHeld,
    /// All, for records that the application chose itself.
    Any,
}

/// Bounds the replicas in one store, by record bytes plus 512 each. A record is
/// charged to the peer that sent its current revision. A withdrawal of a held
/// record is kept at the bound too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplicaLimits {
    /// Keeps one busy or hostile sender from using up `total`.
    pub per_sender: usize,
    pub total: usize,
}

impl Default for ReplicaLimits {
    fn default() -> Self {
        Self { per_sender: 16 * 1024 * 1024, total: 256 * 1024 * 1024 }
    }
}

/// A replica is not confirmed by its owner. READ on the object's own Link tells
/// what is current.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provenance {
    /// Identity hash of the peer that sent the held revision.
    pub sender: Destination,
    /// When it was verified, in UTC Unix seconds.
    pub received: u64,
}

/// A stored replica.
#[derive(Debug, Clone)]
pub(super) struct Replica {
    pub key: PublicIdentity,
    pub revision: Vec<u8>,
    pub statement: Option<Vec<u8>>,
    /// A statement with the same issue time that names another twin. While
    /// there is one the owner is unknown.
    pub rival: Option<Vec<u8>>,
    pub from: Provenance,
}

impl Replica {
    pub fn cost(&self) -> usize {
        let statement = |bytes: &Option<Vec<u8>>| bytes.as_ref().map_or(0, Vec::len);
        REPLICA_OVERHEAD
            + self.key.0.len()
            + self.revision.len()
            + statement(&self.statement)
            + statement(&self.rival)
    }

    pub fn record(&self) -> Vec<u8> {
        let statement = self.statement.as_deref().filter(|_| self.rival.is_none());
        crate::record::encode(&self.key, &self.revision, statement)
    }
}

/// What to do with one offered record of an object that is not owned.
pub(super) enum Decision {
    /// Already held, or not kept: change nothing and give this answer.
    Leave(bool),
    Store(Box<Change>),
}

/// A replica to store if the limits allow it.
pub(super) struct Change {
    pub replica: Replica,
    /// The replica this replaces, and its head, whose index entries go.
    pub held: Option<(Replica, Revision)>,
    pub head: Revision,
    /// The answer if the replica does not fit.
    pub if_full: bool,
}

impl Change {
    /// `mine` and `total` are the sums charged now, the held replica included.
    /// The withdrawal of a held record always fits, so that a full store still
    /// learns of it.
    pub fn fits(&self, limits: &ReplicaLimits, mine: usize, total: usize) -> bool {
        let held = self.held.as_ref().map(|(held, _)| held);
        if held.is_some() && self.head.is_withdrawal() {
            return true;
        }
        let freed = held.map_or(0, Replica::cost);
        let same_sender = held.is_some_and(|held| held.from.sender == self.replica.from.sender);
        let freed_mine = if same_sender { freed } else { 0 };
        let cost = self.replica.cost();
        mine.saturating_sub(freed_mine).saturating_add(cost) <= limits.per_sender
            && total.saturating_sub(freed).saturating_add(cost) <= limits.total
    }
}

/// Applies the successor rule and the withdrawal rule. `in_scope` is asked only
/// for a record of an object of which nothing is held.
pub(super) fn decide(
    held: Option<Replica>,
    offered: &Record,
    terms: &Terms,
    in_scope: impl FnOnce(&[Destination]) -> StoreResult<bool>,
) -> StoreResult<Decision> {
    let revision = offered.revision();
    let from = Provenance { sender: terms.sender, received: terms.now };
    let mut replica = Replica {
        key: offered.object().key(),
        revision: revision.bytes.clone(),
        statement: offered.statement().map(|statement| statement.as_bytes().to_vec()),
        rival: None,
        from,
    };
    let Some(held) = held else {
        // A withdrawal names nothing. Unless it was asked for, there is no
        // telling whether it matters here.
        let named: Vec<_> = references(revision).iter().map(|entry| entry.target).collect();
        if !in_scope(&named)? {
            return Ok(Decision::Leave(false));
        }
        return Ok(Decision::Store(Box::new(Change {
            replica,
            held: None,
            head: revision.clone(),
            if_full: false,
        })));
    };
    let head = stored(Revision::decode_stored(&held.revision))?;
    let same = match head.compare_offer(revision) {
        Offered::Head => true,
        Offered::Successor => false,
        Offered::Unconfirmed => {
            let later = head.is_withdrawal() || head.parent == Some(revision.id);
            return Ok(Decision::Leave(later));
        }
    };
    // A statement is about the object, so it outlives the revision.
    (replica.statement, replica.rival) = latest(&held, offered.statement())?;
    if same {
        if (&replica.statement, &replica.rival) == (&held.statement, &held.rival) {
            return Ok(Decision::Leave(true));
        }
        replica.from = held.from;
    }
    Ok(Decision::Store(Box::new(Change {
        replica,
        held: Some((held, head)),
        head: revision.clone(),
        if_full: same,
    })))
}

type Statements = (Option<Vec<u8>>, Option<Vec<u8>>);

/// The latest of the held statements and a new one, and its rival if any.
fn latest(held: &Replica, new: Option<&OwnerStatement>) -> StoreResult<Statements> {
    let mut all = Vec::new();
    for bytes in [&held.statement, &held.rival].into_iter().flatten() {
        all.push(stored(OwnerStatement::decode_stored(bytes))?);
    }
    all.extend(new.cloned());
    let issued = all.iter().map(OwnerStatement::issued).max();
    all.retain(|statement| Some(statement.issued()) == issued);
    let Some(first) = all.first() else { return Ok((None, None)) };
    let rival = all.iter().find(|other| other.twin() != first.twin());
    let bytes = |statement: &OwnerStatement| statement.as_bytes().to_vec();
    Ok((Some(bytes(first)), rival.map(bytes)))
}

pub(super) fn stored<T>(result: crate::Result<T>) -> StoreResult<T> {
    result.map_err(|error| StoreError::Corrupt(format!("stored record: {error}")))
}
