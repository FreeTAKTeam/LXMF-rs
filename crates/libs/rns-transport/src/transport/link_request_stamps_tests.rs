use super::*;

#[tokio::test]
async fn stamped_request_identity_meets_the_cost() {
    let destination = AddressHash::new([7; 16]);
    let cost = StampCost::from_cost(6.0).expect("cost");
    let identity = stamped_request_identity(destination, cost, Duration::from_secs(15))
        .await
        .expect("found well within the timeout");
    let public = identity.as_identity();
    let stamp = check_link_request_stamp(
        destination.as_slice().try_into().expect("16 bytes"),
        public.public_key.as_bytes(),
        public.verifying_key.as_bytes(),
        cost,
    );
    assert!(stamp.valid);
}

#[tokio::test]
async fn a_search_past_its_timeout_gives_up() {
    let destination = AddressHash::new([8; 16]);
    let cost = StampCost::from_cost(40.0).expect("cost");
    let found = stamped_request_identity(destination, cost, Duration::from_millis(50)).await;
    assert!(found.is_none());
}

fn transport(settings: LinkRequestStampSettings) -> Transport {
    let mut config =
        TransportConfig::new("lr-stamps", &PrivateIdentity::new_from_rand(OsRng), true);
    config.set_link_request_stamps(settings);
    Transport::new(config)
}

fn request_for(destination: AddressHash, identity: &PrivateIdentity) -> Packet {
    let public = identity.as_identity();
    let mut data = PacketDataBuffer::new();
    data.safe_write(public.public_key.as_bytes());
    data.safe_write(public.verifying_key.as_bytes());
    Packet {
        header: crate::packet::Header {
            packet_type: PacketType::LinkRequest,
            ..Default::default()
        },
        ifac: None,
        destination,
        transport: None,
        context: PacketContext::None,
        data,
    }
}

#[tokio::test]
async fn requests_are_stamped_to_the_announced_cost_or_the_default() {
    let destination = AddressHash::new([1; 16]);
    let announced = StampCost::from_cost(9.25).expect("cost");

    let off = transport(LinkRequestStampSettings::default());
    off.handler.lock().await.record_link_cost(destination, Some(announced));
    assert_eq!(off.handler.lock().await.link_request_stamp_cost(&destination), None);

    let on = LinkRequestStampSettings { stamp_requests: true, ..Default::default() };
    let stamping = transport(on);
    let mut handler = stamping.handler.lock().await;
    assert_eq!(handler.link_request_stamp_cost(&destination), None, "nothing announced");
    handler.record_link_cost(destination, Some(announced));
    assert_eq!(handler.link_request_stamp_cost(&destination), Some(announced));
    handler.record_link_cost(destination, None);
    assert_eq!(handler.link_request_stamp_cost(&destination), None, "the newest announce wins");
    drop(handler);

    let always = transport(LinkRequestStampSettings { always: true, ..on });
    let cost = always.handler.lock().await.link_request_stamp_cost(&destination);
    assert_eq!(cost, Some(StampCost::LINK_REQUEST_COST));
}

#[tokio::test]
async fn enforcement_refuses_requests_whose_key_misses_the_link_cost() {
    let destination = AddressHash::new([2; 16]);
    // One random key in about 5800 meets 12.5, so draw one that misses.
    let misses = |identity: &PrivateIdentity| {
        let public = identity.as_identity();
        !check_link_request_stamp(
            destination.as_slice().try_into().expect("16 bytes"),
            public.public_key.as_bytes(),
            public.verifying_key.as_bytes(),
            StampCost::LINK_REQUEST_COST,
        )
        .valid
    };
    let plain_identity = std::iter::repeat_with(|| PrivateIdentity::new_from_rand(OsRng))
        .find(misses)
        .expect("a key that misses");
    let plain = request_for(destination, &plain_identity);
    let stamped_identity =
        stamped_request_identity(destination, StampCost::LINK_REQUEST_COST, DEFAULT_STAMP_TIMEOUT)
            .await
            .expect("12.5 is found quickly");
    let stamped = request_for(destination, &stamped_identity);

    let lenient = transport(LinkRequestStampSettings::default());
    assert!(lenient.handler.lock().await.admits_link_request(&plain));

    let strict = transport(LinkRequestStampSettings { enforced: true, ..Default::default() });
    let handler = strict.handler.lock().await;
    assert!(!handler.admits_link_request(&plain));
    assert!(handler.admits_link_request(&stamped));
}

#[tokio::test]
async fn outbound_link_requests_carry_a_stamped_key() {
    let on = LinkRequestStampSettings { stamp_requests: true, ..Default::default() };
    let transport = transport(on);
    let mut channel = transport
        .iface_manager()
        .lock()
        .await
        .new_channel_with_role(8, crate::iface::IfaceRole::Unicast);
    let remote = PrivateIdentity::new_from_rand(OsRng);
    let destination = DestinationDesc {
        identity: *remote.as_identity(),
        address_hash: remote.as_identity().address_hash,
        name: DestinationName::new("lxmf", "delivery"),
    };
    let cost = StampCost::from_cost(6.0).expect("cost");
    transport.handler.lock().await.record_link_cost(destination.address_hash, Some(cost));

    let _link = transport.link(destination).await;
    let request = channel.tx_channel.recv().await.expect("link request").packet;
    let data = request.data.as_slice();
    let stamp = check_link_request_stamp(
        destination.address_hash.as_slice().try_into().expect("16 bytes"),
        data[..32].try_into().expect("key"),
        data[32..64].try_into().expect("key"),
        cost,
    );
    assert!(stamp.valid, "the request key meets the announced Link cost");
}

