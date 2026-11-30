//! Writes one snapshot packet reference into `cache/announces` (issue #780).
use super::snapshot::PacketReference;
use super::*;
use crate::transport::announce_table::CachedAnnounceSource;
use crate::transport::reticulum_announce_cache::CachedAnnouncePacketRestore;

/// The in-memory packet a save wrote and the hash it wrote it under. The
/// caller releases these from the announce table only after the save succeeds.
pub(super) type Persisted = (Arc<Packet>, Hash);

pub(super) async fn write_reference(
    target: &ReticulumAnnounceCache,
    source_root: Option<&Path>,
    state: &mut AnnounceCacheState,
    report: &mut PathTableSaveReport,
    verify_existing: bool,
    (packet_hash, iface, source): PacketReference,
) -> io::Result<Option<Persisted>> {
    let previous = state.files.get(&packet_hash).copied();
    let (packet, persisted) = match source {
        CachedAnnounceSource::Memory(packet) => (Arc::clone(&packet), Some(packet)),
        // A disk entry's packet never changes, so a file this state knows is current.
        CachedAnnounceSource::Disk(_) if previous.is_some() && !verify_existing => {
            report.skipped_known += 1;
            return Ok(None);
        }
        CachedAnnounceSource::Disk(stored_hash) => {
            let Some(root) = source_root else {
                return Err(io::Error::other("disk announce entry has no storage root"));
            };
            // The row's own file first (what Python keeps), then the entry's.
            let source = ReticulumAnnounceCache::new(root);
            let mut found = None;
            for hash in [packet_hash, stored_hash] {
                if let CachedAnnouncePacketRestore::Restored(packet, _) =
                    source.read_announce(hash).await?
                {
                    found = Some(packet);
                    break;
                }
            }
            let Some(packet) = found else {
                // Restore will count this row as missing; nothing else holds the packet.
                log::warn!(
                    "cached announce {stored_hash} is missing or invalid; route {packet_hash} cannot be checkpointed"
                );
                return Ok(None);
            };
            (Arc::new(packet), None)
        }
    };
    let (fingerprint, outcome) = target
        .write_with_fingerprint(packet_hash, iface, packet.as_ref(), previous, verify_existing)
        .await?;
    match outcome {
        CacheWriteOutcome::SkippedKnownBytes => report.skipped_known += 1,
        CacheWriteOutcome::VerifiedUnchanged => report.verified_unchanged += 1,
        CacheWriteOutcome::Written => report.written += 1,
    }
    state.files.insert(packet_hash, fingerprint);
    Ok(persisted.map(|packet| (packet, packet_hash)))
}
