//! Lazy owner activation, key lookup, destination resolution, and bounded
//! lease-tracked caching for scalable RDO owner nodes (binding v2).

use std::fmt;
use std::sync::Arc;

use rns_transport::destination::{DestinationName, SingleInputDestination};
use rns_transport::hash::AddressHash;
use rns_transport::identity::PrivateIdentity;
use rns_transport::transport::{DestinationResolver, ResolvedDestination};

use super::{destination_bytes, MAX_REQUEST_TRANSFER};
use crate::identity::Destination;
use crate::object::{APP_NAME, OBJECT_ASPECT};
use crate::owner::DEFAULT_HISTORY_WINDOW;
use crate::store::BoundedOwnerStore;

mod cache;
pub(super) use cache::{AcquireOutcome, LazyOwnerCache};

/// Default maximum number of lazily activated owners kept resident.
pub const DEFAULT_MAX_ACTIVE_OWNERS: usize = 1024;
/// Default maximum number of distinct pending changed objects buffered for [`super::offers::Outbox`].
pub const DEFAULT_MAX_CHANGED_QUEUE: usize = 4096;

/// Error returned by a [`KeyProvider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyError(pub String);

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for KeyError {}

/// Supplies the signing/encryption private identity for a locally owned binding v2 object.
///
/// Implementations may perform blocking I/O (such as SQLite point lookups); RDO invokes
/// `object_key` on blocking threads only, never on the async runtime or packet-drain loop.
pub trait KeyProvider: Send + Sync {
    fn object_key(
        &self,
        object: &Destination,
    ) -> std::result::Result<Option<PrivateIdentity>, KeyError>;
}

/// Bridges an RDO [`BoundedOwnerStore`] and [`KeyProvider`] into transport's
/// [`DestinationResolver`] without pre-registering objects in memory.
pub struct RdoDestinationResolver {
    store: Arc<dyn BoundedOwnerStore>,
    keys: Arc<dyn KeyProvider>,
}

impl RdoDestinationResolver {
    pub fn new(store: Arc<dyn BoundedOwnerStore>, keys: Arc<dyn KeyProvider>) -> Self {
        Self { store, keys }
    }
}

impl DestinationResolver for RdoDestinationResolver {
    fn resolve(&self, addr: &AddressHash) -> Option<ResolvedDestination> {
        let dest = destination_bytes(addr);
        match self.store.exists(&dest) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(error) => {
                log::warn!("rdo: store exists check failed for {addr}: {error}");
                return None;
            }
        }
        let identity = match self.keys.object_key(&dest) {
            Ok(Some(identity)) => identity,
            Ok(None) => return None,
            Err(error) => {
                log::warn!("rdo: key lookup failed for {addr}: {error}");
                return None;
            }
        };
        let mut destination =
            SingleInputDestination::new(identity, DestinationName::new(APP_NAME, OBJECT_ASPECT));
        if destination.desc.address_hash != *addr {
            log::warn!(
                "rdo: key provider returned mismatched identity for {addr} (derived {})",
                destination.desc.address_hash
            );
            return None;
        }
        if let Err(error) = destination.set_max_request_size(MAX_REQUEST_TRANSFER) {
            log::error!("rdo: no request size limit on {addr}: {error:?}");
        }
        Some(ResolvedDestination { destination, app_data: None })
    }
}

/// Configuration for lazy, lease-bounded owner activation in [`super::OwnerService`].
#[derive(Clone)]
pub struct LazyOwnerConfig {
    pub store: Arc<dyn BoundedOwnerStore>,
    pub keys: Arc<dyn KeyProvider>,
    pub max_active_owners: usize,
    pub history_window: usize,
    pub max_changed_queue: usize,
}

impl LazyOwnerConfig {
    pub fn new(store: Arc<dyn BoundedOwnerStore>, keys: Arc<dyn KeyProvider>) -> Self {
        Self {
            store,
            keys,
            max_active_owners: DEFAULT_MAX_ACTIVE_OWNERS,
            history_window: DEFAULT_HISTORY_WINDOW,
            max_changed_queue: DEFAULT_MAX_CHANGED_QUEUE,
        }
    }
}

/// Point-in-time memory, residency, and cache statistics for [`super::OwnerService`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnerMemoryStats {
    pub pinned_owners: usize,
    pub lazy_active_owners: usize,
    pub live_owner_leases: usize,
    pub resident_revisions: usize,
    pub resident_revision_bytes: usize,
    pub changed_queue_len: usize,
    pub changed_overflowed: bool,
    pub singleflight_coalesced: u64,
    pub owner_evictions: u64,
    pub overload_drops: u64,
    pub cold_hits: u64,
    pub warm_hits: u64,
}
