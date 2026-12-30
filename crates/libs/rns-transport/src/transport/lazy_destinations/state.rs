//! Residency, leases and in-flight lookups of lazily resolved destinations.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::Instant;

use super::negative_cache::NegativeCache;
use super::{
    lock, DestinationResolver, LazyDestinationConfig, LazyDestinationStats, ResidentDestination,
};
use crate::destination::SingleInputDestination;
use crate::hash::AddressHash;
use crate::packet::Packet;
use crate::transport::path_requests::PathRequest;
use crate::transport::TransportHandler;

pub(in crate::transport) enum PendingLazyPacket {
    PathRequest { request: PathRequest, iface: AddressHash },
    LinkRequest { packet: Packet, iface: AddressHash },
}

pub(in crate::transport) struct ResolvePermit {
    state: Arc<std::sync::Mutex<LazyDestinationState>>,
    addr: AddressHash,
    resolve_id: u64,
    released: bool,
}

impl Drop for ResolvePermit {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        let mut state = lock(&self.state);
        state.release_permit_raw(&self.addr, self.resolve_id);
    }
}

pub(in crate::transport) enum ColdLookupAction {
    /// Treat the packet as not local: no resolver, a cached miss, or no capacity
    /// to look it up. It may be ordinary transit traffic, so it is not dropped.
    NotLocal,
    /// Attached to an in-flight resolution, or dropped because too many packets
    /// already wait for that one.
    Deferred,
    /// Start a new background resolution.
    Spawn(ColdLookup),
}

pub(in crate::transport) struct ColdLookup {
    pub resolver: Arc<dyn DestinationResolver>,
    pub resolve_id: u64,
    pub resolve_timeout: Duration,
    pub cancel_flag: Arc<AtomicBool>,
    pub permit: ResolvePermit,
}

struct LazyEntry {
    destination: Arc<Mutex<SingleInputDestination>>,
    app_data: Option<Vec<u8>>,
    lease_count: usize,
    last_used: u64,
}

struct InFlightResolution {
    resolve_id: u64,
    pending: VecDeque<PendingLazyPacket>,
    cancel_flag: Arc<AtomicBool>,
}

pub(in crate::transport) struct LazyDestinationState {
    handler_weak: Weak<Mutex<TransportHandler>>,
    resolver: Option<Arc<dyn DestinationResolver>>,
    config: LazyDestinationConfig,

    active: HashMap<AddressHash, LazyEntry>,
    /// Strictly unleased entries (`lease_count == 0`) ordered by monotonic LRU sequence.
    evictable_lru: BTreeMap<u64, AddressHash>,
    next_lru_seq: u64,

    /// Inbound link IDs holding a lease on a lazy destination (`link_id -> dest_hash`).
    in_link_leases: HashMap<AddressHash, AddressHash>,
    live_destination_leases: usize,

    active_in_flight: HashMap<AddressHash, InFlightResolution>,
    next_resolve_id: u64,
    /// Active permits held by running `spawn_blocking` / completion tasks (includes timed-out
    /// blocking calls until their RAII `ResolvePermit` drops).
    in_flight_permits: usize,
    /// Destination capacity slots reserved by in-flight resolutions (guarantees
    /// `active.len() + reserved_slots <= config.max_active_destinations`).
    reserved_slots: usize,
    total_pending_packets: usize,

    negative_cache: NegativeCache,

    overload_drops: u64,
    evictions: u64,
    cold_hits: u64,
    warm_hits: u64,
    negative_hits: u64,

    cached_pinned_destinations: usize,
    cached_in_links_len: usize,
}

impl LazyDestinationState {
    pub(in crate::transport) fn new() -> Self {
        Self {
            handler_weak: Weak::new(),
            resolver: None,
            config: LazyDestinationConfig::default(),
            active: HashMap::new(),
            evictable_lru: BTreeMap::new(),
            next_lru_seq: 0,
            in_link_leases: HashMap::new(),
            live_destination_leases: 0,
            active_in_flight: HashMap::new(),
            next_resolve_id: 0,
            in_flight_permits: 0,
            reserved_slots: 0,
            total_pending_packets: 0,
            negative_cache: NegativeCache::default(),
            overload_drops: 0,
            evictions: 0,
            cold_hits: 0,
            warm_hits: 0,
            negative_hits: 0,
            cached_pinned_destinations: 0,
            cached_in_links_len: 0,
        }
    }

