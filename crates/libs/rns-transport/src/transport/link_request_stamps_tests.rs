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

/// A node that changes its app data while its stamp is being mined, as `lxmd`
/// does with the propagation stamp cost right after start, must not announce
/// the old app data again once the stamp is found: peers keep the newest
/// announce, and one that kept the old cost would mine stamps to it.
#[tokio::test]
async fn the_stamped_announce_carries_the_latest_app_data() {
    use crate::destination_stamp::AnnounceStampEmission;
    let mut config =
        TransportConfig::new("announce-latest", &PrivateIdentity::new_from_rand(OsRng), true);
    let value = StampCost::from_cost(12.0).expect("cost");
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
            DestinationName::new("lxmf", "propagation"),
        )
        .await;

    transport.send_announce(&destination, Some(b"cost 23".as_slice())).await;
    transport.send_announce(&destination, Some(b"cost 13".as_slice())).await;

    let mut reannounced = false;
    while !reannounced {
        let announce = tokio::time::timeout(Duration::from_secs(30), channel.tx_channel.recv())
            .await
            .expect("a stamped announce with the latest app data")
            .expect("announce")
            .packet;
        let info = DestinationAnnounce::validate_with_stamp_cost(&announce, value).expect("valid");
        reannounced = info.stamp.is_valid() && info.app_data == b"cost 13";
    }
    let handler = transport.handler.lock().await;
    assert!(handler.config.announce_stamps.awaiting_stamp.is_empty());
}

#[tokio::test]
async fn a_key_search_that_times_out_fails_the_link_without_a_request() {
    // `Link.__stamp_failed`: no unstamped fallback; the Link closes with
    // STAMP_FAILURE and nothing goes out.
    let settings = LinkRequestStampSettings {
        stamp_requests: true,
        timeout: Duration::from_millis(20),
        ..Default::default()
    };
    let transport = transport(settings);
    let mut channel = transport
        .iface_manager()
        .lock()
        .await
        .new_channel_with_role(8, crate::iface::IfaceRole::Unicast);
    let mut events = transport.out_link_events();
    let remote = PrivateIdentity::new_from_rand(OsRng);
    let destination = DestinationDesc {
        identity: *remote.as_identity(),
        address_hash: remote.as_identity().address_hash,
        name: DestinationName::new("lxmf", "delivery"),
    };
    // A 40.0 key search cannot finish in 20 ms.
    let cost = StampCost::from_cost(40.0).expect("cost");
    transport.handler.lock().await.record_link_cost(destination.address_hash, Some(cost));

    let link = transport.link(destination).await;
    {
        let link = link.lock().await;
        assert_eq!(link.status(), LinkStatus::Closed);
        assert_eq!(
            link.close_reason(),
            Some(crate::destination::link::LinkCloseReason::StampFailure)
        );
        assert_eq!(link.close_reason().map(|reason| reason.as_u8()), Some(0x04));
    }
    let closed = tokio::time::timeout(Duration::from_secs(1), events.recv())
        .await
        .expect("closed event in time")
        .expect("event");
    assert!(matches!(closed.event, crate::destination::link::LinkEvent::Closed));
    assert_eq!(closed.close_reason, Some(crate::destination::link::LinkCloseReason::StampFailure));
    assert!(
        tokio::time::timeout(Duration::from_millis(100), channel.tx_channel.recv()).await.is_err(),
        "no Link request is sent"
    );

    // The next attempt retires the failed Link and searches again. Even a 4.0
    // search can outlast 20 ms in a debug build, so it gets the default limit.
    {
        let mut handler = transport.handler.lock().await;
        handler.config.link_request_stamps.timeout = DEFAULT_STAMP_TIMEOUT;
        handler.record_link_cost(
            destination.address_hash,
            Some(StampCost::from_cost(4.0).expect("cost")),
        );
    }
    let retry = transport.link(destination).await;
    assert!(!Arc::ptr_eq(&link, &retry));
    assert_ne!(retry.lock().await.status(), LinkStatus::Closed);
    channel.tx_channel.recv().await.expect("the retry sends a request");
}

#[tokio::test]
async fn an_announced_link_cost_survives_a_restart_with_the_path_table() {
    // Python keeps the announced Link cost in `known_destinations`, so after
    // a restart a request to a destination that asked for more than 12.5 is
    // still stamped to its cost instead of being refused.
    let temp = tempfile::tempdir().expect("tempdir");
    let local = PrivateIdentity::new_from_rand(OsRng);
    let settings =
        LinkRequestStampSettings { stamp_requests: true, always: true, ..Default::default() };
    let build = || {
        let mut config = TransportConfig::new("lr-restart", &local, true);
        config.set_retransmit(true);
        config.set_link_request_stamps(settings);
        // Any stamp meets a zero announce cost, so the test needs no mining.
        config.set_announce_stamp_policy(rns_core::stamp::AnnounceStampPolicy {
            required: StampCost::ZERO,
            enforced: false,
        });
        Transport::new(config)
    };

    let before = build();
    let iface = *before.iface_manager().lock().await.new_channel(16).address();
    let mut remote = SingleInputDestination::new(
        PrivateIdentity::new_from_rand(OsRng),
        DestinationName::new("lxmf", "delivery"),
    );
    let announced = StampCost::from_cost(18.75).expect("cost");
    remote.set_announce_stamp(Some(rns_core::stamp::AnnounceStampExtension {
        flags: 0,
        stamp: [0; rns_core::stamp::STAMP_LENGTH],
        link_cost: announced,
    }));
    let announce = remote.announce(OsRng, None).expect("announce");
    let destination = announce.destination;
    super::announce::handle_announce(
        &announce,
        before.get_handler().lock().await,
        iface,
        crate::iface::IfaceSource::None,
    )
    .await;
    assert_eq!(before.handler.lock().await.link_request_stamp_cost(&destination), Some(announced));
    assert_eq!(before.save_reticulum_path_table(temp.path()).await.expect("save"), 1);

    let after = build();
    after.iface_manager().lock().await.new_channel(16);
    assert_eq!(
        after.handler.lock().await.link_request_stamp_cost(&destination),
        Some(StampCost::LINK_REQUEST_COST),
        "before restore only the 12.5 fallback is known"
    );
    let report = after.restore_reticulum_path_table_report(temp.path()).await.expect("restore");
    assert_eq!(report.restored_active_paths, 1);
    assert_eq!(after.handler.lock().await.link_request_stamp_cost(&destination), Some(announced));

    // A cost heard since start is newer than the cached announce's.
    let newer = StampCost::from_cost(14.0).expect("cost");
    let again = build();
    again.iface_manager().lock().await.new_channel(16);
    again.handler.lock().await.record_link_cost(destination, Some(newer));
    again.restore_reticulum_path_table_report(temp.path()).await.expect("restore");
    assert_eq!(again.handler.lock().await.link_request_stamp_cost(&destination), Some(newer));
}
