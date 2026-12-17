//! The bounded cached half of the announce table (issue #780).
//!
//! Python keeps a cached announce only on disk (`cache/announces/<packet
//! hash>`) and reads it back to answer a path request. Here a cached announce
//! stays in memory until a path-table save has written it to that cache, and
//! is then reduced to the packet hash it was written under.
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use super::AnnounceEntry;
use crate::hash::{AddressHash, Hash};
use crate::packet::Packet;
use crate::transport::path_table::PathTable;
use crate::transport::reticulum_announce_cache::{
    CachedAnnouncePacketRestore, ReticulumAnnounceCache,
};

// Each tick reads at most this many files, so a path-request flood cannot
// hold up announce retransmission; the rest wait for later ticks.
const DISK_PATH_RESPONSES_PER_TICK: usize = 32;

#[derive(Clone)]
pub(crate) enum CachedAnnounceSource {
    /// Not yet written by a path-table save.
    Memory(Arc<Packet>),
    /// Written to `cache/announces` under this packet hash.
    Disk(Hash),
}

impl From<AnnounceEntry> for CachedAnnounceSource {
    fn from(entry: AnnounceEntry) -> Self {
        Self::Memory(entry.packet)
    }
}

impl CachedAnnounceSource {
    /// Same in-memory packet, or same on-disk hash.
    #[cfg(test)]
    pub(crate) fn same_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Memory(left), Self::Memory(right)) => Arc::ptr_eq(left, right),
            (Self::Disk(left), Self::Disk(right)) => left == right,
            _ => false,
        }
    }

    #[cfg(test)]
    pub(crate) fn memory(&self) -> Option<&Arc<Packet>> {
        match self {
            Self::Memory(packet) => Some(packet),
            Self::Disk(_) => None,
        }
    }

    /// Read a disk entry from the file its live path row names.
    pub(crate) fn at_live_row(self, paths: &PathTable, destination: &AddressHash) -> Self {
        match self {
            Self::Disk(stored) => Self::Disk(live_file_hash(paths, destination, stored)),
            memory => memory,
        }
    }

    /// Clone or read back the cached announce for `destination`. Call without
    /// holding the transport handler lock: a disk entry does file I/O.
    pub(crate) async fn load(
        self,
        storage_root: Option<&Path>,
        destination: &AddressHash,
    ) -> Option<Packet> {
        match self {
            Self::Memory(packet) => Some((*packet).clone()),
            Self::Disk(packet_hash) => {
                read_cached_announce(storage_root?, packet_hash, destination).await
            }
        }
    }
}

/// The file Python reads: the live path row's packet hash
/// (`path_table[dst][IDX_PT_PACKET]`), which cleanup keeps. Without a row,
/// the hash the entry was written under.
fn live_file_hash(paths: &PathTable, destination: &AddressHash, stored: Hash) -> Hash {
    paths.get(destination).map_or(stored, |row| row.packet_hash)
}

/// Read one cached announce file; any failure is logged. Like Python's
/// `get_cached_packet` this only unpacks: the signature was verified when the
/// announce was accepted or restored, and every receiver verifies it again.
async fn read_cached_announce(
    storage_root: &Path,
    packet_hash: Hash,
    destination: &AddressHash,
) -> Option<Packet> {
    match ReticulumAnnounceCache::new(storage_root).read_announce(packet_hash).await {
        Ok(CachedAnnouncePacketRestore::Restored(packet, _))
            if packet.destination == *destination =>
        {
            Some(packet)
        }
        Ok(CachedAnnouncePacketRestore::Restored(..)) => {
            log::warn!("cached announce {packet_hash} does not belong to {destination}");
            None
        }
        Ok(CachedAnnouncePacketRestore::Missing) => {
            log::warn!("cached announce {packet_hash} for {destination} is missing from disk");
            None
        }
        Ok(CachedAnnouncePacketRestore::Invalid) => {
            log::warn!("cached announce {packet_hash} for {destination} is invalid on disk");
            None
        }
        Err(error) => {
            log::warn!("failed to read cached announce {packet_hash} for {destination}: {error}");
            None
        }
    }
}

pub(crate) struct AnnounceCache {
    newer: Option<BTreeMap<AddressHash, CachedAnnounceSource>>,
    older: Option<BTreeMap<AddressHash, CachedAnnounceSource>>,
    pub(super) capacity: usize,
}

impl AnnounceCache {
    pub(crate) fn new(capacity: usize) -> Self {
        Self { newer: Some(BTreeMap::new()), older: None, capacity }
    }