    pub(in crate::transport) fn set_handler_weak(&mut self, weak: Weak<Mutex<TransportHandler>>) {
        self.handler_weak = weak;
    }

    pub(in crate::transport) fn handler_arc(&self) -> Option<Arc<Mutex<TransportHandler>>> {
        self.handler_weak.upgrade()
    }

    pub(in crate::transport) fn set_resolver(
        &mut self,
        resolver: Arc<dyn DestinationResolver>,
        config: LazyDestinationConfig,
    ) {
        self.resolver = Some(resolver);
        self.config = config;
    }

    pub(in crate::transport) fn stats(
        &self,
        live_pinned: Option<usize>,
        live_in_links: Option<usize>,
    ) -> LazyDestinationStats {
        LazyDestinationStats {
            pinned_destinations: live_pinned.unwrap_or(self.cached_pinned_destinations),
            lazy_active_destinations: self.active.len(),
            live_destination_leases: self.live_destination_leases,
            in_flight_resolutions: self.in_flight_permits,
            pending_packets: self.total_pending_packets,
            overload_drops: self.overload_drops,
            evictions: self.evictions,
            cold_hits: self.cold_hits,
            warm_hits: self.warm_hits,
            negative_hits: self.negative_hits,
            in_links_len: live_in_links.unwrap_or(self.cached_in_links_len),
        }
    }

    pub(in crate::transport) fn set_in_links_len(&mut self, len: usize) {
        self.cached_in_links_len = len;
    }

    fn alloc_lru_seq(&mut self) -> u64 {
        self.next_lru_seq = self.next_lru_seq.wrapping_add(1);
        self.next_lru_seq
    }

    fn touch_entry(&mut self, addr: &AddressHash) {
        let Some(entry) = self.active.get(addr) else {
            return;
        };
        let is_unleased = entry.lease_count == 0;
        let old_seq = entry.last_used;
        let new_seq = self.alloc_lru_seq();
        if let Some(entry) = self.active.get_mut(addr) {
            entry.last_used = new_seq;
        }
        if is_unleased {
            self.evictable_lru.remove(&old_seq);
            self.evictable_lru.insert(new_seq, *addr);
        }
    }

    pub(in crate::transport) fn contains_resident(&self, addr: &AddressHash) -> bool {
        self.active.contains_key(addr)
    }

    pub(in crate::transport) fn get_resident_no_hit(
        &self,
        addr: &AddressHash,
    ) -> Option<Arc<Mutex<SingleInputDestination>>> {
        self.active.get(addr).map(|entry| entry.destination.clone())
    }

    pub(in crate::transport) fn get_resident_touch(
        &mut self,
        addr: &AddressHash,
        count_warm_hit: bool,
    ) -> Option<ResidentDestination> {
        if !self.active.contains_key(addr) {
            return None;
        }
        self.touch_entry(addr);
        if count_warm_hit {
            self.warm_hits += 1;
        }
        let entry = self.active.get(addr)?;
        Some((entry.destination.clone(), entry.app_data.clone()))
    }

    pub(in crate::transport) fn acquire_link_lease(
        &mut self,
        link_id: AddressHash,
        dest_hash: AddressHash,
    ) {
        // Release any previous lease associated with this link_id first.
        self.release_link_lease(&link_id);
        let Some(entry) = self.active.get_mut(&dest_hash) else {
            return;
        };
        if entry.lease_count == 0 {
            self.evictable_lru.remove(&entry.last_used);
        }
        entry.lease_count += 1;
        self.live_destination_leases += 1;
        self.in_link_leases.insert(link_id, dest_hash);
    }

