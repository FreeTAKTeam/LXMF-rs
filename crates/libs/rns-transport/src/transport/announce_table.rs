use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use rand_core::{OsRng, RngCore};
use std::path::{Path, PathBuf};
use tokio::time::{Duration, Instant};

use crate::hash::{AddressHash, Hash};
use crate::iface::{TxMessage, TxMessageType};
use crate::packet::{Header, HeaderType, Packet, PacketContext, PropagationType};

const PATHFINDER_RETRY_GRACE: Duration = Duration::from_secs(5);
const PATHFINDER_RETRY_WINDOW: Duration = Duration::from_millis(500);
const PATH_RESPONSE_GRACE: Duration = Duration::from_millis(400);
pub(super) const PATH_RESPONSE_ROAMING_GRACE: Duration = Duration::from_millis(1500);

mod cache;
use cache::AnnounceCache;
pub(crate) use cache::{load_disk_path_responses, CachedAnnounceSource};
mod responses;

#[derive(Clone)]
pub struct AnnounceEntry {
    pub packet: Arc<Packet>,
    pub timeout: Instant,
    pub received_from: AddressHash,
    pub retries: u8,
    pub hops: u8,
    pub response_to_iface: Option<AddressHash>,
    /// When this packet was first broadcast. `retries` cannot tell: a local
    /// client's announce starts at the retry limit before its first send.
    pub first_sent_at: Option<Instant>,
}

impl AnnounceEntry {
    fn retransmit_at(&mut self, transport_id: &AddressHash, now: Instant) -> Option<TxMessage> {
        // Python checks `time.time() > deadline`; equality is still early.
        if now <= self.timeout {
            return None;
        }

        self.retries = self.retries.saturating_add(1);
        self.timeout = now + PATHFINDER_RETRY_GRACE + retry_window();

        let packet = Packet {
            header: Header {
                ifac_flag: self.packet.header.ifac_flag,
                header_type: HeaderType::Type2,
                context_flag: self.packet.header.context_flag,
                propagation_type: PropagationType::Transport,
                destination_type: self.packet.header.destination_type,
                packet_type: self.packet.header.packet_type,
                hops: self.hops,
            },
            ifac: None,
            destination: self.packet.destination,
            transport: Some(*transport_id),
            context: self.packet.context,
            data: self.packet.data.clone(),
        };

        let tx_type = match self.response_to_iface {
            Some(iface) => TxMessageType::Direct(iface),
            None => TxMessageType::Broadcast(Some(self.received_from)),
        };

        Some(TxMessage { tx_type, packet })
    }
}

fn retry_window() -> Duration {
    let window_ms = PATHFINDER_RETRY_WINDOW.as_millis() as u64;
    let mut rng = OsRng;
    Duration::from_millis(u64::from(rng.next_u32()) % (window_ms + 1))
}

/// A path response whose cached announce must first be read back from disk.
#[derive(Clone, Copy)]
pub(crate) struct DiskPathResponse {
    pub(crate) packet_hash: Hash,
    to_iface: AddressHash,
    hops: u8,
    timeout: Instant,
}

pub struct AnnounceTable {
    map: BTreeMap<AddressHash, AnnounceEntry>,
    responses: BTreeMap<AddressHash, AnnounceEntry>,
    disk_responses: BTreeMap<AddressHash, DiskPathResponse>,
    response_queued: Arc<tokio::sync::Notify>,
    cache: AnnounceCache,
    /// Storage root whose `cache/announces` holds every `Disk` cache entry.
    storage_root: Option<PathBuf>,
    retry_limit: u8,
}

impl AnnounceTable {
    pub fn new(cache_capacity: usize, retry_limit: u8) -> Self {
        Self {
            map: BTreeMap::new(),
            responses: BTreeMap::new(),
            disk_responses: BTreeMap::new(),
            response_queued: Arc::default(),
            cache: AnnounceCache::new(cache_capacity),
            storage_root: None,
            retry_limit,
        }
    }

