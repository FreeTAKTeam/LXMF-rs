//! Issue #780: a cached announce lives on disk once a path-table save has
//! written it; memory keeps only its packet hash (Python `Transport.cache`).
use super::*;

const IDENTITY: &str = "announce-cache-on-disk";

fn transport_node() -> Transport {
    let identity = PrivateIdentity::new_from_name(IDENTITY);
    let mut config = TransportConfig::new(IDENTITY, &identity, true);
    config.set_transport_enabled(true);
    Transport::new(config)
}

/// A path response is cached directly rather than queued for rebroadcast.
async fn learn_cached_announce(transport: &Transport, iface: AddressHash) -> Packet {
    let announce = learn_cached_announce_any(transport, iface).await;
    assert_eq!(transport.get_handler().lock().await.announce_table.tier_sizes(), (0, 1));
    announce
}

async fn learn_cached_announce_any(transport: &Transport, iface: AddressHash) -> Packet {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut destination =
        SingleInputDestination::new(identity, DestinationName::new("lxmf", "on-disk"));
    let mut announce = destination.announce(OsRng, None).expect("announce");
    announce.context = PacketContext::PathResponse;
    announce.header.hops = 2;
    handle_announce(&announce, transport.get_handler().lock().await, iface, IfaceSource::None)
        .await;
    announce
}

fn in_memory(transport: &Transport, destination: &AddressHash) -> Option<bool> {
    let handler = transport.get_handler();
    let handler = handler.try_lock().expect("idle handler");
    let source = handler.announce_table.shared_cached_packet_for_destination(destination)?;
    Some(matches!(source, super::announce_table::CachedAnnounceSource::Memory(_)))
}

/// Ask for `destination` on a second interface, let the response worker read the
/// announce back, and return the scheduled response.
async fn answered_path_request(transport: &Transport, destination: AddressHash) -> Option<Packet> {
    let handler = transport.get_handler();
    let requester = *transport.iface_manager().lock().await.new_channel(16).address();
    {
        let mut guard = handler.lock().await;
        let request = guard
            .path_requests
            .generate(&destination, Some(vec![0x78; crate::hash::ADDRESS_HASH_SIZE]));
        handle_path_request(&request, &mut guard, requester).await;
    }
    let response = scheduled_path_response(&handler, &destination).await?;
    assert_eq!(response.response_to_iface, Some(requester));
    assert_eq!(response.packet.context, PacketContext::PathResponse);
    Some((*response.packet).clone())
}

#[tokio::test]
async fn persisted_announce_answers_path_requests_from_disk() {
    let storage = tempfile::tempdir().expect("storage");
    let transport = transport_node();
    let iface = *transport.iface_manager().lock().await.new_channel(16).address();
    let announce = learn_cached_announce(&transport, iface).await;
    let destination = announce.destination;

    transport.save_reticulum_path_table(storage.path()).await.expect("save");
    assert_eq!(in_memory(&transport, &destination), Some(false), "saved packet left memory");

    let response = answered_path_request(&transport, destination).await.expect("disk response");
    assert_eq!(response.data.as_slice(), announce.data.as_slice());
    let cached = transport.cached_announce(&destination).await.expect("public reader");
    assert_eq!(cached.data.as_slice(), announce.data.as_slice());
}

#[tokio::test]
async fn unsaved_announce_answers_from_memory_and_is_persisted_by_the_next_save() {
    let storage = tempfile::tempdir().expect("storage");
    let transport = transport_node();
    let iface = *transport.iface_manager().lock().await.new_channel(16).address();
    let announce = learn_cached_announce(&transport, iface).await;
    let destination = announce.destination;
    assert_eq!(in_memory(&transport, &destination), Some(true));

    let handler = transport.get_handler();
    {
        let mut guard = handler.lock().await;
        let request = guard
            .path_requests
            .generate(&destination, Some(vec![0x79; crate::hash::ADDRESS_HASH_SIZE]));
        handle_path_request(&request, &mut guard, iface).await;
        assert!(
            guard.announce_table.pending_response_for_destination(&destination).is_some(),
            "an unsaved announce answers without any disk read"
        );
    }

    let report = transport.save_reticulum_path_table_report(storage.path()).await.expect("save");
    assert_eq!(report.written, 1);
    assert!(cached_announce_path(storage.path(), &announce.hash()).exists());
    assert_eq!(in_memory(&transport, &destination), Some(false));
}

