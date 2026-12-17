fn memory_handle(table: &AnnounceTable, destination: &AddressHash) -> Arc<Packet> {
    match table.shared_cached_packet_for_destination(destination) {
        Some(CachedAnnounceSource::Memory(packet)) => packet,
        _ => panic!("expected an in-memory cached packet"),
    }
}

#[test]
fn persistence_packet_handles_share_payload_without_changing_path_response_context() {
    let mut table = AnnounceTable::new(2, 1);
    let destination = AddressHash::new([0x31; 16]);
    let received_from = AddressHash::new([0x42; 16]);
    let packet = Packet {
        destination,
        context: PacketContext::None,
        data: PacketDataBuffer::new_from_slice(b"cached payload"),
        ..Packet::default()
    };
    table.add_cached(&packet, destination, received_from);

    let first = memory_handle(&table, &destination);
    let second = memory_handle(&table, &destination);
    assert!(Arc::ptr_eq(&first, &second), "snapshot handles must share the owned packet");
    assert_eq!(Arc::strong_count(&first), 3, "table plus two snapshot handles");

    assert!(table.add_response(destination, received_from, 1));
    assert_eq!(first.context, PacketContext::None, "response mutation must not alter the cache");
    assert_eq!(
        table.pending_response_for_destination(&destination).expect("path response").packet.context,
        PacketContext::PathResponse
    );
}

#[test]
fn cache_byte_estimate_counts_memory_packets_but_not_disk_entries() {
    let mut table = AnnounceTable::new(8, 1);
    assert_eq!(table.cache_estimated_bytes(), 0);
    let received_from = AddressHash::new([0x42; 16]);
    let memory = AddressHash::new([0x31; 16]);
    let packet = Packet {
        destination: memory,
        data: PacketDataBuffer::new_from_slice(&[0x5a; 200]),
        ..Packet::default()
    };
    table.add_cached(&packet, memory, received_from);
    let one_memory = table.cache_estimated_bytes();
    assert!(one_memory >= std::mem::size_of::<Packet>() + 200, "{one_memory}");

    table.add_cached_on_disk(AddressHash::new([0x32; 16]), Hash::new([7; 32]));
    let with_disk = table.cache_estimated_bytes();
    assert!(with_disk > one_memory, "the disk entry still occupies a B-tree slot");
    assert!(with_disk - one_memory < std::mem::size_of::<Packet>(), "but holds no packet");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "explicit issue 663 cached packet snapshot payload-copy estimate"]
fn diagnose_issue_663_cached_packet_snapshot_payload_copy() {
    const ROUTES: usize = 100_000;
    const PAYLOAD_BYTES: usize = 256;
    let received_from = AddressHash::new([0xa5; 16]);
    let payload = vec![0x5a; PAYLOAD_BYTES];
    let mut table = AnnounceTable::new(ROUTES, 1);
    for index in 0..ROUTES {
        let mut raw = [0; 16];
        raw[..8].copy_from_slice(&(index as u64).to_be_bytes());
        let destination = AddressHash::new(raw);
        let packet = Packet {
            destination,
            data: PacketDataBuffer::new_from_slice(&payload),
            ..Packet::default()
        };
        table.add_cached(&packet, destination, received_from);
    }

    assert_eq!(table.cache.generations(), 1, "one cache generation");
    let handles = table
        .cache
        .keys()
        .map(|destination| memory_handle(&table, destination))
        .collect::<Vec<_>>();
    assert_eq!(handles.len(), ROUTES);
    assert!(handles.iter().all(|packet| Arc::strong_count(packet) == 2));
    println!(
        "issue_663_cached_packet_snapshot routes={ROUTES} payload_bytes_per_route={PAYLOAD_BYTES} \
         packet_inline_bytes={} arc_handle_bytes={} snapshot_packet_inline_bytes_avoided={} \
         snapshot_arc_handle_bytes={} snapshot_payload_bytes_avoided={} shared_handles={}",
        std::mem::size_of::<Packet>(),
        std::mem::size_of::<Arc<Packet>>(),
        ROUTES * std::mem::size_of::<Packet>(),
        ROUTES * std::mem::size_of::<Arc<Packet>>(),
        ROUTES * PAYLOAD_BYTES,
        handles.len(),
    );
}
