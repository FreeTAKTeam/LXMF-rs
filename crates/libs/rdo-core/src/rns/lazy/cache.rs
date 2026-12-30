//! The active owners: loaded once each, leased while a request runs, and evicted
//! least recently used first.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex as StdMutex};

use rns_transport::hash::AddressHash;

use super::super::lock;
use super::LazyOwnerConfig;
use crate::error::RdoError;
use crate::identity::{Destination, SigningIdentity};
use crate::object::ObjectIdentity;
use crate::owner::Owner;
use crate::store::{BoundedOwnerStore, StoreError};

#[derive(Clone)]
enum InFlightState {
    Loading,
    Ready,
    NotFound,
    Failed(String),
}

struct InFlightLoad {
    state: StdMutex<InFlightState>,
    done: Condvar,
}

impl InFlightLoad {
    fn new() -> Self {
        Self { state: StdMutex::new(InFlightState::Loading), done: Condvar::new() }
    }

    fn finish(&self, outcome: InFlightState) {
        let mut state = lock(&self.state);
        *state = outcome;
        self.done.notify_all();
    }

    fn wait(&self) -> InFlightState {
        let mut state = lock(&self.state);
        while matches!(*state, InFlightState::Loading) {
            state = self.done.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        state.clone()
    }
}

struct LazyOwnerEntry {
    owner: Arc<StdMutex<Owner>>,
    lease_count: usize,
    last_used: u64,
    resident_revisions: usize,
    resident_revision_bytes: usize,
}

struct CacheInner {
    active: HashMap<Destination, LazyOwnerEntry>,
    /// Strictly unleased entries (`lease_count == 0`) ordered by monotonic LRU sequence.
    evictable_lru: BTreeMap<u64, Destination>,
    next_lru_seq: u64,
    in_flight: HashMap<Destination, Arc<InFlightLoad>>,
    reserved_slots: usize,
    live_leases: usize,
    total_resident_revisions: usize,
    total_resident_revision_bytes: usize,
    singleflight_coalesced: u64,
    owner_evictions: u64,
    overload_drops: u64,
    cold_hits: u64,
    warm_hits: u64,
}

impl CacheInner {
    fn new() -> Self {
        Self {
            active: HashMap::new(),
            evictable_lru: BTreeMap::new(),
            next_lru_seq: 0,
            in_flight: HashMap::new(),
            reserved_slots: 0,
            live_leases: 0,
            total_resident_revisions: 0,
            total_resident_revision_bytes: 0,
            singleflight_coalesced: 0,
            owner_evictions: 0,
            overload_drops: 0,
            cold_hits: 0,
            warm_hits: 0,
        }
    }

    fn alloc_lru_seq(&mut self) -> u64 {
        self.next_lru_seq = self.next_lru_seq.wrapping_add(1);
        self.next_lru_seq
    }

    fn evict_one_unleased(&mut self) -> bool {
        let Some((_, dest)) = self.evictable_lru.pop_first() else {
            return false;
        };
        if let Some(entry) = self.active.remove(&dest) {
            self.total_resident_revisions =
                self.total_resident_revisions.saturating_sub(entry.resident_revisions);
            self.total_resident_revision_bytes =
                self.total_resident_revision_bytes.saturating_sub(entry.resident_revision_bytes);
            self.owner_evictions += 1;
            true
        } else {
            false
        }
    }
}

pub(in crate::rns) struct CacheStatsSnapshot {
    pub lazy_active_owners: usize,
    pub live_owner_leases: usize,
    pub resident_revisions: usize,
    pub resident_revision_bytes: usize,
    pub singleflight_coalesced: u64,
    pub owner_evictions: u64,
    pub overload_drops: u64,
    pub cold_hits: u64,
    pub warm_hits: u64,
}

pub(in crate::rns) struct LazyOwnerCache {
    config: LazyOwnerConfig,
    inner: StdMutex<CacheInner>,
}

pub(in crate::rns) enum AcquireOutcome {
    Leased(OwnerLease),
    NotFound,
    Overloaded,
    Failed(String),
}

pub(in crate::rns) struct OwnerLease {
    cache: Arc<LazyOwnerCache>,
    dest: Destination,
    owner: Arc<StdMutex<Owner>>,
}

impl OwnerLease {
    pub fn owner(&self) -> &Arc<StdMutex<Owner>> {
        &self.owner
    }