#[tokio::test]
async fn hash_only_routes_survive_save_and_restore_cycles() {
    let first_dir = tempfile::tempdir().expect("first storage");
    let second_dir = tempfile::tempdir().expect("second storage");
    let transport = transport_node();
    let iface = *transport.iface_manager().lock().await.new_channel(16).address();
    let announce = learn_cached_announce(&transport, iface).await;
    let destination = announce.destination;
    let hops = transport.hops_to(&destination).await;
    assert_eq!(transport.save_reticulum_path_table(first_dir.path()).await.expect("save"), 1);

    let restored = transport_node();
    assert_eq!(*restored.iface_manager().lock().await.new_channel(16).address(), iface);
    assert_eq!(restored.restore_reticulum_path_table(first_dir.path()).await.expect("restore"), 1);
    assert_eq!(in_memory(&restored, &destination), Some(false), "restore keeps packets on disk");
    assert_eq!(restored.get_handler().lock().await.announce_table.tier_sizes(), (0, 1));
    assert!(restored.has_path(&destination).await);
    assert_eq!(restored.hops_to(&destination).await, hops);

    let same = restored.save_reticulum_path_table_report(first_dir.path()).await.expect("resave");
    assert_eq!((same.kept_entries, same.skipped_known, same.written), (1, 1, 0));
    // A hash-only entry is copied from its own cache into a new storage root.
    let moved = restored.save_reticulum_path_table_report(second_dir.path()).await.expect("move");
    assert_eq!((moved.kept_entries, moved.written), (1, 1));

    for dir in [&first_dir, &second_dir] {
        let again = transport_node();
        assert_eq!(*again.iface_manager().lock().await.new_channel(16).address(), iface);
        assert_eq!(again.restore_reticulum_path_table(dir.path()).await.expect("restore"), 1);
        assert_eq!(again.hops_to(&destination).await, hops);
        let response = answered_path_request(&again, destination).await.expect("response");
        assert_eq!(response.data.as_slice(), announce.data.as_slice());
    }
}

#[tokio::test]
/// Cleanup keeps path-row files, not hash-only entries as such: the entry
/// here answers from the aged row file that cleanup must not remove.
async fn cleanup_keeps_the_row_file_a_hash_only_entry_answers_from() {
    let storage = tempfile::tempdir().expect("storage");
    let transport = transport_node();
    let iface = *transport.iface_manager().lock().await.new_channel(16).address();
    let announce = learn_cached_announce(&transport, iface).await;
    let destination = announce.destination;
    transport.save_reticulum_path_table(storage.path()).await.expect("save");
    assert_eq!(in_memory(&transport, &destination), Some(false));

    let referenced = cached_announce_path(storage.path(), &announce.hash());
    let file = std::fs::File::options().write(true).open(&referenced).expect("cached file");
    file.set_times(
        std::fs::FileTimes::new()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1)),
    )
    .expect("age referenced file past the cleanup grace");
    let orphan = stale_unreferenced_announce(storage.path());
    loop {
        let report = transport
            .clean_reticulum_announce_cache_batch(storage.path())
            .await
            .expect("cleanup")
            .expect("cleanup is not gated after a successful save");
        if report.scan_complete {
            break;
        }
    }

    assert!(!orphan.exists(), "control: an unreferenced aged file is removed");
    assert!(referenced.exists(), "the only copy of a live announce must stay");
    let response = answered_path_request(&transport, destination).await.expect("response");
    assert_eq!(response.data.as_slice(), announce.data.as_slice());
}