    pub fn add(&mut self, announce: &Packet, destination: AddressHash, received_from: AddressHash) {
        let now = Instant::now();
        let hops = announce.header.hops;

        let entry = AnnounceEntry {
            packet: Arc::new(announce.clone()),
            timeout: now + retry_window(),
            received_from,
            retries: 0,
            hops,
            response_to_iface: None,
            first_sent_at: None,
        };

        self.map.insert(destination, entry);
    }

    /// Queue an announce received from a local shared-instance client.
    /// Python Reticulum gives this path an immediate first retransmit and
    /// initializes it at the retry limit so that exactly one rebroadcast is
    /// emitted before the entry moves to the bounded cache.
    pub(super) fn add_local_client(
        &mut self,
        announce: &Packet,
        destination: AddressHash,
        received_from: AddressHash,
    ) {
        let entry = AnnounceEntry {
            packet: Arc::new(announce.clone()),
            timeout: Instant::now(),
            received_from,
            retries: self.retry_limit,
            hops: announce.header.hops,
            response_to_iface: None,
            first_sent_at: None,
        };

        self.map.insert(destination, entry);
    }

    pub(crate) fn add_cached(
        &mut self,
        announce: &Packet,
        destination: AddressHash,
        received_from: AddressHash,
    ) {
        // Every packet lookup reads the retransmission queue first, and both
        // `observe_passed_rebroadcast` and `drain_retransmissions` copy a
        // queued entry over the cache when it retires. Leaving one untouched
        // here would keep serving the announce this one supersedes, after the
        // path table has already accepted this one. Refresh it in place: the
        // pending rebroadcast keeps its own schedule and context, being an
        // ordinary announce this node still owes rather than the path response
        // that refreshed it.
        if let Some(queued) = self.map.get_mut(&destination) {
            let context = queued.packet.context;
            queued.packet = Arc::new(announce.clone());
            Arc::make_mut(&mut queued.packet).context = context;
            queued.hops = announce.header.hops;
            queued.received_from = received_from;
            queued.first_sent_at = None;
            return;
        }

        self.cache.insert(destination, CachedAnnounceSource::Memory(Arc::new(announce.clone())));
    }

    fn do_add_response(
        &mut self,
        mut response: AnnounceEntry,
        destination: AddressHash,
        to_iface: AddressHash,
        hops: u8,
        extra_grace: Duration,
    ) {
        response.retries = self.retry_limit;
        response.hops = hops;
        response.timeout = Instant::now() + PATH_RESPONSE_GRACE + extra_grace;
        response.response_to_iface = Some(to_iface);
        Arc::make_mut(&mut response.packet).context = PacketContext::PathResponse;

        self.responses.insert(destination, response);
        self.response_queued.notify_one();
    }

    pub fn add_response(
        &mut self,
        destination: AddressHash,
        to_iface: AddressHash,
        hops: u8,
    ) -> bool {
        self.add_response_with_extra_grace(destination, to_iface, hops, Duration::ZERO)
    }

    pub fn add_response_with_extra_grace(
        &mut self,
        destination: AddressHash,
        to_iface: AddressHash,
        hops: u8,
        extra_grace: Duration,
    ) -> bool {
        if let Some(entry) = self.map.get(&destination) {
            self.do_add_response(entry.clone(), destination, to_iface, hops, extra_grace);
            return true;
        }

        match self.cache.get(&destination) {
            Some(CachedAnnounceSource::Memory(packet)) => {
                let entry = AnnounceEntry {
                    packet: Arc::clone(packet),
                    timeout: Instant::now(),
                    received_from: to_iface,
                    retries: 0,
                    hops,
                    response_to_iface: None,
                    first_sent_at: None,
                };
                self.do_add_response(entry, destination, to_iface, hops, extra_grace);
                true
            }
            Some(CachedAnnounceSource::Disk(packet_hash)) => {
                // The response worker reads the file outside the handler lock.
                let timeout = Instant::now() + PATH_RESPONSE_GRACE + extra_grace;
                let packet_hash = *packet_hash;
                let response = DiskPathResponse { packet_hash, to_iface, hops, timeout };
                self.disk_responses.insert(destination, response);
                self.response_queued.notify_one();
                true
            }
            None => false,
        }
    }