    pub(in crate::transport) fn release_link_lease(&mut self, link_id: &AddressHash) {
        let Some(dest_hash) = self.in_link_leases.remove(link_id) else {
            return;
        };
        let Some(lease_dropped_to_zero) = self.active.get_mut(&dest_hash).map(|entry| {
            entry.lease_count = entry.lease_count.saturating_sub(1);
            self.live_destination_leases = self.live_destination_leases.saturating_sub(1);
            entry.lease_count == 0
        }) else {
            return;
        };
        if lease_dropped_to_zero {
            let new_seq = self.alloc_lru_seq();
            if let Some(entry) = self.active.get_mut(&dest_hash) {
                entry.last_used = new_seq;
                self.evictable_lru.insert(new_seq, dest_hash);
            }
        }
    }

    pub(in crate::transport) fn clear_all_link_leases(&mut self) {
        let link_ids: Vec<AddressHash> = self.in_link_leases.keys().copied().collect();
        for link_id in link_ids {
            self.release_link_lease(&link_id);
        }
    }

    fn remove_active_entry(&mut self, addr: &AddressHash) -> bool {
        let Some(entry) = self.active.remove(addr) else {
            return false;
        };
        if entry.lease_count == 0 {
            self.evictable_lru.remove(&entry.last_used);
        } else {
            self.live_destination_leases =
                self.live_destination_leases.saturating_sub(entry.lease_count);
            self.in_link_leases.retain(|_, dest| dest != addr);
        }
        true
    }

    /// Explicit `register_destination` precedence: drop any resident lazy entry and
    /// negative cache entry. Any in-flight resolve stays tracked so that when it
    /// completes, the completion handler drops the lazy result and dispatches its
    /// queued pending packets against the pinned destination.
    pub(in crate::transport) fn on_pinned_registered(
        &mut self,
        addr: &AddressHash,
        pinned_len: usize,
    ) {
        self.cached_pinned_destinations = pinned_len;
        self.remove_active_entry(addr);
        self.negative_cache.remove(addr);
    }

    /// Explicit `deregister_destination`: remove any resident lazy entry, negative
    /// cache entry, and cancel any in-flight resolve so stale results cannot publish.
    pub(in crate::transport) fn on_deregistered(
        &mut self,
        addr: &AddressHash,
        pinned_len: usize,
    ) -> bool {
        self.cached_pinned_destinations = pinned_len;
        let removed_lazy = self.remove_active_entry(addr);
        self.negative_cache.remove(addr);
        self.remove_in_flight(addr);
        removed_lazy
    }

    fn evict_one_unleased(&mut self) -> bool {
        let Some((_, addr)) = self.evictable_lru.pop_first() else {
            return false;
        };
        if self.active.remove(&addr).is_some() {
            self.evictions += 1;
            true
        } else {
            false
        }
    }

    pub(in crate::transport) fn begin_or_enqueue_cold(
        state_arc: &Arc<std::sync::Mutex<Self>>,
        addr: AddressHash,
        packet: PendingLazyPacket,
    ) -> ColdLookupAction {
        let mut state = lock(state_arc);
        let Some(resolver) = state.resolver.clone() else {
            return ColdLookupAction::NotLocal;
        };
        if state.negative_cache.contains(&addr, Instant::now()) {
            state.negative_hits += 1;
            return ColdLookupAction::NotLocal;
        }

        if let Some(inflight) = state.active_in_flight.get(&addr) {
            let per_addr_ok = inflight.pending.len() < state.config.max_pending_packets_per_addr;
            let total_ok = state.total_pending_packets < state.config.max_total_pending_packets;
            if per_addr_ok && total_ok {
                if let Some(inflight) = state.active_in_flight.get_mut(&addr) {
                    inflight.pending.push_back(packet);
                    state.total_pending_packets += 1;
                }
            } else {
                state.overload_drops += 1;
            }
            return ColdLookupAction::Deferred;
        }

        // Only leased entries block a new one. Nothing is evicted before the
        // object is known to exist, or lookups of unknown addresses would flush
        // the active set.
        let leased = state.active.len() - state.evictable_lru.len();
        if state.in_flight_permits >= state.config.max_in_flight_resolutions
            || leased + state.reserved_slots >= state.config.max_active_destinations
            || state.config.max_pending_packets_per_addr == 0
            || state.total_pending_packets >= state.config.max_total_pending_packets
        {
            state.overload_drops += 1;
            return ColdLookupAction::NotLocal;
        }

        state.next_resolve_id = state.next_resolve_id.wrapping_add(1);
        let resolve_id = state.next_resolve_id;
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let mut pending = VecDeque::with_capacity(1);
        pending.push_back(packet);

        state.active_in_flight.insert(
            addr,
            InFlightResolution { resolve_id, pending, cancel_flag: cancel_flag.clone() },
        );
        state.in_flight_permits += 1;
        state.reserved_slots += 1;
        state.total_pending_packets += 1;
        let resolve_timeout = state.config.resolve_timeout;

        let permit = ResolvePermit { state: state_arc.clone(), addr, resolve_id, released: false };

        ColdLookupAction::Spawn(ColdLookup {
            resolver,
            resolve_id,
            resolve_timeout,
            cancel_flag,
            permit,
        })
    }

