//! Local destinations that a [`DestinationResolver`] supplies on demand, instead
//! of one registration per object at startup.

use std::sync::{Arc, MutexGuard as StdMutexGuard};
use std::time::Duration;

use tokio::sync::Mutex;

use super::{Transport, TransportHandler};
use crate::destination::link::{Link, LinkId};
use crate::destination::SingleInputDestination;
use crate::hash::AddressHash;

mod negative_cache;
mod resolution;
mod state;

pub(super) use resolution::defer_cold_lookup;
pub(super) use state::{LazyDestinationState, PendingLazyPacket};

fn lock(state: &std::sync::Mutex<LazyDestinationState>) -> StdMutexGuard<'_, LazyDestinationState> {
    state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn shared_state() -> Arc<std::sync::Mutex<LazyDestinationState>> {
    Arc::new(std::sync::Mutex::new(LazyDestinationState::new()))
}

/// Lets lookups hand their packets back to the handler that owns `state`.
pub(super) fn attach(
    state: &std::sync::Mutex<LazyDestinationState>,
    handler: &Arc<Mutex<TransportHandler>>,
) {
    lock(state).set_handler_weak(Arc::downgrade(handler));
}

/// A resident inbound destination handle paired with its optional announce app data.
pub(super) type ResidentDestination = (Arc<Mutex<SingleInputDestination>>, Option<Vec<u8>>);

/// A destination materialized on demand by a [`DestinationResolver`].
pub struct ResolvedDestination {
    pub destination: SingleInputDestination,
    pub app_data: Option<Vec<u8>>,
}

/// Resolves cold local destination hashes into [`SingleInputDestination`]s.
///
/// Implementations may perform blocking I/O (such as SQLite reads); transport
/// always invokes `resolve` inside `tokio::task::spawn_blocking` off the
/// `packet-drain` loop.
pub trait DestinationResolver: Send + Sync {
    fn resolve(&self, destination: &AddressHash) -> Option<ResolvedDestination>;
}

/// Bounds and timeouts for lazy destination resolution and residency.
#[derive(Debug, Clone)]
pub struct LazyDestinationConfig {
    pub max_active_destinations: usize,
    pub max_in_flight_resolutions: usize,
    pub max_pending_packets_per_addr: usize,
    pub max_total_pending_packets: usize,
    pub max_negative_cache: usize,
    pub negative_cache_ttl: Duration,
    pub resolve_timeout: Duration,
}

impl Default for LazyDestinationConfig {
    fn default() -> Self {
        Self {
            max_active_destinations: 1024,
            max_in_flight_resolutions: 64,
            max_pending_packets_per_addr: 8,
            max_total_pending_packets: 256,
            max_negative_cache: 4096,
            negative_cache_ttl: Duration::from_secs(5),
            resolve_timeout: Duration::from_secs(2),
        }
    }
}

/// Point-in-time counters for lazy destination residency and overload behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LazyDestinationStats {
    pub pinned_destinations: usize,
    pub lazy_active_destinations: usize,
    pub live_destination_leases: usize,
    pub in_flight_resolutions: usize,
    pub pending_packets: usize,
    pub overload_drops: u64,
    pub evictions: u64,
    pub cold_hits: u64,
    pub warm_hits: u64,
    pub negative_hits: u64,
    pub in_links_len: usize,
}

impl Transport {
    /// Configures a bounded, non-blocking resolver for cold local destinations.
    pub fn set_destination_resolver(
        &self,
        resolver: Arc<dyn DestinationResolver>,
        config: LazyDestinationConfig,
    ) {
        lock(&self.lazy_destinations).set_resolver(resolver, config);
    }

    /// Returns a point-in-time snapshot of lazy destination residency and counters.
    pub fn lazy_destination_stats(&self) -> LazyDestinationStats {
        let (live_pinned, live_in_links) = match self.handler.try_lock() {
            Ok(handler) => {
                (Some(handler.single_in_destinations.len()), Some(handler.in_links.len()))
            }
            Err(_) => (None, None),
        };
        lock(&self.lazy_destinations).stats(live_pinned, live_in_links)
    }
}

impl TransportHandler {
    pub(super) fn has_destination(&self, address: &AddressHash) -> bool {
        self.single_in_destinations.contains_key(address)
            || lock(&self.lazy_destinations).contains_resident(address)
    }

    pub(super) fn resident_in_destination_no_hit(
        &self,
        address: &AddressHash,
    ) -> Option<Arc<Mutex<SingleInputDestination>>> {
        if let Some(dest) = self.single_in_destinations.get(address) {
            return Some(dest.clone());
        }
        lock(&self.lazy_destinations).get_resident_no_hit(address)
    }

    pub(super) fn resident_in_destination_with_hit(
        &self,
        address: &AddressHash,
        count_warm_hit: bool,
    ) -> Option<ResidentDestination> {
        if let Some(dest) = self.single_in_destinations.get(address) {
            return Some((dest.clone(), self.single_in_destination_app_data.get(address).cloned()));
        }
        lock(&self.lazy_destinations).get_resident_touch(address, count_warm_hit)
    }

    pub(super) fn insert_in_link(
        &mut self,
        link_id: LinkId,
        link: Arc<Mutex<Link>>,
        dest_hash: AddressHash,
    ) {
        self.in_links.insert(link_id, link);
        let mut lazy = lock(&self.lazy_destinations);
        lazy.acquire_link_lease(link_id, dest_hash);
        lazy.set_in_links_len(self.in_links.len());
    }

    pub(super) fn remove_in_link(&mut self, link_id: &AddressHash) -> Option<Arc<Mutex<Link>>> {
        let removed = self.in_links.remove(link_id);
        let mut lazy = lock(&self.lazy_destinations);
        if removed.is_some() {
            lazy.release_link_lease(link_id);
        }
        lazy.set_in_links_len(self.in_links.len());
        removed
    }

    pub(super) fn retain_in_links(
        &mut self,
        mut keep: impl FnMut(&AddressHash, &mut Arc<Mutex<Link>>) -> bool,
    ) {
        let mut removed = Vec::new();
        self.in_links.retain(|link_id, link| {
            if keep(link_id, link) {
                true
            } else {
                removed.push(*link_id);
                false
            }
        });
        let mut lazy = lock(&self.lazy_destinations);
        for link_id in removed {
            lazy.release_link_lease(&link_id);
        }
        lazy.set_in_links_len(self.in_links.len());
    }

    pub(super) fn clear_in_links(&mut self) {
        self.in_links.clear();
        let mut lazy = lock(&self.lazy_destinations);
        lazy.clear_all_link_leases();
        lazy.set_in_links_len(0);
    }
}
