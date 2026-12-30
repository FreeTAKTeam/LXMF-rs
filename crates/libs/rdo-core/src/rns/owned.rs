//! Reads of owned objects that need no private key: a pinned owner answers from
//! memory, any other object from the bounded store. Replicas are never used.

use std::collections::BTreeSet;

use rns_transport::hash::AddressHash;

use super::{lock, OwnerService};
use crate::error::Result;
use crate::identity::{Destination, PublicIdentity};
use crate::object::ObjectIdentity;
use crate::record::{self, Record};
use crate::store::{HistoryWindow, StoreError};

impl OwnerService {
    /// The last `revisions` revisions of a binding v2 object in the bounded
    /// store, and its key.
    fn stored_window(
        &self,
        object: &Destination,
        revisions: usize,
    ) -> Result<Option<(PublicIdentity, HistoryWindow)>> {
        let Some(lazy) = &self.lazy else { return Ok(None) };
        let Some(window) = lazy.store().load_window(object, revisions)? else { return Ok(None) };
        let Some(key) = window.key else { return Ok(None) };
        if ObjectIdentity::new(key).destination() != *object {
            let reason = "stored object key does not match destination";
            return Err(StoreError::Corrupt(reason.into()).into());
        }
        Ok(Some((key, window)))
    }

    /// Whether `object` is an owned binding v2 object.
    pub(super) fn admits_v2(&self, object: &Destination) -> bool {
        if let Some(owner) = self.owner(object) {
            return lock(&owner).is_object_identity();
        }
        self.stored_window(object, 1).map_or_else(|error| failed(object, error), |w| w.is_some())
    }

    /// Whether `object` is owned here, under either binding.
    pub(super) fn is_owned_local(&self, object: &Destination) -> bool {
        self.owner(object).is_some()
            || self.lazy.as_ref().is_some_and(|lazy| {
                lazy.store().exists(object).unwrap_or_else(|error| failed(object, error.into()))
            })
    }

    /// The encoded head record of an object in the bounded store.
    pub(super) fn owned_head_record_encoded(
        &self,
        object: &Destination,
    ) -> Result<Option<Vec<u8>>> {
        let Some((key, window)) = self.stored_window(object, 1)? else { return Ok(None) };
        let head = window.revisions.last();
        let head = head.ok_or_else(|| StoreError::Corrupt("window is empty".into()))?;
        Ok(Some(record::encode(&key, head, window.statement.as_deref())))
    }

    pub(super) fn owned_head_record(&self, object: &Destination) -> Result<Option<Record>> {
        let encoded = self.owned_head_record_encoded(object)?;
        encoded.map(|encoded| Record::accept(&encoded, object)).transpose()
    }

    /// The key and statement that every record of an object in the bounded store
    /// carries.
    pub(super) fn owned_record_meta(
        &self,
        object: &Destination,
    ) -> Result<Option<(PublicIdentity, Option<Vec<u8>>)>> {
        Ok(self.stored_window(object, 1)?.map(|(key, window)| (key, window.statement)))
    }

    /// The objects whose nodes should hear of the head of `object`.
    pub(super) fn owned_recipients(
        &self,
        object: &Destination,
    ) -> Result<Option<BTreeSet<Destination>>> {
        if let Some(owner) = self.owner(object) {
            let owner = lock(&owner);
            // A legacy v1 object has no record to offer.
            let offered = owner.is_object_identity();
            return Ok(offered.then(|| crate::offers::recipients(owner.history())));
        }
        let Some((key, window)) = self.stored_window(object, 2)? else { return Ok(None) };
        let identity = ObjectIdentity::new(key);
        let revisions = window.revisions.iter().map(|bytes| identity.verify_revision(bytes));
        Ok(Some(crate::offers::recipients(&revisions.collect::<Result<Vec<_>>>()?)))
    }

    /// One page of the history of an object in the bounded store, as records.
    pub(super) fn load_records_page(
        &self,
        object: &Destination,
        key: &PublicIdentity,
        statement: Option<&[u8]>,
        from_seq: u64,
        limit: usize,
    ) -> Result<Vec<(u64, Record)>> {
        let Some(lazy) = &self.lazy else { return Ok(Vec::new()) };
        let rows = lazy.store().load_records_page(object, from_seq, limit)?;
        rows.into_iter()
            .map(|(seq, bytes)| {
                Ok((seq, Record::accept(&record::encode(key, &bytes, statement), object)?))
            })
            .collect()
    }
}

/// A store that fails looks like a missing object to the peer, so report it here.
fn failed(object: &Destination, error: crate::RdoError) -> bool {
    log::error!("rdo: cannot look up {}: {error}", AddressHash::new(*object));
    false
}