    pub(crate) fn insert(
        &mut self,
        destination: AddressHash,
        entry: impl Into<CachedAnnounceSource>,
    ) {
        let entry = entry.into();
        // Refreshing a destination the cache already holds does not grow it,
        // so it must not cost an unrelated destination its entry.
        if let Some(existing) = self.newer.as_mut().and_then(|newer| newer.get_mut(&destination)) {
            *existing = entry;
            return;
        }

        // Held in the older generation instead: take it back, so that one
        // destination does not occupy two slots while `get` reads only one.
        if self.older.as_mut().is_some_and(|older| older.remove(&destination).is_some())
            && self.older.as_ref().is_some_and(|older| older.is_empty())
        {
            self.older = None;
        }

        if self.capacity > 0 && self.len() >= self.capacity {
            self.evict_one();
        }

        if self.capacity > 0
            && self.newer.as_ref().is_some_and(|newer| newer.len() >= self.capacity)
        {
            self.older = self.newer.take();
            self.newer = Some(BTreeMap::new());
        }

        self.newer.get_or_insert_with(BTreeMap::new).insert(destination, entry);
    }

    pub(super) fn get(&self, destination: &AddressHash) -> Option<&CachedAnnounceSource> {
        self.newer
            .as_ref()
            .and_then(|newer| newer.get(destination))
            .or_else(|| self.older.as_ref().and_then(|older| older.get(destination)))
    }

    pub(super) fn get_mut(
        &mut self,
        destination: &AddressHash,
    ) -> Option<&mut CachedAnnounceSource> {
        if let Some(entry) = self.newer.as_mut().and_then(|newer| newer.get_mut(destination)) {
            return Some(entry);
        }
        self.older.as_mut().and_then(|older| older.get_mut(destination))
    }

    #[cfg(test)]
    pub(super) fn generations(&self) -> usize {
        usize::from(self.newer.is_some()) + usize::from(self.older.is_some())
    }

    #[cfg(test)]
    pub(super) fn keys(&self) -> impl Iterator<Item = &AddressHash> {
        self.newer.iter().chain(self.older.iter()).flat_map(BTreeMap::keys)
    }

    pub(crate) fn len(&self) -> usize {
        let newer_len = self.newer.as_ref().map(|m| m.len()).unwrap_or(0);
        let older_len = self.older.as_ref().map(|m| m.len()).unwrap_or(0);
        newer_len + older_len
    }

    /// Estimated bytes (issue #709): B-tree entries plus, for entries not yet
    /// written to disk, the shared packet and its payload length.
    pub(super) fn estimated_bytes(&self) -> usize {
        use crate::transport::table_occupancy::memory_estimate::btree_bytes;
        let packets: usize = self
            .newer
            .iter()
            .chain(self.older.iter())
            .flat_map(BTreeMap::values)
            .map(|entry| match entry {
                // Arc header (strong + weak counts) plus the packet itself.
                CachedAnnounceSource::Memory(packet) => {
                    2 * std::mem::size_of::<usize>()
                        + std::mem::size_of::<Packet>()
                        + packet.data.len()
                }
                CachedAnnounceSource::Disk(_) => 0,
            })
            .sum();
        btree_bytes::<AddressHash, CachedAnnounceSource>(self.len()) + packets
    }

    fn evict_one(&mut self) {
        if let Some(ref mut older) = self.older {
            if let Some(first_key) = older.keys().next().cloned() {
                older.remove(&first_key);
                if older.is_empty() {
                    self.older = None;
                }
                return;
            }
        }

        if let Some(ref mut newer) = self.newer {
            if let Some(first_key) = newer.keys().next().cloned() {
                newer.remove(&first_key);
            }
        }
    }
}

/// Read the announces that queued path responses need, without holding the
/// handler lock across file I/O, then schedule those responses.
pub(crate) async fn load_disk_path_responses(
    handler: &tokio::sync::Mutex<crate::transport::TransportHandler>,
) {
    let (pending, root) = {
        let mut guard = handler.lock().await;
        if guard.announce_table.disk_responses.is_empty() {
            return;
        }
        let handler = &mut *guard;
        let mut pending = handler.announce_table.take_disk_responses(DISK_PATH_RESPONSES_PER_TICK);
        for (destination, response) in &mut pending {
            response.packet_hash =
                live_file_hash(&handler.path_table, destination, response.packet_hash);
        }
        (pending, handler.announce_table.storage_root().map(Path::to_path_buf))
    };
    let mut loaded = Vec::with_capacity(pending.len());
    for (destination, response) in pending {
        let source = CachedAnnounceSource::Disk(response.packet_hash);
        if let Some(packet) = source.load(root.as_deref(), &destination).await {
            loaded.push((destination, response, packet));
        }
    }
    let mut handler = handler.lock().await;
    for (destination, response, packet) in loaded {
        handler.announce_table.add_loaded_response(destination, response, packet);
    }
}