    pub(crate) fn take_disk_responses(
        &mut self,
        limit: usize,
    ) -> Vec<(AddressHash, DiskPathResponse)> {
        core::iter::from_fn(|| self.disk_responses.pop_first()).take(limit).collect()
    }

    /// Schedule a path response whose announce was read back from disk.
    pub(crate) fn add_loaded_response(
        &mut self,
        destination: AddressHash,
        response: DiskPathResponse,
        mut packet: Packet,
    ) {
        packet.context = PacketContext::PathResponse;
        let entry = AnnounceEntry {
            packet: Arc::new(packet),
            timeout: response.timeout,
            received_from: response.to_iface,
            retries: self.retry_limit,
            hops: response.hops,
            response_to_iface: Some(response.to_iface),
            first_sent_at: None,
        };
        // A response queued from memory while the file was read is newer.
        self.responses.entry(destination).or_insert(entry);
    }

    pub(crate) fn storage_root(&self) -> Option<&Path> {
        self.storage_root.as_deref()
    }

    /// Bind `Disk` entries to `root`; false when already bound elsewhere.
    pub(crate) fn bind_storage_root(&mut self, root: &Path) -> bool {
        self.storage_root.get_or_insert_with(|| root.to_path_buf()) == root
    }

    /// Restore a cached announce that already lives on disk under `packet_hash`.
    /// An entry already present (the active row's, restored first) is kept.
    pub(crate) fn add_cached_on_disk(&mut self, destination: AddressHash, packet_hash: Hash) {
        if !self.map.contains_key(&destination) && self.cache.get(&destination).is_none() {
            self.cache.insert(destination, CachedAnnounceSource::Disk(packet_hash));
        }
    }

    /// Drop the in-memory copy of each announce a save wrote under `root`,
    /// keeping its packet hash. An entry replaced since the save captured it
    /// keeps its newer packet; queued entries keep theirs for retransmission.
    pub(crate) fn release_persisted(
        &mut self,
        root: &Path,
        written: impl IntoIterator<Item = (Arc<Packet>, Hash)>,
    ) -> usize {
        if !self.bind_storage_root(root) {
            return 0;
        }
        let mut released = 0;
        for (packet, packet_hash) in written {
            if let Some(entry) = self.cache.get_mut(&packet.destination) {
                if matches!(entry, CachedAnnounceSource::Memory(held) if Arc::ptr_eq(held, &packet))
                {
                    *entry = CachedAnnounceSource::Disk(packet_hash);
                    released += 1;
                }
            }
        }
        released
    }

    /// In-memory packet only: `Disk` cache entries read as absent here.
    #[cfg(test)]
    pub fn packet_for_destination(&self, destination: &AddressHash) -> Option<Packet> {
        self.cached_packet_for_destination(destination)
            .or_else(|| self.responses.get(destination).map(|entry| (*entry.packet).clone()))
    }

    #[cfg(test)]
    pub fn cached_packet_for_destination(&self, destination: &AddressHash) -> Option<Packet> {
        match self.shared_cached_packet_for_destination(destination)? {
            CachedAnnounceSource::Memory(packet) => Some((*packet).clone()),
            CachedAnnounceSource::Disk(_) => None,
        }
    }

    pub(crate) fn has_cached_packet_for_destination(&self, destination: &AddressHash) -> bool {
        self.map.contains_key(destination) || self.cache.get(destination).is_some()
    }

    /// Cached announce handle for readers that outlive the table lock.
    /// Cloning the `Arc` avoids copying the packet payload.
    pub(crate) fn shared_cached_packet_for_destination(
        &self,
        destination: &AddressHash,
    ) -> Option<CachedAnnounceSource> {
        self.map
            .get(destination)
            .map(|entry| CachedAnnounceSource::Memory(Arc::clone(&entry.packet)))
            .or_else(|| self.cache.get(destination).cloned())
    }

