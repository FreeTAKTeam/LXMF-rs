use super::*;
use rand_core::RngCore;

fn active_link_pair() -> (Link, Link) {
    let signer = PrivateIdentity::new_from_rand(OsRng);
    let identity = *signer.as_identity();
    let destination = DestinationDesc {
        identity,
        address_hash: identity.address_hash,
        name: DestinationName::new("lxmf", "propagation"),
    };
    let (tx, _) = tokio::sync::broadcast::channel(4);
    let mut outbound = Link::new(destination, tx.clone());
    let request = outbound.request();
    let mut inbound = Link::new_from_request(&request, signer.sign_key().clone(), destination, tx)
        .expect("link request should parse");
    let iface = AddressHash::new_from_rand(OsRng);
    assert!(matches!(outbound.handle_packet(&inbound.prove(), iface), LinkHandleResult::Activated));
    (outbound, inbound)
}

#[test]
fn app_flag_is_bit_six_of_the_advertisement_flags() {
    let (outbound, _inbound) = active_link_pair();
    let plain = ResourceManager::prepare_send(
        &outbound,
        b"lxmf".repeat(200),
        None,
        None,
        false,
        DEFAULT_RESOURCE_INTERFACE_MTU,
    )
    .expect("prepared");
    let advertisement = decrypt_advertisement(&outbound, &plain.first.advertisement_packet());
    assert!(!advertisement.app_flag());

    let flagged = plain.with_app_flag(&LinkSealer::new(&outbound).expect("session")).expect("flagged");
    let advertisement = decrypt_advertisement(&outbound, &flagged.first.advertisement_packet());
    assert!(advertisement.app_flag());
    assert_eq!(advertisement.flags & 0x40, 0x40);
    assert!(advertisement.encrypted());
}

#[test]
fn app_flag_is_kept_on_every_segment_of_a_split_resource() {
    let (outbound, _inbound) = active_link_pair();
    let mut payload = vec![0u8; MAX_EFFICIENT_SIZE + 1024];
    OsRng.fill_bytes(&mut payload);
    let prepared = ResourceManager::prepare_send_with_compression(
        &outbound,
        payload,
        None,
        None,
        false,
        DEFAULT_RESOURCE_INTERFACE_MTU,
        false,
    )
    .expect("prepared")
    .with_app_flag(&LinkSealer::new(&outbound).expect("session"))
    .expect("flagged");
    let first = decrypt_advertisement(&outbound, &prepared.first.advertisement_packet());
    assert!(first.app_flag() && first.total_segments == 2);
    let (second, rest) =
        prepared.pending.expect("second segment pending").build_next().expect("built");
    assert!(rest.is_none());
    let second = decrypt_advertisement(&outbound, &second.advertisement_packet());
    assert_eq!(second.segment_index, 2);
    assert!(second.app_flag());
}

#[test]
fn empty_hashmap_request_uses_the_rns_1_6_marker() {
    let resource_hash = Hash::new_from_slice(&[5u8; 32]);
    let empty = ResourceRequest {
        hashmap_exhausted: true,
        last_map_hash: None,
        resource_hash,
        requested_hashes: Vec::new(),
    };
    let encoded = empty.encode();
    assert_eq!(encoded[0], 0xFE);
    assert_eq!(&encoded[1..], resource_hash.as_slice());
    assert_eq!(ResourceRequest::decode(&encoded).expect("decode"), empty);

    // As RNS 1.6.2 builds it for an advertisement without a hashmap.
    let mut python = vec![0xFE];
    python.extend_from_slice(resource_hash.as_slice());
    assert_eq!(ResourceRequest::decode(&python).expect("decode"), empty);
}

#[test]
fn receiver_of_an_empty_hashmap_asks_with_the_empty_marker() {
    let adv = ResourceAdvertisement {
        transfer_size: 4 * PACKET_MDU as u64,
        data_size: 4 * PACKET_MDU as u64,
        parts: 4,
        hash: Hash::new_from_slice(&[3u8; 32]),
        random_hash: [1u8; RANDOM_HASH_SIZE],
        original_hash: Hash::new_from_slice(&[3u8; 32]),
        segment_index: 1,
        total_segments: 1,
        request_id: None,
        flags: FLAG_ENCRYPTED,
        hashmap: Vec::new(),
    };
    let mut receiver =
        ResourceReceiver::new(&adv, AddressHash::new_from_rand(OsRng)).expect("receiver");
    let request = receiver.build_request(
        Instant::now(),
        Duration::from_millis(50),
        TEST_ARRIVAL_INTERVAL,
        RequestTrigger::Immediate,
    );
    assert!(request.hashmap_exhausted);
    assert_eq!(request.last_map_hash, None);
    assert_eq!(request.encode()[0], 0xFE);
}

#[test]
fn sender_answers_the_empty_marker_with_the_first_hashmap_segment() {
    let (outbound, _inbound) = active_link_pair();
    let mut payload = vec![0u8; 8 * PACKET_MDU];
    OsRng.fill_bytes(&mut payload);
    let mut sender = ResourceSender::new_with_options_mtu(
        &outbound,
        payload,
        None,
        None,
        false,
        DEFAULT_RESOURCE_INTERFACE_MTU,
    )
    .expect("resource sender");
    sender.mark_advertised(4);
    let request = ResourceRequest {
        hashmap_exhausted: true,
        last_map_hash: None,
        resource_hash: sender.resource_hash,
        requested_hashes: Vec::new(),
    };
    let mut packets = Vec::new();
    sender.handle_request_into(&request, &outbound, &mut packets);
    assert!(!sender.status.is_terminal());
    let update = packets
        .into_iter()
        .find(|packet| packet.context == PacketContext::ResourceHashUpdate)
        .expect("hashmap update");
    let mut plaintext = PacketDataBuffer::new();
    let len = outbound
        .decrypt(update.data.as_slice(), plaintext.acquire_buf_max())
        .expect("decrypt hashmap update")
        .len();
    plaintext.resize(len);
    let update = ResourceHashUpdate::decode(plaintext.as_slice()).expect("decode hashmap update");
    assert_eq!(update.segment, 0);
    assert_eq!(update.hashmap, slice_hashmap_segment(&sender.map_hashes, 0, sender.hashmap_segment_len));
}
