#[test]
fn resource_manager_emits_inbound_failed_when_retry_budget_exhausts() {
    let signer = PrivateIdentity::new_from_rand(OsRng);
    let identity = *signer.as_identity();
    let destination = DestinationDesc {
        identity,
        address_hash: identity.address_hash,
        name: DestinationName::new("lxmf", "resource"),
    };
    let (tx, _) = tokio::sync::broadcast::channel(1);
    let mut link = Link::new_in_session(destination, tx);

    let part = b"never-arrives";
    let random_hash = [0xAB; RANDOM_HASH_SIZE];
    let mut hashmap = Vec::with_capacity(MAPHASH_LEN);
    hashmap.extend_from_slice(&map_hash(part, &random_hash));
    let resource_hash = Hash::new_from_slice(&[0xCC; 32]);
    let adv = ResourceAdvertisement {
        transfer_size: part.len() as u64,
        data_size: part.len() as u64,
        parts: 1,
        hash: resource_hash,
        random_hash,
        original_hash: resource_hash,
        segment_index: 1,
        total_segments: 1,
        request_id: None,
        flags: 0,
        hashmap,
    };

    let adv_packet = resource_packet(
        PacketContext::ResourceAdvrtisement,
        &adv.pack().expect("pack advertisement"),
        *link.id(),
    );
    let mut manager = ResourceManager::new_with_config(Duration::from_secs(1), 1);
    let _ = manager.handle_packet(&adv_packet, &mut link);

    manager.retry_requests(Instant::now() + Duration::from_secs(2));

    assert!(!manager.incoming.contains_key(&resource_hash));
    let events = manager.drain_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].hash, resource_hash);
    let ResourceEventKind::InboundFailed(failure) = &events[0].kind else {
        panic!("expected inbound failure event");
    };
    assert_eq!(failure.reason, "retry_limit_exhausted");
    assert_eq!(failure.progress.received_parts, 0);
}

/// Starts an inbound Resource of ten parts with a hashmap segment of
/// `segment_len` and a retry limit of three: the advertisement's own request,
/// one survivable stall, and a second stall in a row that is terminal.
fn slow_inbound_resource(segment_len: usize) -> (ResourceManager, Link, Hash, Vec<Vec<u8>>) {
    let signer = PrivateIdentity::new_from_rand(OsRng);
    let identity = *signer.as_identity();
    let destination = DestinationDesc {
        identity,
        address_hash: identity.address_hash,
        name: DestinationName::new("lxmf", "resource"),
    };
    let (tx, _) = tokio::sync::broadcast::channel(1);
    let mut link = Link::new_in_session(destination, tx);
    let random_hash = [7u8; RANDOM_HASH_SIZE];
    let parts: Vec<Vec<u8>> = (0..10).map(|i| format!("part-{i:05}").into_bytes()).collect();
    let size = parts.iter().map(|part| part.len() as u64).sum();
    let hash = Hash::new_from_slice(&[0x5A; HASH_SIZE]);
    let adv = ResourceAdvertisement {
        transfer_size: size,
        data_size: size,
        parts: parts.len() as u32,
        hash,
        random_hash,
        original_hash: hash,
        segment_index: 1,
        total_segments: 1,
        request_id: None,
        flags: 0,
        hashmap: parts[..segment_len].iter().flat_map(|p| map_hash(p, &random_hash)).collect(),
    };
    let packet = resource_packet(
        PacketContext::ResourceAdvrtisement,
        &adv.pack().expect("pack advertisement"),
        *link.id(),
    );
    let mut manager = ResourceManager::new_with_config(Duration::from_secs(1), 3);
    assert_eq!(manager.handle_packet(&packet, &mut link).len(), 1);
    (manager, link, hash, parts)
}

fn stall(manager: &mut ResourceManager) {
    let requests = manager.retry_requests(Instant::now() + Duration::from_secs(60));
    assert_eq!(requests.len(), 1, "a stall must send exactly one retry");
}

#[test]
fn accepted_parts_restore_the_retry_budget() {
    let (mut manager, mut link, hash, parts) = slow_inbound_resource(10);
    for part in &parts[..9] {
        stall(&mut manager);
        assert!(manager.incoming.contains_key(&hash), "a progressing transfer must survive");
        let packet = resource_packet(PacketContext::Resource, part, *link.id());
        let _ = manager.handle_packet(&packet, &mut link);
    }
    assert_eq!(manager.incoming[&hash].received, 9);

    stall(&mut manager);
    stall(&mut manager);
    assert!(!manager.incoming.contains_key(&hash), "stalls in a row must still exhaust it");
}

#[test]
fn hashmap_updates_restore_the_retry_budget() {
    let (mut manager, mut link, hash, parts) = slow_inbound_resource(2);
    for (segment, bodies) in parts.chunks(2).enumerate().skip(1) {
        stall(&mut manager);
        assert!(manager.incoming.contains_key(&hash), "a progressing transfer must survive");
        let update = ResourceHashUpdate {
            resource_hash: hash,
            segment: segment as u32,
            hashmap: bodies.iter().flat_map(|p| map_hash(p, &[7u8; RANDOM_HASH_SIZE])).collect(),
        };
        let packet = resource_packet(
            PacketContext::ResourceHashUpdate,
            &update.encode().expect("hash update encodes"),
            *link.id(),
        );
        let _ = manager.handle_packet(&packet, &mut link);
    }
    assert_eq!(manager.incoming[&hash].hashmap_height, parts.len());
}

#[test]
fn duplicate_and_unmatched_parts_do_not_restore_the_retry_budget() {
    // Part 1 leaves a gap at part 0, so its duplicate is still inside the window.
    for useless in [b"part-00001".as_slice(), b"unmatched".as_slice()] {
        let (mut manager, mut link, hash, parts) = slow_inbound_resource(10);
        let packet = resource_packet(PacketContext::Resource, &parts[1], *link.id());
        let _ = manager.handle_packet(&packet, &mut link);
        stall(&mut manager);
        let packet = resource_packet(PacketContext::Resource, useless, *link.id());
        let _ = manager.handle_packet(&packet, &mut link);
        stall(&mut manager);
        assert!(!manager.incoming.contains_key(&hash), "no progress must exhaust the budget");
    }
}
