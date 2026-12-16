use super::{
    AddressHash, ContextFlag, DestinationType, Header, HeaderType, IfacFlag, Packet, PacketContext,
    PacketDataBuffer, PacketType, PropagationType,
};

#[test]
fn header_meta_roundtrip_preserves_context_and_transport_bits() {
    let header = Header {
        ifac_flag: IfacFlag::Open,
        header_type: HeaderType::Type1,
        context_flag: ContextFlag::Set,
        propagation_type: PropagationType::Transport,
        destination_type: DestinationType::Single,
        packet_type: PacketType::Announce,
        hops: 0,
    };

    let meta = header.to_meta();
    assert_eq!(meta & 0b0010_0000, 0b0010_0000);
    assert_eq!(meta & 0b0001_0000, 0b0001_0000);

    let decoded = Header::from_meta(meta);
    assert_eq!(decoded.context_flag, ContextFlag::Set);
    assert_eq!(decoded.propagation_type, PropagationType::Transport);
}

// Collision tests for issue #527: packets differing only in the
// header fields excluded by the protocol-mandated 0b00001111 mask
// MUST hash identically (that is what suppresses rebroadcast loops
// of a relayed packet), while any change to the hashed fields must
// change the hash.
fn base_packet() -> Packet {
    Packet {
        header: Header {
            ifac_flag: IfacFlag::Open,
            header_type: HeaderType::Type1,
            context_flag: ContextFlag::Unset,
            propagation_type: PropagationType::Broadcast,
            destination_type: DestinationType::Single,
            packet_type: PacketType::Data,
            hops: 0,
        },
        destination: AddressHash::new_from_slice(&[0x42; 16]),
        context: PacketContext::None,
        data: PacketDataBuffer::new_from_slice(b"collision-test-payload"),
        ..Default::default()
    }
}

#[test]
fn packet_hash_is_stable_across_excluded_header_fields() {
    let base = base_packet();
    let mut relayed = base_packet();
    // Everything the mask excludes: hops, header type, propagation
    // type, context flag, IFAC flag, and the transport address.
    relayed.header.hops = 7;
    relayed.header.header_type = HeaderType::Type2;
    relayed.header.propagation_type = PropagationType::Transport;
    relayed.header.context_flag = ContextFlag::Set;
    relayed.header.ifac_flag = IfacFlag::Authenticated;
    relayed.transport = Some(AddressHash::new_from_slice(&[0x99; 16]));

    assert_eq!(
        base.hash(),
        relayed.hash(),
        "a relayed copy of the same logical packet must keep the same hash"
    );
}

#[test]
fn packet_hash_changes_with_hashed_fields() {
    let base = base_packet();

    let mut different_destination = base_packet();
    different_destination.destination = AddressHash::new_from_slice(&[0x43; 16]);
    assert_ne!(base.hash(), different_destination.hash());

    let mut different_context = base_packet();
    different_context.context = PacketContext::Resource;
    assert_ne!(base.hash(), different_context.hash());

    let mut different_data = base_packet();
    different_data.data = PacketDataBuffer::new_from_slice(b"collision-test-payload!");
    assert_ne!(base.hash(), different_data.hash());

    let mut different_packet_type = base_packet();
    different_packet_type.header.packet_type = PacketType::Proof;
    assert_ne!(
        base.hash(),
        different_packet_type.hash(),
        "packet_type is inside the mask and must affect the hash"
    );
}

#[test]
fn serialized_len_matches_type1_and_type2_wire_output() {
    let type1 = base_packet();
    assert_eq!(
        type1.serialized_len().expect("type-1 length"),
        type1.to_bytes().expect("type-1 bytes").len()
    );

    let mut type2 = base_packet();
    type2.header.header_type = HeaderType::Type2;
    type2.transport = Some(AddressHash::new([0x24; 16]));
    assert_eq!(
        type2.serialized_len().expect("type-2 length"),
        type2.to_bytes().expect("type-2 bytes").len()
    );
}

#[test]
fn serialized_len_rejects_type2_packet_without_transport_address() {
    let mut packet = base_packet();
    packet.header.header_type = HeaderType::Type2;

    assert!(packet.serialized_len().is_err());
    assert!(packet.to_bytes().is_err());
}

#[test]
fn packet_decoder_rejects_reference_invalid_hop_count_and_empty_data() {
    let empty_data = [0x08, 0x00].into_iter().chain([0x11; 16]).chain([0x00]).collect::<Vec<_>>();
    assert!(Packet::from_bytes(&empty_data).is_err());

    let mut over_hop_limit = empty_data.to_vec();
    over_hop_limit[1] = 128;
    over_hop_limit.push(0x01);
    assert!(Packet::from_bytes(&over_hop_limit).is_err());
}

// Issue #523: correctly spelled acquisition API, with the misspelled names
// kept as deprecated forwarding aliases until the next breaking release.
#[test]
fn acquire_buf_resizes_within_packet_data_bounds() {
    use super::PACKET_DATA_MAX;

    let mut buffer = PacketDataBuffer::new_from_slice(b"stale payload");
    assert_eq!(buffer.acquire_buf(4).len(), 4);
    assert_eq!(buffer.as_slice(), b"stal");
    assert_eq!(buffer.acquire_buf(PACKET_DATA_MAX + 100).len(), PACKET_DATA_MAX);
    assert_eq!(buffer.acquire_buf_max().len(), PACKET_DATA_MAX);
    buffer.acquire_buf_max()[0] = 0x55;
    assert_eq!(buffer.as_slice()[0], 0x55);
}

#[test]
#[allow(deprecated)]
fn misspelled_acquire_aliases_match_new_names() {
    for len in [0, 7, super::PACKET_DATA_MAX + 1] {
        let mut old = PacketDataBuffer::new_from_slice(b"same seed");
        let mut new = old.clone();
        assert_eq!(old.accuire_buf(len), new.acquire_buf(len));
        assert_eq!(old, new);
    }
    let mut old = PacketDataBuffer::new();
    let mut new = PacketDataBuffer::new();
    assert_eq!(old.accuire_buf_max(), new.acquire_buf_max());
}

#[test]
#[allow(deprecated)]
fn static_buffer_acquire_aliases_match_new_names() {
    use crate::buffer::StaticBuffer;

    let mut old = StaticBuffer::<16>::new();
    let mut new = StaticBuffer::<16>::new();
    assert_eq!(old.accuire_buf(5).len(), 5);
    assert_eq!(new.acquire_buf(5).len(), 5);
    assert_eq!(old.as_slice(), new.as_slice());
    assert_eq!(old.accuire_buf_max().len(), 16);
    assert_eq!(new.acquire_buf_max().len(), 16);
    assert_eq!(new.len(), 16);
}
