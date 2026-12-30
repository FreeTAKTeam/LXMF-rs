use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::sync::{oneshot, Mutex, MutexGuard};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::destination::SingleInputDestination;
use crate::hash::AddressHash;
use crate::packet::Packet;

use super::path::{
    handle_decoded_path_request_local, handle_decoded_path_request_transit,
    handle_link_request_as_destination, handle_link_request_non_local,
};
use super::path_requests::PathRequest;
use super::TransportHandler;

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

pub(super) enum PendingLazyPacket {
    PathRequest { request: PathRequest, iface: AddressHash },
    LinkRequest { packet: Packet, iface: AddressHash },
}

pub(super) struct ResolvePermit {
    state: Arc<std::sync::Mutex<LazyDestinationState>>,
    addr: AddressHash,
    resolve_id: u64,
    released: bool,
}

impl ResolvePermit {
    fn mark_released(&mut self) {
        self.released = true;
    }
}

impl Drop for ResolvePermit {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.release_permit_raw(&self.addr, self.resolve_id);
    }
}

pub(super) enum ColdLookupAction {
    /// No resolver configured.
    NoResolver,
    /// Negative cache hit (unexpired).
    NegativeHit,
    /// Attached to an already in-flight resolution or dropped due to overload.
    Deferred,
    /// Start a new background resolution holding `permit`.
    Spawn {
        resolver: Arc<dyn DestinationResolver>,
        resolve_id: u64,
        resolve_timeout: Duration,
        cancel_flag: Arc<AtomicBool>,
        permit: ResolvePermit,
    },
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

pub(super) struct LazyDestinationState {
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

    negative_cache: HashMap<AddressHash, Instant>,
    negative_order: VecDeque<(Instant, AddressHash)>,

    overload_drops: u64,
    evictions: u64,
    cold_hits: u64,
    warm_hits: u64,
    negative_hits: u64,

    cached_pinned_destinations: usize,
    cached_in_links_len: usize,
}

impl LazyDestinationState {
    pub(super) fn new() -> Self {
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
            negative_cache: HashMap::new(),
            negative_order: VecDeque::new(),
            overload_drops: 0,
            evictions: 0,
            cold_hits: 0,
            warm_hits: 0,
            negative_hits: 0,
            cached_pinned_destinations: 0,
            cached_in_links_len: 0,
        }
    }

    pub(super) fn set_handler_weak(&mut self, weak: Weak<Mutex<TransportHandler>>) {
        self.handler_weak = weak;
    }

    pub(super) fn handler_arc(&self) -> Option<Arc<Mutex<TransportHandler>>> {
        self.handler_weak.upgrade()
    }

    pub(super) fn set_resolver(
        &mut self,
        resolver: Arc<dyn DestinationResolver>,
        config: LazyDestinationConfig,
    ) {
        self.resolver = Some(resolver);
        self.config = config;
    }

