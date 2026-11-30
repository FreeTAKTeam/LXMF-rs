use super::*;
use crate::packet::{PacketContext, PacketDataBuffer};

/// Typical announce payload: 64-byte key, name hash, random hash, signature
/// and a short display name.
const ANNOUNCE_PAYLOAD_BYTES: usize = 180;

fn destination(index: usize) -> AddressHash {
    let mut raw = [0; 16];
    raw[..8].copy_from_slice(&(index as u64).to_be_bytes());
    AddressHash::new(raw)
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "issue 780 heap probe; run alone with --ignored --exact --nocapture"]
fn issue_780_cached_announce_heap_per_destination() {
    use crate::transport::reticulum_path_store::snapshot_allocation_tests::ALLOCATOR;
    const ROUTES: usize = 100_000;
    let received_from = AddressHash::new([0xa5; 16]);
    let payload = vec![0x5a; ANNOUNCE_PAYLOAD_BYTES];
    let mut table = AnnounceTable::new(ROUTES, 1);
    let before = ALLOCATOR.allocated();
    for index in 0..ROUTES {
        let destination = destination(index);
        let packet = Packet {
            destination,
            data: PacketDataBuffer::new_from_slice(&payload),
            ..Packet::default()
        };
        table.add_cached(&packet, destination, received_from);
    }
    let in_memory = ALLOCATOR.allocated().saturating_sub(before) / ROUTES;
    let persisted =
        (0..ROUTES).map(|index| written(&table, &destination(index))).collect::<Vec<_>>();
    assert_eq!(table.release_persisted(std::path::Path::new("/storage"), persisted), ROUTES);
    let on_disk = ALLOCATOR.allocated().saturating_sub(before) / ROUTES;
    println!(
        "issue_780 routes={ROUTES} payload={ANNOUNCE_PAYLOAD_BYTES} \
         in_memory_heap_per_destination={in_memory} on_disk_heap_per_destination={on_disk}"
    );
    assert!(on_disk * 4 < in_memory, "a hash-only entry must not keep the packet");
}

fn packet_for(destination: AddressHash, byte: u8) -> Packet {
    Packet { destination, data: PacketDataBuffer::new_from_slice(&[byte; 8]), ..Packet::default() }
}

fn written(table: &AnnounceTable, destination: &AddressHash) -> (Arc<Packet>, Hash) {
    let packet = table
        .shared_cached_packet_for_destination(destination)
        .and_then(|source| source.memory().cloned())
        .expect("in-memory cached packet");
    let hash = packet.hash();
    (packet, hash)
}

#[test]
fn release_keeps_packets_replaced_or_queued_since_the_save_captured_them() {
    let root = std::path::Path::new("/storage");
    let mut table = AnnounceTable::new(16, 1);
    let from = AddressHash::new([0x42; 16]);
    let (kept, replaced, queued) = (destination(1), destination(2), destination(3));
    table.add_cached(&packet_for(kept, 1), kept, from);
    table.add_cached(&packet_for(replaced, 2), replaced, from);
    table.add(&packet_for(queued, 3), queued, from);
    let captured = [written(&table, &kept), written(&table, &replaced), written(&table, &queued)];
    table.add_cached(&packet_for(replaced, 4), replaced, from);

    assert_eq!(table.release_persisted(root, captured), 1);
    let disk_hash = packet_for(kept, 1).hash();
    assert!(matches!(
        table.shared_cached_packet_for_destination(&kept),
        Some(CachedAnnounceSource::Disk(hash)) if hash == disk_hash
    ));
    assert_eq!(
        table.cached_packet_for_destination(&replaced).expect("newer packet").data.as_slice(),
        &[4; 8]
    );
    assert!(
        table.cached_packet_for_destination(&queued).is_some(),
        "queued entries keep their packet"
    );
    assert_eq!(table.storage_root(), Some(root));
    assert_eq!(
        table.release_persisted(std::path::Path::new("/other"), [written(&table, &replaced)]),
        0,
        "disk entries never point at two storage roots"
    );
}

#[test]
fn disk_entry_path_response_waits_for_its_packet_to_be_read_back() {
    let mut table = AnnounceTable::new(16, 1);
    let target = destination(7);
    let to_iface = AddressHash::new([0x24; 16]);
    let packet = packet_for(target, 7);
    table.add_cached_on_disk(target, packet.hash());

    assert!(table.has_cached_packet_for_destination(&target));
    assert!(table.add_response(target, to_iface, 3), "a disk entry still answers");
    assert!(table.pending_response_for_destination(&target).is_none());
    let pending = table.take_disk_responses(usize::MAX);
    assert_eq!(pending.len(), 1);
    assert!(table.take_disk_responses(usize::MAX).is_empty());
    let (destination, response) = pending[0];
    assert_eq!(response.packet_hash, packet.hash());

    table.add_loaded_response(destination, response, packet.clone());
    let scheduled = table.pending_response_for_destination(&target).expect("loaded response");
    assert_eq!(scheduled.packet.context, PacketContext::PathResponse);
    assert_eq!(scheduled.packet.data.as_slice(), packet.data.as_slice());
    assert_eq!(scheduled.response_to_iface, Some(to_iface));
    assert_eq!(scheduled.hops, 3);
    assert_eq!(scheduled.retries, 1, "path responses are sent once");
}

#[test]
fn loaded_disk_response_never_replaces_a_newer_queued_response() {
    let mut table = AnnounceTable::new(16, 1);
    let target = destination(8);
    let to_iface = AddressHash::new([0x24; 16]);
    let on_disk = packet_for(target, 1);
    table.add_cached_on_disk(target, on_disk.hash());
    assert!(table.add_response(target, to_iface, 2));
    let (_, response) = table.take_disk_responses(usize::MAX)[0];

    // A newer announce arrives and answers from memory while the file is read.
    table.add_cached(&packet_for(target, 9), target, to_iface);
    assert!(table.add_response(target, to_iface, 2));
    table.add_loaded_response(target, response, on_disk);
    let scheduled = table.pending_response_for_destination(&target).expect("response");
    assert_eq!(scheduled.packet.data.as_slice(), &[9; 8]);
}

#[test]
fn restoring_a_second_disk_hash_keeps_the_first() {
    let mut table = AnnounceTable::new(16, 1);
    let target = destination(9);
    let (active, tunnel) = (packet_for(target, 1).hash(), packet_for(target, 2).hash());
    table.add_cached_on_disk(target, active);
    table.add_cached_on_disk(target, tunnel);
    assert!(matches!(
        table.shared_cached_packet_for_destination(&target),
        Some(CachedAnnounceSource::Disk(hash)) if hash == active
    ));
}

#[test]
fn disk_responses_are_taken_in_bounded_batches() {
    let mut table = AnnounceTable::new(16, 1);
    for index in 0..5 {
        let target = destination(index);
        table.add_cached_on_disk(target, packet_for(target, 1).hash());
        assert!(table.add_response(target, AddressHash::new([0x24; 16]), 1));
    }
    assert_eq!(table.take_disk_responses(3).len(), 3);
    assert_eq!(table.take_disk_responses(3).len(), 2);
    assert!(table.take_disk_responses(3).is_empty());
}