    pub fn update_residency(&self, revs: usize, bytes: usize) {
        let mut inner = lock(&self.cache.inner);
        let Some(entry) = inner.active.get_mut(&self.dest) else {
            return;
        };
        let old_revs = entry.resident_revisions;
        let old_bytes = entry.resident_revision_bytes;
        entry.resident_revisions = revs;
        entry.resident_revision_bytes = bytes;
        inner.total_resident_revisions =
            inner.total_resident_revisions.saturating_sub(old_revs).saturating_add(revs);
        inner.total_resident_revision_bytes =
            inner.total_resident_revision_bytes.saturating_sub(old_bytes).saturating_add(bytes);
    }
}

impl Drop for OwnerLease {
    fn drop(&mut self) {
        let mut inner = lock(&self.cache.inner);
        let Some(became_unleased) = inner.active.get_mut(&self.dest).map(|entry| {
            entry.lease_count = entry.lease_count.saturating_sub(1);
            entry.lease_count == 0
        }) else {
            return;
        };
        inner.live_leases = inner.live_leases.saturating_sub(1);
        if became_unleased {
            let seq = inner.alloc_lru_seq();
            if let Some(entry) = inner.active.get_mut(&self.dest) {
                entry.last_used = seq;
                inner.evictable_lru.insert(seq, self.dest);
            }
        }
    }
}

struct ReservationGuard {
    cache: Arc<LazyOwnerCache>,
    dest: Destination,
    flight: Arc<InFlightLoad>,
    finished: bool,
}

impl ReservationGuard {
    fn finish(mut self, outcome: InFlightState) {
        self.finished = true;
        {
            let mut inner = lock(&self.cache.inner);
            inner.reserved_slots = inner.reserved_slots.saturating_sub(1);
            inner.in_flight.remove(&self.dest);
        }
        self.flight.finish(outcome);
    }
}

impl Drop for ReservationGuard {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        {
            let mut inner = lock(&self.cache.inner);
            inner.reserved_slots = inner.reserved_slots.saturating_sub(1);
            inner.in_flight.remove(&self.dest);
        }
        self.flight.finish(InFlightState::Failed("lazy owner loader panicked".into()));
    }
}

impl LazyOwnerCache {
    pub fn new(config: LazyOwnerConfig) -> Self {
        assert!(config.history_window >= 1, "LazyOwnerConfig::history_window must be >= 1");
        Self { config, inner: StdMutex::new(CacheInner::new()) }
    }

    pub fn store(&self) -> &Arc<dyn BoundedOwnerStore> {
        &self.config.store
    }

    pub fn stats(&self) -> CacheStatsSnapshot {
        let inner = lock(&self.inner);
        CacheStatsSnapshot {
            lazy_active_owners: inner.active.len(),
            live_owner_leases: inner.live_leases,
            resident_revisions: inner.total_resident_revisions,
            resident_revision_bytes: inner.total_resident_revision_bytes,
            singleflight_coalesced: inner.singleflight_coalesced,
            owner_evictions: inner.owner_evictions,
            overload_drops: inner.overload_drops,
            cold_hits: inner.cold_hits,
            warm_hits: inner.warm_hits,
        }
    }