    pub(super) fn stats(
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

    pub(super) fn set_in_links_len(&mut self, len: usize) {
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

    pub(super) fn contains_resident(&self, addr: &AddressHash) -> bool {
        self.active.contains_key(addr)
    }

    pub(super) fn get_resident_no_hit(
        &self,
        addr: &AddressHash,
    ) -> Option<Arc<Mutex<SingleInputDestination>>> {
        self.active.get(addr).map(|entry| entry.destination.clone())
    }

    pub(super) fn get_resident_touch(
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

    pub(super) fn acquire_link_lease(&mut self, link_id: AddressHash, dest_hash: AddressHash) {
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

    pub(super) fn release_link_lease(&mut self, link_id: &AddressHash) {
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

    pub(super) fn clear_all_link_leases(&mut self) {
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
    pub(super) fn on_pinned_registered(&mut self, addr: &AddressHash, pinned_len: usize) {
        self.cached_pinned_destinations = pinned_len;
        self.remove_active_entry(addr);
        self.negative_cache.remove(addr);
    }

    /// Explicit `deregister_destination`: remove any resident lazy entry, negative
    /// cache entry, and cancel any in-flight resolve so stale results cannot publish.
    pub(super) fn on_deregistered(&mut self, addr: &AddressHash, pinned_len: usize) -> bool {
        self.cached_pinned_destinations = pinned_len;
        let removed_lazy = self.remove_active_entry(addr);
        self.negative_cache.remove(addr);
        if let Some(inflight) = self.active_in_flight.remove(addr) {
            inflight.cancel_flag.store(true, Ordering::Release);
            self.total_pending_packets =
                self.total_pending_packets.saturating_sub(inflight.pending.len());
        }
        removed_lazy
    }

    fn prune_negative_cache(&mut self, now: Instant) {
        while let Some((expires_at, addr)) = self.negative_order.front().copied() {
            if expires_at > now {
                break;
            }
            self.negative_order.pop_front();
            if self.negative_cache.get(&addr).copied() == Some(expires_at) {
                self.negative_cache.remove(&addr);
            }
        }
    }

    fn is_negatively_cached(&mut self, addr: &AddressHash, now: Instant) -> bool {
        self.prune_negative_cache(now);
        match self.negative_cache.get(addr).copied() {
            Some(expires_at) if expires_at > now => true,
            Some(_) => {
                self.negative_cache.remove(addr);
                false
            }
            None => false,
        }
    }

    fn insert_negative_cache(&mut self, addr: AddressHash, now: Instant) {
        if self.config.max_negative_cache == 0 || self.config.negative_cache_ttl.is_zero() {
            return;
        }
        self.prune_negative_cache(now);
        while self.negative_cache.len() >= self.config.max_negative_cache {
            let Some((old_exp, old_addr)) = self.negative_order.pop_front() else {
                break;
            };
            if self.negative_cache.get(&old_addr).copied() == Some(old_exp) {
                self.negative_cache.remove(&old_addr);
            }
        }
        let expires_at = now + self.config.negative_cache_ttl;
        self.negative_cache.insert(addr, expires_at);
        self.negative_order.push_back((expires_at, addr));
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

    pub(super) fn begin_or_enqueue_cold(
        state_arc: &Arc<std::sync::Mutex<Self>>,
        addr: AddressHash,
        packet: PendingLazyPacket,
    ) -> ColdLookupAction {
        let mut state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
        let Some(resolver) = state.resolver.clone() else {
            return ColdLookupAction::NoResolver;
        };
        let now = Instant::now();
        if state.is_negatively_cached(&addr, now) {
            state.negative_hits += 1;
            return ColdLookupAction::NegativeHit;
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

        if state.config.max_in_flight_resolutions == 0
            || state.in_flight_permits >= state.config.max_in_flight_resolutions
            || state.config.max_active_destinations == 0
            || state.config.max_pending_packets_per_addr == 0
            || state.total_pending_packets >= state.config.max_total_pending_packets
        {
            state.overload_drops += 1;
            return ColdLookupAction::Deferred;
        }

        // Reserve a destination capacity slot BEFORE spawning to enforce the hard cap.
        while state.active.len() + state.reserved_slots >= state.config.max_active_destinations {
            if !state.evict_one_unleased() {
                state.overload_drops += 1;
                return ColdLookupAction::Deferred;
            }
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

        ColdLookupAction::Spawn { resolver, resolve_id, resolve_timeout, cancel_flag, permit }
    }

    /// Cancels an in-flight resolution on timeout or shutdown, draining its pending
    /// packets immediately while keeping `in_flight_permits` and `reserved_slots`
    /// held until the blocking closure's `ResolvePermit` actually drops.
    fn cancel_in_flight(&mut self, addr: &AddressHash, resolve_id: u64) {
        let should_remove =
            self.active_in_flight.get(addr).is_some_and(|entry| entry.resolve_id == resolve_id);
        if should_remove {
            if let Some(inflight) = self.active_in_flight.remove(addr) {
                inflight.cancel_flag.store(true, Ordering::Release);
                self.total_pending_packets =
                    self.total_pending_packets.saturating_sub(inflight.pending.len());
            }
        }
    }

    /// Linearization point for a completing resolution: takes pending packets iff the
    /// entry is still active and uncancelled for `resolve_id`.
    fn take_in_flight_for_completion(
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
        let inflight = self.active_in_flight.remove(addr)?;
        inflight.cancel_flag.store(true, Ordering::Release);
        self.total_pending_packets =
            self.total_pending_packets.saturating_sub(inflight.pending.len());
        Some(inflight.pending)
    }

    fn release_permit_raw(&mut self, addr: &AddressHash, resolve_id: u64) {
        self.cancel_in_flight(addr, resolve_id);
        self.in_flight_permits = self.in_flight_permits.saturating_sub(1);
        self.reserved_slots = self.reserved_slots.saturating_sub(1);
    }

    fn publish_resolved(
        &mut self,
        addr: AddressHash,
        destination: Arc<Mutex<SingleInputDestination>>,
        app_data: Option<Vec<u8>>,
        mut permit: ResolvePermit,
    ) {
        // Atomically convert the reserved slot into a resident active entry.
        self.reserved_slots = self.reserved_slots.saturating_sub(1);
        self.in_flight_permits = self.in_flight_permits.saturating_sub(1);
        permit.mark_released();

        self.remove_active_entry(&addr);
        self.negative_cache.remove(&addr);
        let seq = self.alloc_lru_seq();
        self.active
            .insert(addr, LazyEntry { destination, app_data, lease_count: 0, last_used: seq });
        self.evictable_lru.insert(seq, addr);
        self.cold_hits += 1;
    }

    fn finish_miss(&mut self, addr: AddressHash, mut permit: ResolvePermit, cache_negative: bool) {
        self.reserved_slots = self.reserved_slots.saturating_sub(1);
        self.in_flight_permits = self.in_flight_permits.saturating_sub(1);
        permit.mark_released();

        if cache_negative {
            self.insert_negative_cache(addr, Instant::now());
        }
    }
}

pub(super) fn spawn_lazy_resolution(
    handler_arc: Arc<Mutex<TransportHandler>>,
    state_arc: Arc<std::sync::Mutex<LazyDestinationState>>,
    cancel: CancellationToken,
    addr: AddressHash,
    action: ColdLookupAction,
) {
    let ColdLookupAction::Spawn { resolver, resolve_id, resolve_timeout, cancel_flag, permit } =
        action
    else {
        return;
    };

    tokio::spawn(async move {
        let (tx, rx) = oneshot::channel::<(Option<ResolvedDestination>, ResolvePermit)>();
        let cancel_flag_bg = cancel_flag.clone();
        tokio::task::spawn_blocking(move || {
            let resolved = resolver.resolve(&addr);
            if !cancel_flag_bg.load(Ordering::Acquire) {
                let _ = tx.send((resolved, permit));
            }
            // If cancelled or receiver dropped, `permit` drops here inside spawn_blocking,
            // releasing `in_flight_permits` and `reserved_slots` only after the closure exits.
        });

        let wait_result = tokio::select! {
            _ = cancel.cancelled() => None,
            res = tokio::time::timeout(resolve_timeout, rx) => {
                match res {
                    Ok(Ok(pair)) => Some(pair),
                    _ => None,
                }
            }
        };

        let Some((resolved, permit)) = wait_result else {
            cancel_flag.store(true, Ordering::Release);
            state_arc.lock().unwrap_or_else(|e| e.into_inner()).cancel_in_flight(&addr, resolve_id);
            return;
        };

        complete_lazy_resolution(
            handler_arc,
            state_arc,
            cancel,
            addr,
            resolve_id,
            resolved,
            permit,
        )
        .await;
    });
}

async fn complete_lazy_resolution(
    handler_arc: Arc<Mutex<TransportHandler>>,
    state_arc: Arc<std::sync::Mutex<LazyDestinationState>>,
    cancel: CancellationToken,
    addr: AddressHash,
    resolve_id: u64,
    resolved: Option<ResolvedDestination>,
    permit: ResolvePermit,
) {
    let mut handler = handler_arc.lock().await;
    if cancel.is_cancelled() {
        state_arc.lock().unwrap_or_else(|e| e.into_inner()).cancel_in_flight(&addr, resolve_id);
        drop(permit);
        return;
    }

    // Re-check explicit `register_destination` precedence BEFORE touching active map.
    if let Some(pinned) = handler.single_in_destinations.get(&addr).cloned() {
        let pinned_app_data = handler.single_in_destination_app_data.get(&addr).cloned();
        let pending = {
            let mut state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
            let pending = state.take_in_flight_for_completion(&addr, resolve_id);
            state.finish_miss(addr, permit, false);
            pending
        };
        if let Some(pending) = pending {
            dispatch_pending_local(pinned, pinned_app_data, pending, &mut handler).await;
        }
        return;
    }

    // Take the in-flight entry once; if cancelled/deregistered/timed out, do not publish.
    let Some(pending) = state_arc
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take_in_flight_for_completion(&addr, resolve_id)
    else {
        drop(permit);
        return;
    };

    match resolved {
        Some(resolved) => {
            if resolved.destination.desc.address_hash != addr {
                log::warn!(
                    "tp({}): rejecting lazy destination {} with mismatched hash {}",
                    handler.config.name,
                    addr,
                    resolved.destination.desc.address_hash
                );
                state_arc.lock().unwrap_or_else(|e| e.into_inner()).finish_miss(addr, permit, true);
                dispatch_pending_miss(pending, &mut handler).await;
                return;
            }
            if resolved.destination.ratchets_enabled() || resolved.destination.deferred_proofs() {
                log::warn!(
                    "tp({}): rejecting lazy destination {} with unsupported stateful config (ratchets={}, deferred_proofs={})",
                    handler.config.name,
                    addr,
                    resolved.destination.ratchets_enabled(),
                    resolved.destination.deferred_proofs()
                );
                state_arc.lock().unwrap_or_else(|e| e.into_inner()).finish_miss(addr, permit, true);
                dispatch_pending_miss(pending, &mut handler).await;
                return;
            }

            let app_data = resolved.app_data;
            let dest_arc = Arc::new(Mutex::new(resolved.destination));
            state_arc.lock().unwrap_or_else(|e| e.into_inner()).publish_resolved(
                addr,
                dest_arc.clone(),
                app_data.clone(),
                permit,
            );
            dispatch_pending_local(dest_arc, app_data, pending, &mut handler).await;
        }
        None => {
            state_arc.lock().unwrap_or_else(|e| e.into_inner()).finish_miss(addr, permit, true);
            dispatch_pending_miss(pending, &mut handler).await;
        }
    }
}

async fn dispatch_pending_local<'a>(
    dest: Arc<Mutex<SingleInputDestination>>,
    app_data: Option<Vec<u8>>,
    pending: VecDeque<PendingLazyPacket>,
    handler: &mut MutexGuard<'a, TransportHandler>,
) {
    for item in pending {
        match item {
            PendingLazyPacket::PathRequest { request, iface } => {
                handle_decoded_path_request_local(
                    dest.clone(),
                    app_data.clone(),
                    request,
                    handler,
                    iface,
                )
                .await;
            }
            PendingLazyPacket::LinkRequest { packet, iface } => {
                handle_link_request_as_destination(dest.clone(), &packet, iface, handler).await;
            }
        }
    }
}

async fn dispatch_pending_miss<'a>(
    pending: VecDeque<PendingLazyPacket>,
    handler: &mut MutexGuard<'a, TransportHandler>,
) {
    for item in pending {
        match item {
            PendingLazyPacket::PathRequest { request, iface } => {
                handle_decoded_path_request_transit(request, handler, iface).await;
            }
            PendingLazyPacket::LinkRequest { packet, iface } => {
                handle_link_request_non_local(&packet, iface, handler).await;
            }
        }
    }
}
