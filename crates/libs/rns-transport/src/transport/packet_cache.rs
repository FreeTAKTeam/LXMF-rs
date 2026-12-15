use std::{
    cmp::min,
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use super::table_occupancy::memory_estimate::hash_table_bytes;
use super::table_occupancy::DuplicateFilterMemory;
use crate::{hash::AddressHash, hash::Hash, packet::Packet, packet::PacketType};

/// RNS `Transport.hashlist_maxsize`, split across two generations. Python
/// applies it whether or not transport is enabled, so it is not reduced for
/// client nodes here either.
const HASHLIST_MAXSIZE: usize = 1_000_000;

pub struct PacketTrack {
    pub time: Instant,
    pub min_hops: u8,
    pub source_iface: Option<AddressHash>,
    pub destination: AddressHash,
}

#[cfg(test)]
#[path = "tests/packet_cache_generations.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/duplicate_filter_reference.rs"]
mod reference_tests;

pub struct PacketCache {
    pub(super) link_receipts: super::link_packet_receipt::LinkReceiptRegistry,
    current: HashSet<Hash>,
    previous: HashSet<Hash>,
    map: HashMap<Hash, PacketTrack>,
    by_proof_destination: HashMap<AddressHash, Hash>,
    remove_cache: Vec<Hash>,
    reverse_routes: HashMap<Hash, AddressHash>,
}

impl PacketCache {
    pub fn new() -> Self {
        Self {
            link_receipts: Default::default(),
            current: HashSet::new(),
            previous: HashSet::new(),
            map: HashMap::new(),
            by_proof_destination: HashMap::new(),
            remove_cache: Vec::new(),
            reverse_routes: HashMap::new(),
        }
    }

    pub fn release(&mut self, duration: Duration) {
        self.link_receipts.release();
        for entry in &self.map {
            if entry.1.time.elapsed() > duration {
                self.remove_cache.push(*entry.0);
            }
        }

        for hash in &self.remove_cache {
            if self.map.remove(hash).is_some() {
                self.by_proof_destination.remove(&AddressHash::new_from_hash(hash));
                self.reverse_routes.remove(hash);
            }
        }

        self.remove_cache.clear();
    }

    #[cfg(test)]
    pub fn update(&mut self, packet: &Packet) -> bool {
        let hash = packet.hash();
        let is_new = !self.contains_hash(&hash);
        self.remember_hash(hash);
        self.track_packet(packet);
        is_new
    }

    pub(super) fn contains_hash(&self, hash: &Hash) -> bool {
        self.current.contains(hash) || self.previous.contains(hash)
    }

    pub(super) fn remember_hash(&mut self, hash: Hash) {
        self.current.insert(hash);
    }

    pub(super) fn forget_hash(&mut self, hash: &Hash) {
        self.current.remove(hash);
        self.previous.remove(hash);
    }

    /// Frozen RNS maintenance rotates only when the current generation exceeds
    /// half the one-million hash budget. Proof/source context has its own TTL.
    /// Packet hashes held across both duplicate-filter generations.
    pub fn hash_count(&self) -> usize {
        self.current.len() + self.previous.len()
    }

    /// Packets tracked for receipts, proofs and retransmission bookkeeping.
    pub fn tracked_count(&self) -> usize {
        self.map.len() + self.by_proof_destination.len() + self.reverse_routes.len()
    }

    /// Same membership semantics as RNS (`prev = current; current = set()`),
    /// but the displaced `previous` table is cleared and reused as the new
    /// generation (issue #709). A generation only rotates after outgrowing
    /// half the budget, so it always regrows to that size; reserving it up
    /// front avoids ~17 doubling rehashes that each held the old and new
    /// tables at once, and the free/reallocate churn of a 2^20-slot table on
    /// every rotation. Shrinking `previous` would not help: it rotates in with
    /// over 500k hashes, which still needs all 2^20 buckets.
    pub(super) fn maintain_duplicate_generations(&mut self) -> bool {
        if self.current.len() <= HASHLIST_MAXSIZE / 2 {
            return false;
        }
        std::mem::swap(&mut self.previous, &mut self.current);
        self.current.clear();
        self.current.reserve(self.previous.len());
        true
    }

    /// Duplicate-filter table sizes and estimated bytes for metrics.
    pub fn duplicate_filter_memory(&self) -> DuplicateFilterMemory {
        let bytes = |set: &HashSet<Hash>| hash_table_bytes::<Hash>(set.capacity());
        DuplicateFilterMemory {
            current_entries: self.current.len(),
            current_capacity: self.current.capacity(),
            current_estimated_bytes: bytes(&self.current),
            previous_entries: self.previous.len(),
            previous_capacity: self.previous.capacity(),
            previous_estimated_bytes: bytes(&self.previous),
        }
    }

    pub(super) fn track_packet(&mut self, packet: &Packet) {
        let hash = packet.hash();

        // Register outbound Data before handoff as well as recording received
        // Data through note_source. wire_receipt::validated_receipt_hash requires
        // this exact packet/recipient binding for explicit and implicit proofs;
        // duplicate membership alone carries no recipient or source authority.
        if packet.header.packet_type == PacketType::Data {
            self.by_proof_destination.insert(AddressHash::new_from_hash(&hash), hash);
        }

        let track = self.map.get_mut(&hash);
        if let Some(track) = track {
            track.time = Instant::now();
            track.min_hops = min(packet.header.hops, track.min_hops);
        } else {
            self.map.insert(
                hash,
                PacketTrack {
                    time: Instant::now(),
                    min_hops: packet.header.hops,
                    source_iface: None,
                    destination: packet.destination,
                },
            );
        }
    }

    pub fn restore_hashes(&mut self, hashes: impl IntoIterator<Item = Hash>) -> usize {
        let hashes = hashes.into_iter();
        // One allocation for a restored hashlist instead of repeated doubling.
        self.current.reserve(hashes.size_hint().0);
        let mut restored = 0;
        for hash in hashes {
            if self.current.insert(hash) {
                restored += 1;
            }
        }
        restored
    }

    pub fn note_source(&mut self, packet: &Packet, iface: AddressHash) {
        let hash = packet.hash();
        let now = Instant::now();
        self.by_proof_destination.insert(AddressHash::new_from_hash(&hash), hash);

        if let Some(track) = self.map.get_mut(&hash) {
            if packet.header.hops <= track.min_hops || track.source_iface.is_none() {
                track.source_iface = Some(iface);
                track.destination = packet.destination;
            }
            track.time = now;
            track.min_hops = min(packet.header.hops, track.min_hops);
        } else {
            self.map.insert(
                hash,
                PacketTrack {
                    time: now,
                    min_hops: packet.header.hops,
                    source_iface: Some(iface),
                    destination: packet.destination,
                },
            );
        }
    }

    pub(super) fn note_forwarded_data(&mut self, hash: Hash, outbound: AddressHash) {
        if self.map.contains_key(&hash) {
            self.reverse_routes.insert(hash, outbound);
        }
    }

    pub(super) fn take_proof_source(
        &mut self,
        destination: &AddressHash,
        ingress: AddressHash,
    ) -> Option<AddressHash> {
        let hash = self.by_proof_destination.get(destination)?;
        let source = self.map.get(hash)?.source_iface?;
        // Only an accepted Data dispatch creates reverse-routing authority.
        // Frozen Transport pops before checking the incoming interface.
        if self.reverse_routes.remove(hash)? != ingress {
            return None;
        }
        Some(source)
    }

    pub fn source_iface_for_hash(&self, hash: &Hash) -> Option<AddressHash> {
        self.map.get(hash).and_then(|track| track.source_iface)
    }

    pub fn source_iface_for_proof_destination(
        &self,
        destination: &AddressHash,
    ) -> Option<(Hash, AddressHash)> {
        let hash = self.by_proof_destination.get(destination)?;
        let source_iface = self.source_iface_for_hash(hash)?;
        Some((*hash, source_iface))
    }

    pub fn proof_context_for_destination(
        &self,
        destination: &AddressHash,
    ) -> Option<(Hash, AddressHash, Option<AddressHash>)> {
        let hash = *self.by_proof_destination.get(destination)?;
        let track = self.map.get(&hash)?;
        Some((hash, track.destination, track.source_iface))
    }

    pub(super) fn tracked_destinations(&self) -> impl Iterator<Item = AddressHash> + '_ {
        self.map.values().map(|entry| entry.destination)
    }

    pub(super) fn iter_hashes(&self) -> impl ExactSizeIterator<Item = &Hash> {
        self.current.iter()
    }

    #[cfg(test)]
    pub fn hashes(&self) -> Vec<Hash> {
        self.current.iter().copied().collect()
    }
}