fn age_to_epoch(path: &std::path::Path) {
    let file = std::fs::File::options().write(true).open(path).expect("cached file");
    file.set_times(
        std::fs::FileTimes::new()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1)),
    )
    .expect("age file past the cleanup grace");
}

/// Python answers from the file named by the live path row
/// (`path_table[dst][IDX_PT_PACKET]`), and cleanup keeps row hashes. A
/// hash-only entry that names another file (here: an expired tunnel path's)
/// must not swallow requests once that file is cleaned.
#[tokio::test]
async fn path_request_reads_the_live_row_file_after_an_expired_tunnel_file_is_cleaned() {
    use crate::transport::tunnels::{PythonTunnelEntry, PythonTunnelPathEntry};

    let storage = tempfile::tempdir().expect("storage");
    let transport = transport_node();
    let iface = *transport.iface_manager().lock().await.new_channel(16).address();
    let announce = learn_cached_announce(&transport, iface).await;
    let destination = announce.destination;
    let tunnel_hash = Hash::new([0x33; crate::hash::HASH_SIZE]);
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs_f64();
    let tunnel = PythonTunnelEntry {
        tunnel_id: Hash::new([0x44; crate::hash::HASH_SIZE]),
        interface_hash: None,
        expires_secs: unix + 3600.0,
        paths: vec![PythonTunnelPathEntry {
            destination,
            timestamp_secs: unix,
            received_from: destination,
            hops: 1,
            expires_secs: unix + 3600.0,
            random_blobs: vec![],
            interface_hash: None,
            packet_hash: tunnel_hash,
        }],
    };
    transport.get_handler().lock().await.tunnel_table.restore_python_entries(
        vec![tunnel],
        std::time::Instant::now(),
        unix,
    );
    transport.save_reticulum_path_table(storage.path()).await.expect("save active + tunnel");

    let restored = transport_node();
    assert_eq!(*restored.iface_manager().lock().await.new_channel(16).address(), iface);
    assert_eq!(restored.restore_reticulum_path_table(storage.path()).await.expect("restore"), 1);
    // The tunnel expires; only the active row references a file now.
    restored.get_handler().lock().await.tunnel_table = super::tunnels::TunnelTable::new();
    let tunnel_file = cached_announce_path(storage.path(), &tunnel_hash);
    age_to_epoch(&tunnel_file);
    restored.save_reticulum_path_table(storage.path()).await.expect("save after expiry");
    assert!(!tunnel_file.exists(), "control: the unreferenced tunnel file was cleaned");

    let response = answered_path_request(&restored, destination).await.expect("live row answers");
    assert_eq!(response.data.as_slice(), announce.data.as_slice());
    let cached = restored.cached_announce(&destination).await.expect("public reader");
    assert_eq!(cached.data.as_slice(), announce.data.as_slice());
}

/// More pending disk responses than one batch reads: the rest wait, none are lost.
#[tokio::test]
async fn path_request_flood_loads_in_bounded_batches_and_answers_every_request() {
    const REQUESTS: usize = 40;
    let storage = tempfile::tempdir().expect("storage");
    let transport = transport_node();
    let iface = *transport.iface_manager().lock().await.new_channel(16).address();
    let mut destinations = Vec::new();
    for _ in 0..REQUESTS {
        destinations.push(learn_cached_announce_any(&transport, iface).await.destination);
    }
    transport.save_reticulum_path_table(storage.path()).await.expect("save");
    let requester = *transport.iface_manager().lock().await.new_channel(16).address();
    let handler = transport.get_handler();
    // Stop the response worker, which would load the batches by itself.
    handler.lock().await.cancel.cancel();
    tokio::time::sleep(Duration::from_millis(20)).await;
    for (index, destination) in destinations.iter().enumerate() {
        let mut guard = handler.lock().await;
        let tag = vec![index as u8; crate::hash::ADDRESS_HASH_SIZE];
        let request = guard.path_requests.generate(destination, Some(tag));
        handle_path_request(&request, &mut guard, requester).await;
    }
    let answered = |guard: &TransportHandler| {
        destinations
            .iter()
            .filter(|destination| {
                guard.announce_table.pending_response_for_destination(destination).is_some()
            })
            .count()
    };
    super::announce_table::load_disk_path_responses(&handler).await;
    let first = answered(&*handler.lock().await);
    assert!(first > 0 && first < REQUESTS, "one call loads a bounded batch, got {first}");
    super::announce_table::load_disk_path_responses(&handler).await;
    assert_eq!(answered(&*handler.lock().await), REQUESTS, "queued requests are answered later");
}

