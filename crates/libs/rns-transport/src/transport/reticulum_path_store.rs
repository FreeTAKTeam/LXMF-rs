use super::*;
use crate::transport::reticulum_announce_cache::{
    CacheWriteOutcome, CachedAnnounce, CachedAnnounceRestore, ReticulumAnnounceCache,
};
mod announce_files;
mod cleanup;
#[path = "python_snapshot_codec.rs"]
pub(super) mod python_snapshot_codec;
mod snapshot;
mod state;
use cleanup::clean_announce_cache_batch_for_fingerprints;
pub use cleanup::AnnounceCacheCleanupReport;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub(super) struct PathTablePersistence {
    save_gate: tokio::sync::Semaphore,
    state: tokio::sync::Mutex<Option<AnnounceCacheState>>,
}

#[derive(Default)]
struct AnnounceCacheState {
    storage_root: Option<PathBuf>,
    files: HashMap<Hash, [u8; 32]>,
    persisted_snapshot_matches_files: bool,
    cleanup_scan: Option<tokio::fs::ReadDir>,
}

/// What one path-table save did. Issue 663 needs the examined/skipped/written
/// split to show that unchanged snapshots no longer touch every cache file.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PathTableSaveReport {
    pub kept_entries: usize,
    pub tunnel_paths: usize,
    pub records_examined: usize,
    pub skipped_known: usize,
    pub verified_unchanged: usize,
    pub written: usize,
    pub full_verification: bool,
    pub cleanup_examined: usize,
    pub cleanup_removed: usize,
    pub cleanup_bytes_removed: u64,
    pub cleanup_scan_complete: bool,
    pub cleanup_duration_ns: u64,
    pub duration_ns: u64,
    pub fingerprint_map_len: usize,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReticulumPathTableRestoreReport {
    pub restored_active_paths: usize,
    pub restored_identities: Vec<RestoredReticulumPathIdentity>,
    pub skipped: ReticulumPathTableRestoreSkipped,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReticulumPathTableRestoreSkipped {
    pub active_unmapped_interface: usize,
    pub active_expired: usize,
    pub active_missing_cached_announce: usize,
    pub active_invalid_cached_announce: usize,
    pub active_mismatched_cached_announce: usize,
    pub active_identity_conflict: usize,
    pub active_blackholed_identity: usize,
    pub tunnel_duplicate_packet_hash: usize,
    pub tunnel_expired: usize,
    pub tunnel_missing_cached_announce: usize,
    pub tunnel_invalid_cached_announce: usize,
    pub tunnel_mismatched_cached_announce: usize,
    pub tunnel_identity_conflict: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestoredReticulumPathIdentity {
    pub destination: AddressHash,
    pub public_key: [u8; crate::identity::PUBLIC_KEY_LENGTH],
    pub verifying_key: [u8; crate::identity::PUBLIC_KEY_LENGTH],
}

impl Transport {
    pub async fn save_reticulum_path_table<P: AsRef<Path>>(
        &self,
        storage_path: P,
    ) -> io::Result<usize> {
        Ok(self.save_reticulum_path_table_report(storage_path).await?.kept_entries)
    }

    pub async fn save_reticulum_path_table_report<P: AsRef<Path>>(
        &self,
        storage_path: P,
    ) -> io::Result<PathTableSaveReport> {
        let save_started = Instant::now();
        let _save_permit = self
            .path_table_persistence
            .save_gate
            .acquire()
            .await
            .map_err(|_| io::Error::other("Reticulum path-table persistence gate closed"))?;
        if self.handler.lock().await.config.connected_to_shared_instance {
            return Ok(PathTableSaveReport::default());
        }

        let storage_path = storage_path.as_ref().to_path_buf();
        // Errors before the final state restore discard this cache; the next save verifies disk.
        let mut cache_state =
            self.path_table_persistence.state.lock().await.take().unwrap_or_default();
        if cache_state.storage_root.as_ref() != Some(&storage_path) {
            cache_state = AnnounceCacheState {
                storage_root: Some(storage_path.clone()),
                ..AnnounceCacheState::default()
            };
        }
        let now = std::time::Instant::now();
        let now_unix_secs = now_unix_secs();
        let (snapshot::Snapshot { kept_entries, tunnel_entries, packets, .. }, source_root) = {
            let handler = self.handler.lock().await;
            let iface_manager = self.iface_manager.lock().await;
            let source_root = handler.announce_table.storage_root().map(Path::to_path_buf);
            let snapshot = snapshot::capture(
                &handler.path_table,
                &handler.tunnel_table,
                &handler.announce_table,
                now,
                now_unix_secs,
                |iface| (iface_manager.mode(iface), iface_manager.full_hash(iface)),
            )?;
            (snapshot, source_root)
        };

        let payload = PathTable::encode_python_entries(&kept_entries)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "encode path table"))?;
        let tunnel_payload = TunnelTable::encode_python_entries(&tunnel_entries)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "encode tunnel table"))?;

        let kept_count = kept_entries.len();
        let tunnel_paths = tunnel_entries.iter().map(|entry| entry.paths.len()).sum();
        // Only the encoded bytes and shared packet references are needed below.
        drop(kept_entries);
        drop(tunnel_entries);

        tokio::fs::create_dir_all(&storage_path).await?;
        let announce_cache = ReticulumAnnounceCache::new(&storage_path);
        let verify_existing = cache_state.files.is_empty();
        cache_state.persisted_snapshot_matches_files = false;
        cache_state.retain_current_files(packets.iter().map(|(packet_hash, _, _)| *packet_hash));
        let mut report = PathTableSaveReport {
            kept_entries: kept_count,
            tunnel_paths,
            records_examined: packets.len(),
            full_verification: verify_existing,
            ..PathTableSaveReport::default()
        };
        let mut persisted = Vec::new();
        let result = async {
            announce_cache.ensure_dir().await?;
            for reference in packets {
                persisted.extend(
                    announce_files::write_reference(
                        &announce_cache,
                        source_root.as_deref(),
                        &mut cache_state,
                        &mut report,
                        verify_existing,
                        reference,
                    )
                    .await?,
                );
            }

            tokio::fs::write(storage_path.join("destination_table"), payload).await?;
            tokio::fs::write(storage_path.join("tunnels"), tunnel_payload).await?;
            cache_state.persisted_snapshot_matches_files = true;
            // The retain pass removed extras; the successful loop inserted every current
            // hash. Map keys now equal the snapshot reference union, including
            // duplicate active/tunnel references with differing interfaces.
            let cleanup = clean_announce_cache_batch_for_fingerprints(
                &storage_path,
                &cache_state.files,
                &mut cache_state.cleanup_scan,
            )
            .await
            .map_err(|error| {
                io::Error::new(error.kind(), format!("failed to clean announce cache: {error}"))
            })?;
            report.cleanup_examined = cleanup.examined;
            report.cleanup_removed = cleanup.removed;
            report.cleanup_bytes_removed = cleanup.bytes_removed;
            report.cleanup_scan_complete = cleanup.scan_complete;
            report.cleanup_duration_ns = cleanup.duration_ns;
            Ok::<(), io::Error>(())
        }
        .await;
        report.fingerprint_map_len = cache_state.files.len();
        report.duration_ns = save_started.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
        *self.path_table_persistence.state.lock().await = Some(cache_state);
        result?;
        // Every written packet is on disk now; keep only its hash in memory.
        self.handler.lock().await.announce_table.release_persisted(&storage_path, persisted);
        Ok(report)
    }

    pub async fn restore_reticulum_path_table<P: AsRef<Path>>(
        &self,
        storage_path: P,
    ) -> io::Result<usize> {
        Ok(self.restore_reticulum_path_table_report(storage_path).await?.restored_active_paths)
    }

    pub async fn restore_reticulum_path_table_report<P: AsRef<Path>>(
        &self,
        storage_path: P,
    ) -> io::Result<ReticulumPathTableRestoreReport> {
        let storage_path = storage_path.as_ref().to_path_buf();
        // Judge cached stamps as live ones are, so a valid stamp's Link cost
        // is restored.
        let required_stamp_cost = {
            let mut handler = self.handler.lock().await;
            if handler.config.connected_to_shared_instance {
                return Ok(ReticulumPathTableRestoreReport::default());
            }
            if !handler.announce_table.bind_storage_root(&storage_path) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "announce cache is already bound to another storage path",
                ));
            }
            handler.config.announce_stamps.policy.required
        };
        let _save_permit = self
            .path_table_persistence
            .save_gate
            .acquire()
            .await
            .map_err(|_| io::Error::other("Reticulum path-table persistence gate closed"))?;
        let mut cache_state = AnnounceCacheState {
            storage_root: Some(storage_path.clone()),
            ..AnnounceCacheState::default()
        };
        let path = storage_path.join("destination_table");
        let announce_cache = ReticulumAnnounceCache::new(&storage_path);
        let now = std::time::Instant::now();
        let now_unix_secs = now_unix_secs();

        let mut report = ReticulumPathTableRestoreReport::default();

        let path_entries = match tokio::fs::read(&path).await {
            Ok(payload) => PathTable::decode_python_entries(&payload)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "decode path table"))?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(err),
        };

        let mut mapped_entries = Vec::new();
        {
            let iface_manager = self.iface_manager.lock().await;
            for mut entry in path_entries {
                let Some(iface) = iface_manager.address_for_full_hash(&entry.interface_hash) else {
                    report.skipped.active_unmapped_interface += 1;
                    continue;
                };
                entry.iface = iface;
                mapped_entries.push(entry);
            }
        }

        let mut path_candidates = Vec::new();
        for entry in mapped_entries {
            if python_path_entry_expired(&entry, now_unix_secs) {
                report.skipped.active_expired += 1;
                continue;
            }
            match announce_cache.restore_classified(entry.packet_hash, required_stamp_cost).await? {
                CachedAnnounceRestore::Restored(cached) => {
                    if cached.packet.destination != entry.destination
                        || cached.destination.desc.address_hash != entry.destination
                    {
                        report.skipped.active_mismatched_cached_announce += 1;
                    } else {
                        // The packet stays on disk; keep only what restore needs.
                        let CachedAnnounce { destination, fingerprint, link_cost, .. } = *cached;
                        path_candidates.push(PathRestoreCandidate {
                            entry,
                            destination,
                            fingerprint,
                            link_cost,
                        });
                    }
                }
                CachedAnnounceRestore::Missing => {
                    report.skipped.active_missing_cached_announce += 1;
                }
                CachedAnnounceRestore::Invalid => {
                    report.skipped.active_invalid_cached_announce += 1;
                }
            }
        }

        let tunnel_path = storage_path.join("tunnels");
        let mut tunnels = match tokio::fs::read(&tunnel_path).await {
            Ok(payload) => TunnelTable::decode_python_entries(&payload)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "decode tunnel table"))?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(err),
        };
        for tunnel in &mut tunnels {
            let before = tunnel.paths.len();
            tunnel.paths.retain(|path| !python_tunnel_path_entry_expired(path, now_unix_secs));
            report.skipped.tunnel_expired += before.saturating_sub(tunnel.paths.len());
        }
        tunnels.retain(|entry| !entry.paths.is_empty());

        let mut tunnel_announces = HashMap::new();
        for tunnel in &tunnels {
            for path in &tunnel.paths {
                if tunnel_announces.contains_key(&path.packet_hash) {
                    report.skipped.tunnel_duplicate_packet_hash += 1;
                    continue;
                }
                match announce_cache
                    .restore_classified(path.packet_hash, required_stamp_cost)
                    .await?
                {
                    CachedAnnounceRestore::Restored(cached) => {
                        if cached.packet.destination != path.destination
                            || cached.destination.desc.address_hash != path.destination
                        {
                            report.skipped.tunnel_mismatched_cached_announce += 1;
                            continue;
                        }
                        let CachedAnnounce { destination, fingerprint, link_cost, .. } = *cached;
                        tunnel_announces
                            .insert(path.packet_hash, (destination, fingerprint, link_cost));
                    }
                    CachedAnnounceRestore::Missing => {
                        report.skipped.tunnel_missing_cached_announce += 1;
                    }
                    CachedAnnounceRestore::Invalid => {
                        report.skipped.tunnel_invalid_cached_announce += 1;
                    }
                }
            }
        }

        let mut handler = self.handler.lock().await;

        for candidate in path_candidates {
            let PathRestoreCandidate { entry, destination, fingerprint, link_cost } = candidate;
            if !cached_announce_compatible(&handler, &destination, entry.destination) {
                report.skipped.active_identity_conflict += 1;
                continue;
            }
            if handler.is_identity_blackholed(&destination.identity.address_hash) {
                report.skipped.active_blackholed_identity += 1;
                continue;
            }
            if let Some(fingerprint) = fingerprint {
                cache_state.files.insert(entry.packet_hash, fingerprint);
            }
            let dest_hash = destination.desc.address_hash;
            report.push_identity(&destination);
            handler
                .single_out_destinations
                .entry(dest_hash)
                .or_insert_with(|| Arc::new(Mutex::new(destination)));
            handler.restore_link_cost(dest_hash, link_cost);
            handler.announce_table.add_cached_on_disk(dest_hash, entry.packet_hash);
            handler.path_table.restore_python_entry(entry, now, now_unix_secs);
            report.restored_active_paths += 1;
        }

        let mut valid_tunnel_paths = HashSet::new();
        for (packet_hash, (destination, fingerprint, link_cost)) in tunnel_announces {
            let dest_hash = destination.desc.address_hash;
            if !cached_announce_compatible(&handler, &destination, dest_hash) {
                report.skipped.tunnel_identity_conflict += 1;
                continue;
            }
            if let Some(fingerprint) = fingerprint {
                cache_state.files.insert(packet_hash, fingerprint);
            }
            report.push_identity(&destination);
            handler
                .single_out_destinations
                .entry(dest_hash)
                .or_insert_with(|| Arc::new(Mutex::new(destination)));
            handler.restore_link_cost(dest_hash, link_cost);
            handler.announce_table.add_cached_on_disk(dest_hash, packet_hash);
            valid_tunnel_paths.insert((packet_hash, dest_hash));
        }

        for tunnel in &mut tunnels {
            tunnel
                .paths
                .retain(|path| valid_tunnel_paths.contains(&(path.packet_hash, path.destination)));
        }
        tunnels.retain(|entry| !entry.paths.is_empty());
        if !tunnels.is_empty() {
            handler.tunnel_table.restore_python_entries(tunnels, now, now_unix_secs);
        }

        drop(handler);
        // Cleanup waits for a successful save so rejected snapshot references remain protected.
        *self.path_table_persistence.state.lock().await = Some(cache_state);
        Ok(report)
    }
}