/// LXMF 1.3.1 `DELIVERY_LINK_COST`.
fn lxmf_link_cost() -> StampCost {
    StampCost::from_cost(3.25).expect("cost")
}

#[tokio::test]
async fn a_destination_link_cost_replaces_the_default_for_that_destination() {
    let lxmf = AddressHash::new([3; 16]);
    let other = AddressHash::new([4; 16]);
    let value = |destination: AddressHash, identity: &PrivateIdentity, cost: StampCost| {
        let public = identity.as_identity();
        check_link_request_stamp(
            destination.as_slice().try_into().expect("16 bytes"),
            public.public_key.as_bytes(),
            public.verifying_key.as_bytes(),
            cost,
        )
        .valid
    };
    // A key that meets 3.25 for the LXMF destination but misses 12.5 for both.
    let identity = std::iter::repeat_with(|| PrivateIdentity::new_from_rand(OsRng))
        .find(|identity| {
            value(lxmf, identity, lxmf_link_cost())
                && !value(lxmf, identity, StampCost::LINK_REQUEST_COST)
                && !value(other, identity, StampCost::LINK_REQUEST_COST)
        })
        .expect("one key in about ten meets 3.25");

    let strict = transport(LinkRequestStampSettings { enforced: true, ..Default::default() });
    assert!(!strict.handler.lock().await.admits_link_request(&request_for(lxmf, &identity)));

    strict.set_destination_link_cost(lxmf, Some(lxmf_link_cost())).await;
    {
        let handler = strict.handler.lock().await;
        assert!(handler.admits_link_request(&request_for(lxmf, &identity)));
        assert!(!handler.admits_link_request(&request_for(other, &identity)));
    }

    strict.set_destination_link_cost(lxmf, None).await;
    assert!(!strict.handler.lock().await.admits_link_request(&request_for(lxmf, &identity)));
}

#[tokio::test]
async fn a_destination_link_cost_is_what_its_stamped_announce_carries() {
    use crate::destination_stamp::AnnounceStampEmission;

    let lxmf = AddressHash::new([5; 16]);
    let other = AddressHash::new([6; 16]);
    let mut config =
        TransportConfig::new("lr-cost-emission", &PrivateIdentity::new_from_rand(OsRng), true);
    config.set_announce_stamp_emission(Some(AnnounceStampEmission::default()));
    let transport = Transport::new(config);
    transport.set_destination_link_cost(lxmf, Some(lxmf_link_cost())).await;

    let handler = transport.handler.lock().await;
    let (emission, _) = handler.stamp_emission(&lxmf).expect("stamping on");
    assert_eq!(emission.link_cost, lxmf_link_cost());
    assert_eq!(emission.value, StampCost::DESTINATION_VALUE);
    let (emission, _) = handler.stamp_emission(&other).expect("stamping on");
    assert_eq!(emission.link_cost, StampCost::LINK_REQUEST_COST);
}

/// #818: RNS 1.6.2 `ALWAYS_STAMP_LRS`. With no announced cost in memory (for
/// example after a restart) a request is still stamped, to 12.5, which also
/// meets the lower costs LXMF destinations announce.
#[tokio::test]
async fn network_stamp_emission_stamps_requests_without_an_announced_cost() {
    let mut config =
        TransportConfig::new("lr-always", &PrivateIdentity::new_from_rand(OsRng), true);
    config.enable_network_stamp_emission(None);
    let transport = Transport::new(config);
    let destination = AddressHash::new([3; 16]);
    assert_eq!(
        transport.handler.lock().await.link_request_stamp_cost(&destination),
        Some(StampCost::LINK_REQUEST_COST)
    );
}

/// #818: RNS 1.6.2 drops unstamped announces, so a destination without a
/// stamp yet announces at once and then again, stamped, as soon as its stamp
/// is mined, rather than only at its next scheduled announce.
#[tokio::test]
async fn a_stamped_announce_follows_once_the_stamp_is_mined() {
    use crate::destination_stamp::AnnounceStampEmission;
    let mut config =
        TransportConfig::new("announce-restamp", &PrivateIdentity::new_from_rand(OsRng), true);
    let value = StampCost::from_cost(8.0).expect("cost");
    config.set_announce_stamp_emission(Some(AnnounceStampEmission {
        value,
        ..AnnounceStampEmission::default()
    }));
    let transport = Transport::new(config);
    let mut channel = transport
        .iface_manager()
        .lock()
        .await
        .new_channel_with_role(8, crate::iface::IfaceRole::Unicast);
    let destination = transport
        .add_destination(
            PrivateIdentity::new_from_rand(OsRng),
            DestinationName::new("lxmf", "restamp"),
        )
        .await;

    transport.send_announce(&destination, Some(b"restamp".as_slice())).await;
    let mut stamped = None;
    for _ in 0..2 {
        let announce = tokio::time::timeout(Duration::from_secs(30), channel.tx_channel.recv())
            .await
            .expect("announce sent")
            .expect("announce")
            .packet;
        let info = DestinationAnnounce::validate_with_stamp_cost(&announce, value).expect("valid");
        assert_eq!(info.app_data, b"restamp");
        if info.stamp.is_valid() {
            stamped = Some(());
            break;
        }
    }
    assert!(stamped.is_some(), "a stamped announce follows the unstamped first one");
}