    /// Acquires a lease on a lazily loaded owner for `dest`. Must be called on a blocking thread.
    pub fn acquire(self: &Arc<Self>, dest: Destination) -> AcquireOutcome {
        loop {
            let flight = {
                let mut inner = lock(&self.inner);
                if inner.active.contains_key(&dest) {
                    let (old_seq, owner) = {
                        let entry = inner.active.get_mut(&dest).expect("checked contains_key");
                        let old_seq = (entry.lease_count == 0).then_some(entry.last_used);
                        entry.lease_count += 1;
                        (old_seq, entry.owner.clone())
                    };
                    if let Some(seq) = old_seq {
                        inner.evictable_lru.remove(&seq);
                    }
                    inner.live_leases += 1;
                    inner.warm_hits += 1;
                    return AcquireOutcome::Leased(OwnerLease { cache: self.clone(), dest, owner });
                }

                if let Some(existing) = inner.in_flight.get(&dest).cloned() {
                    inner.singleflight_coalesced += 1;
                    existing
                } else {
                    if self.config.max_active_owners == 0 {
                        inner.overload_drops += 1;
                        return AcquireOutcome::Overloaded;
                    }
                    // Reserve a capacity slot BEFORE calling keys or store.
                    while inner.active.len() + inner.reserved_slots >= self.config.max_active_owners
                    {
                        if !inner.evict_one_unleased() {
                            inner.overload_drops += 1;
                            return AcquireOutcome::Overloaded;
                        }
                    }
                    inner.reserved_slots += 1;
                    let new_flight = Arc::new(InFlightLoad::new());
                    inner.in_flight.insert(dest, new_flight.clone());
                    let guard = ReservationGuard {
                        cache: self.clone(),
                        dest,
                        flight: new_flight,
                        finished: false,
                    };
                    drop(inner);
                    return self.load_cold(dest, guard);
                }
            };

            match flight.wait() {
                InFlightState::Ready => continue,
                InFlightState::NotFound => return AcquireOutcome::NotFound,
                InFlightState::Failed(error) => return AcquireOutcome::Failed(error),
                InFlightState::Loading => continue,
            }
        }
    }

    fn load_cold(
        self: &Arc<Self>,
        dest: Destination,
        mut guard: ReservationGuard,
    ) -> AcquireOutcome {
        match self.config.store.exists(&dest) {
            Ok(true) => {}
            Ok(false) => {
                guard.finish(InFlightState::NotFound);
                return AcquireOutcome::NotFound;
            }
            Err(error) => {
                let msg = error.to_string();
                guard.finish(InFlightState::Failed(msg.clone()));
                return AcquireOutcome::Failed(msg);
            }
        }

        let priv_id = match self.config.keys.object_key(&dest) {
            Ok(Some(id)) => id,
            Ok(None) => {
                guard.finish(InFlightState::NotFound);
                return AcquireOutcome::NotFound;
            }
            Err(error) => {
                let msg = error.to_string();
                guard.finish(InFlightState::Failed(msg.clone()));
                return AcquireOutcome::Failed(msg);
            }
        };

        let signing = SigningIdentity::from_private_bytes(&priv_id.to_private_key_bytes());
        let derived = ObjectIdentity::new(signing.public()).destination();
        if derived != dest {
            let msg = format!(
                "key provider returned identity for {} instead of {}",
                AddressHash::new(derived),
                AddressHash::new(dest)
            );
            guard.finish(InFlightState::Failed(msg.clone()));
            return AcquireOutcome::Failed(msg);
        }

        let owner = match Owner::open_object_window(
            signing,
            self.config.store.clone(),
            self.config.history_window,
        ) {
            Ok(owner) => owner,
            Err(RdoError::Store(StoreError::UnknownObject)) => {
                guard.finish(InFlightState::NotFound);
                return AcquireOutcome::NotFound;
            }
            Err(error) => {
                let msg = error.to_string();
                guard.finish(InFlightState::Failed(msg.clone()));
                return AcquireOutcome::Failed(msg);
            }
        };

        let revs = owner.resident_revisions();
        let bytes = owner.resident_revision_bytes();
        let owner_arc = Arc::new(StdMutex::new(owner));

        let flight = {
            let mut inner = lock(&self.inner);
            guard.finished = true;
            inner.reserved_slots = inner.reserved_slots.saturating_sub(1);
            inner.in_flight.remove(&dest);
            let seq = inner.alloc_lru_seq();
            inner.active.insert(
                dest,
                LazyOwnerEntry {
                    owner: owner_arc.clone(),
                    lease_count: 1,
                    last_used: seq,
                    resident_revisions: revs,
                    resident_revision_bytes: bytes,
                },
            );
            inner.live_leases += 1;
            inner.total_resident_revisions += revs;
            inner.total_resident_revision_bytes += bytes;
            inner.cold_hits += 1;
            guard.flight.clone()
        };
        flight.finish(InFlightState::Ready);

        AcquireOutcome::Leased(OwnerLease { cache: self.clone(), dest, owner: owner_arc })
    }
}
