//! [`RecordStore`] in memory.

use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;

use super::records::{decide, stored, Decision, Provenance, RecordStore, Replica, Scope, Terms};
use super::{lock, Chain, MemoryState, MemoryStore, StoreError, StoreResult};
use crate::identity::Destination;
use crate::record::{self, Record};
use crate::references::{references, Query, Reference};
use crate::revision::Revision;

/// Replicas, and the index over them and the owned heads.
#[derive(Default)]
pub(super) struct Records {
    replicas: HashMap<Destination, Replica>,
    /// By the object named, then the record that names it.
    index: BTreeMap<(Destination, Destination), Reference>,
    usage: HashMap<Destination, usize>,
    total: usize,
}

impl Records {
    /// Moves the index entries of one record from its old head to the new one.
    pub fn reindex(&mut self, old: Option<&Revision>, new: Option<&Revision>) {
        if let Some(head) = old {
            for entry in references(head) {
                self.index.remove(&(entry.target, head.object));
            }
        }
        if let Some(head) = new {
            for entry in references(head) {
                self.index.insert((entry.target, head.object), entry);
            }
        }
    }

    pub fn remove(&mut self, object: &Destination) -> StoreResult<bool> {
        let Some(replica) = self.replicas.get(object) else { return Ok(false) };
        let head = stored(Revision::decode_stored(&replica.revision))?;
        self.reindex(Some(&head), None);
        self.set(object, None);
        Ok(true)
    }

    fn set(&mut self, object: &Destination, replica: Option<Replica>) {
        if let Some(old) = self.replicas.remove(object) {
            self.total -= old.cost();
            if let Some(usage) = self.usage.get_mut(&old.from.sender) {
                *usage -= old.cost();
                if *usage == 0 {
                    self.usage.remove(&old.from.sender);
                }
            }
        }
        if let Some(new) = replica {
            self.total += new.cost();
            *self.usage.entry(new.from.sender).or_default() += new.cost();
            self.replicas.insert(*object, new);
        }
    }
}

impl MemoryState {
    /// Adds the head of an owned object to the index.
    pub(super) fn list_head(&mut self, object: &Destination) -> StoreResult<()> {
        let chain = self.chains.get(object).ok_or(StoreError::UnknownObject)?;
        let head = chain.revisions.last().filter(|_| chain.key.is_some());
        let head = head.map(|bytes| stored(Revision::decode_stored(bytes))).transpose()?;
        self.records.reindex(None, head.as_ref());
        Ok(())
    }

    fn record(&self, object: &Destination) -> Option<Vec<u8>> {
        match self.chains.get(object) {
            Some(Chain { key, revisions, statement, .. }) => {
                Some(record::encode(key.as_ref()?, revisions.last()?, statement.as_deref()))
            }
            None => self.records.replicas.get(object).map(Replica::record),
        }
    }

    fn keep(&mut self, offered: &Record, terms: &Terms) -> StoreResult<bool> {
        let object = offered.object().destination();
        if let Some(chain) = self.chains.get(&object) {
            return Ok(chain.revisions.contains(&offered.revision().bytes));
        }
        let Self { chains, records, .. } = self;
        let held = records.replicas.get(&object).cloned();
        let decision = decide(held, offered, terms, |named| {
            Ok(terms.scope == Scope::Any
                || named.iter().any(|object| {
                    chains.contains_key(object)
                        || (terms.scope == Scope::NamesHeld
                            && records.replicas.contains_key(object))
                }))
        })?;
        let change = match decision {
            Decision::Leave(answer) => return Ok(answer),
            Decision::Store(change) => change,
        };
        let mine = records.usage.get(&change.replica.from.sender).copied().unwrap_or(0);
        if !change.fits(&terms.limits, mine, records.total) {
            return Ok(change.if_full);
        }
        records.reindex(change.held.as_ref().map(|(_, head)| head), Some(&change.head));
        records.set(&object, Some(change.replica));
        Ok(true)
    }
}

impl RecordStore for MemoryStore {
    fn record(&self, object: &Destination) -> StoreResult<Option<Vec<u8>>> {
        Ok(lock(&self.state).record(object))
    }

    fn referring(&self, query: &Query, most: usize) -> StoreResult<Vec<Destination>> {
        let state = lock(&self.state);
        let from = match query.after {
            Some(after) => Bound::Excluded((query.object, after)),
            None => Bound::Included((query.object, [0; 16])),
        };
        let entries =
            state.records.index.range((from, Bound::Included((query.object, [0xff; 16]))));
        Ok(entries
            .filter(|(_, entry)| entry.matches(query))
            .map(|((_, object), _)| *object)
            .take(most)
            .collect())
    }

    fn matching_record(&self, query: &Query, object: &Destination) -> StoreResult<Option<Vec<u8>>> {
        let state = lock(&self.state);
        let entry = state.records.index.get(&(query.object, *object));
        Ok(entry.filter(|entry| entry.matches(query)).and_then(|_| state.record(object)))
    }

    fn keep(&self, records: &[Record], terms: &Terms) -> StoreResult<Vec<bool>> {
        let mut state = lock(&self.state);
        records.iter().map(|record| state.keep(record, terms)).collect()
    }

    fn provenance(&self, object: &Destination) -> StoreResult<Option<Provenance>> {
        Ok(lock(&self.state).records.replicas.get(object).map(|replica| replica.from))
    }

    fn forget(&self, object: &Destination) -> StoreResult<bool> {
        lock(&self.state).records.remove(object)
    }
}