/// Issue #780 acceptance: after a restart the path table is restored from
/// disk with the same routes (destination, next hop, hops, interface and
/// timing), while every announce stays on disk and still answers.
#[tokio::test]
async fn restart_restores_every_route_unchanged_from_disk_only_announces() {
    let storage = tempfile::tempdir().expect("storage");
    let transport = transport_node();
    let first_iface = *transport.iface_manager().lock().await.new_channel(16).address();
    let second_iface = *transport.iface_manager().lock().await.new_channel(16).address();
    let mut announces = Vec::new();
    for iface in [first_iface, second_iface] {
        announces.push(learn_cached_announce_any(&transport, iface).await);
    }
    // One route learned through a transport node: its next hop is not the
    // destination itself, so a restore that rebuilt rows from the announce
    // alone would differ.
    let relay = AddressHash::new([0x6e; 16]);
    let mut destination = SingleInputDestination::new(
        PrivateIdentity::new_from_rand(OsRng),
        DestinationName::new("lxmf", "on-disk"),
    );
    let mut relayed = destination.announce(OsRng, None).expect("announce");
    relayed.context = PacketContext::PathResponse;
    relayed.header.header_type = crate::packet::HeaderType::Type2;
    relayed.transport = Some(relay);
    relayed.header.hops = 4;
    handle_announce(
        &relayed,
        transport.get_handler().lock().await,
        second_iface,
        IfaceSource::None,
    )
    .await;
    announces.push(relayed);
    let sorted = |mut rows: Vec<crate::transport::TransportPathTableEntry>| {
        rows.sort_by_key(|row| row.destination);
        rows
    };
    let before = sorted(transport.path_table(None).await.expect("path table"));
    assert_eq!(before.len(), announces.len());
    assert_eq!(
        transport.save_reticulum_path_table(storage.path()).await.expect("save"),
        announces.len()
    );

    let restarted = transport_node();
    for iface in [first_iface, second_iface] {
        assert_eq!(*restarted.iface_manager().lock().await.new_channel(16).address(), iface);
    }
    let restored = restarted.restore_reticulum_path_table(storage.path()).await.expect("restore");
    assert_eq!(restored, announces.len());
    let after = sorted(restarted.path_table(None).await.expect("restored path table"));
    assert_eq!(after.len(), before.len());
    for (old, new) in before.iter().zip(&after) {
        assert_eq!(
            (new.destination, new.next_hop, new.hops, new.interface, new.interface_hash),
            (old.destination, old.next_hop, old.hops, old.interface, old.interface_hash),
            "restored route differs"
        );
        // Snapshot timestamps are float seconds; allow for the save/restore gap.
        assert!((new.timestamp_secs - old.timestamp_secs).abs() < 2.0, "timestamp drifted");
        assert!((new.expires_secs - old.expires_secs).abs() < 2.0, "expiry drifted");
    }
    assert!(after.iter().any(|row| row.next_hop == relay && row.hops == 4));
    for announce in &announces {
        assert_eq!(in_memory(&restarted, &announce.destination), Some(false));
        let response =
            answered_path_request(&restarted, announce.destination).await.expect("response");
        assert_eq!(response.data.as_slice(), announce.data.as_slice());
    }
}