    /// Cancels an in-flight resolution and returns the packets that waited for it.
    /// `in_flight_permits` and `reserved_slots` stay held until the blocking
    /// closure's `ResolvePermit` drops.
    pub(in crate::transport) fn cancel_in_flight(
        &mut self,
        addr: &AddressHash,
        resolve_id: u64,
    ) -> VecDeque<PendingLazyPacket> {
        if self.active_in_flight.get(addr).is_none_or(|entry| entry.resolve_id != resolve_id) {
            return VecDeque::new();
        }
        self.remove_in_flight(addr)
    }

    fn remove_in_flight(&mut self, addr: &AddressHash) -> VecDeque<PendingLazyPacket> {
        let Some(inflight) = self.active_in_flight.remove(addr) else {
            return VecDeque::new();
        };
        inflight.cancel_flag.store(true, Ordering::Release);
        self.total_pending_packets =
            self.total_pending_packets.saturating_sub(inflight.pending.len());
        inflight.pending
    }

    /// Linearization point for a completing resolution: takes pending packets iff the
    /// entry is still active and uncancelled for `resolve_id`.
    pub(in crate::transport) fn take_in_flight_for_completion(
        &mut self,
        addr: &AddressHash,
        resolve_id: u64,
    ) -> Option<VecDeque<PendingLazyPacket>> {
        let matches = self.active_in_flight.get(addr).is_some_and(|entry| {
            entry.resolve_id == resolve_id && !entry.cancel_flag.load(Ordering::Acquire)
        });
        if !matches {
            return None;
        }
        Some(self.remove_in_flight(addr))
    }

    fn release_permit_raw(&mut self, addr: &AddressHash, resolve_id: u64) {
        self.cancel_in_flight(addr, resolve_id);
        self.in_flight_permits = self.in_flight_permits.saturating_sub(1);
        self.reserved_slots = self.reserved_slots.saturating_sub(1);
    }

    /// Makes the reserved slot a resident entry, evicting the least recently used
    /// one if need be. Returns `false` if Links leased every slot meanwhile.
    pub(in crate::transport) fn publish_resolved(
        &mut self,
        addr: AddressHash,
        destination: Arc<Mutex<SingleInputDestination>>,
        app_data: Option<Vec<u8>>,
        permit: ResolvePermit,
    ) -> bool {
        self.finish_permit(permit);
        self.remove_active_entry(&addr);
        while self.active.len() >= self.config.max_active_destinations {
            if !self.evict_one_unleased() {
                self.overload_drops += 1;
                return false;
            }
        }
        self.negative_cache.remove(&addr);
        let seq = self.alloc_lru_seq();
        self.active
            .insert(addr, LazyEntry { destination, app_data, lease_count: 0, last_used: seq });
        self.evictable_lru.insert(seq, addr);
        self.cold_hits += 1;
        true
    }

    fn finish_permit(&mut self, mut permit: ResolvePermit) {
        self.reserved_slots = self.reserved_slots.saturating_sub(1);
        self.in_flight_permits = self.in_flight_permits.saturating_sub(1);
        permit.released = true;
    }

    pub(in crate::transport) fn finish_miss(
        &mut self,
        addr: AddressHash,
        permit: ResolvePermit,
        cache_negative: bool,
    ) {
        self.finish_permit(permit);
        if cache_negative {
            let (max, ttl) = (self.config.max_negative_cache, self.config.negative_cache_ttl);
            self.negative_cache.insert(addr, Instant::now(), max, ttl);
        }
    }
}