impl ReticulumPathTableRestoreReport {
    fn push_identity(&mut self, destination: &SingleOutputDestination) {
        let restored = RestoredReticulumPathIdentity {
            destination: destination.desc.address_hash,
            public_key: *destination.desc.identity.public_key_bytes(),
            verifying_key: *destination.desc.identity.verifying_key_bytes(),
        };
        if !self
            .restored_identities
            .iter()
            .any(|existing| existing.destination == restored.destination)
        {
            self.restored_identities.push(restored);
        }
    }
}

struct PathRestoreCandidate {
    entry: super::path_table::PythonPathEntry,
    destination: SingleOutputDestination,
    fingerprint: Option<[u8; 32]>,
    link_cost: Option<rns_core::stamp::StampCost>,
}

fn cached_announce_compatible(
    handler: &TransportHandler,
    destination: &SingleOutputDestination,
    expected_destination: AddressHash,
) -> bool {
    if destination.desc.address_hash != expected_destination {
        return false;
    }
    if let Some(existing) = handler.single_out_destinations.get(&expected_destination) {
        let Ok(existing) = existing.try_lock() else {
            return false;
        };
        if existing.identity.public_key != destination.identity.public_key
            || existing.identity.verifying_key != destination.identity.verifying_key
        {
            return false;
        }
    }
    true
}

fn now_unix_secs() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

fn python_path_entry_expired(
    entry: &super::path_table::PythonPathEntry,
    now_unix_secs: f64,
) -> bool {
    !entry.expires_secs.is_finite() || entry.expires_secs <= now_unix_secs
}

fn python_tunnel_path_entry_expired(
    entry: &super::tunnels::PythonTunnelPathEntry,
    now_unix_secs: f64,
) -> bool {
    !entry.expires_secs.is_finite() || entry.expires_secs <= now_unix_secs
}

#[cfg(test)]
mod persistence_tests;

#[cfg(test)]
#[path = "snapshot_allocation_tests.rs"]
pub(in crate::transport) mod snapshot_allocation_tests;

#[cfg(test)]
mod lifetime_tests;