    pub fn observe_passed_rebroadcast(
        &mut self,
        destination: &AddressHash,
        observed_hops: u8,
    ) -> bool {
        let Some(entry) = self.map.get(destination) else {
            return false;
        };
        if entry.retries == 0 || Instant::now() >= entry.timeout {
            return false;
        }
        if Some(observed_hops) != entry.hops.checked_add(1) {
            return false;
        }

        if let Some(announce) = self.map.remove(destination) {
            self.cache.insert(*destination, announce);
            return true;
        }
        false
    }

    /// `(retransmission queue, bounded cache)` sizes. The two tiers are
    /// private, and `packet_for_destination` cannot tell them apart, but which
    /// one an announce lands in is the whole behaviour under test.
    #[cfg(test)]
    pub(crate) fn tier_sizes(&self) -> (usize, usize) {
        self.occupancy()
    }

    /// `(retransmission queue, bounded cache)` sizes for metrics.
    pub fn occupancy(&self) -> (usize, usize) {
        (self.map.len(), self.cache.len())
    }

    /// Estimated bytes held by the bounded cache; see `AnnounceCache`.
    pub fn cache_estimated_bytes(&self) -> usize {
        self.cache.estimated_bytes()
    }

    pub fn cache_capacity(&self) -> usize {
        self.cache.capacity
    }

    #[cfg(test)]
    pub(super) fn timeout_for_destination(&self, destination: &AddressHash) -> Option<Instant> {
        self.map.get(destination).map(|entry| entry.timeout)
    }

    #[cfg(test)]
    pub(crate) fn pending_response_for_destination(
        &self,
        destination: &AddressHash,
    ) -> Option<&AnnounceEntry> {
        self.responses.get(destination)
    }

    #[cfg(test)]
    pub(super) fn drain_retransmissions(&mut self, transport_id: &AddressHash) -> Vec<TxMessage> {
        self.drain_retransmissions_at(transport_id, Instant::now())
            .into_iter()
            .map(|(message, _)| message)
            .collect()
    }

    /// Due messages. A repeat comes with the time of its first broadcast.
    pub(super) fn drain_retransmissions_at(
        &mut self,
        transport_id: &AddressHash,
        now: Instant,
    ) -> Vec<(TxMessage, Option<Instant>)> {
        let mut messages = vec![];
        let mut completed = vec![];

        for (destination, ref mut entry) in &mut self.map {
            if self.responses.contains_key(destination) {
                continue;
            }

            if entry.retries > self.retry_limit {
                completed.push(*destination);
                continue;
            }

            if now < entry.timeout {
                continue;
            }

            if let Some(message) = entry.retransmit_at(transport_id, now) {
                messages.push((message, entry.first_sent_at));
                entry.first_sent_at.get_or_insert(now);
                if entry.retries > self.retry_limit {
                    completed.push(*destination);
                }
            }
        }

        let n_announces = messages.len();

        let responses = self.drain_due_responses_at(transport_id, now);
        messages.extend(responses.into_iter().map(|message| (message, None)));
        let n_responses = messages.len() - n_announces;

        if !(messages.is_empty() && completed.is_empty()) {
            log::trace!(
                "Announce cache: {} retransmitted, {} path responses, {} dropped",
                n_announces,
                n_responses,
                completed.len(),
            );
        }

        for destination in completed {
            if let Some(announce) = self.map.remove(&destination) {
                self.cache.insert(destination, announce);
            }
        }

        messages
    }
}

impl Default for AnnounceTable {
    fn default() -> Self {
        Self::new(100_000, 1)
    }
}

#[cfg(test)]
mod tests {
    include!("announce_table_tests.rs");
    include!("announce_table_memory_tests.rs");
}

#[cfg(test)]
mod on_disk_tests;
