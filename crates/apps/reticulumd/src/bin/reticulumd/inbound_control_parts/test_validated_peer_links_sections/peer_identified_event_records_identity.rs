    #[test]
    fn peer_identified_event_records_identity_for_following_control_requests() {
        let control = test_control_context();
        let link_id = test_link_id();
        let remote_private =
            rns_transport::identity::PrivateIdentity::new_from_rand(rand_core::OsRng);
        let remote_identity = *remote_private.as_identity();

        record_identified_peer(&control, link_id, remote_identity);

        let stored = control
            .identified_peer_links
            .lock()
            .expect("identified peer links")
            .get(&link_id)
            .copied();
        assert_eq!(
            stored.map(|identity| identity.address_hash),
            Some(remote_identity.address_hash)
        );
        assert!(
            !control
                .validated_peer_links
                .lock()
                .expect("validated peer links")
                .contains(&link_id),
            "identity discovery must not bypass later peering validation"
        );

        clear_validated_peer_link(&control, &link_id);
        assert!(!control
            .identified_peer_links
            .lock()
            .expect("identified peer links")
            .contains_key(&link_id));
    }

    // Issue #709: entries were cleared only by `LinkEvent::Closed`. A lagged
    // event receiver drops that event, and the link's identity stayed forever.
    #[tokio::test]
    async fn lag_recovery_releases_state_of_links_the_transport_no_longer_holds() {
        let control = test_control_context();
        let transport_identity =
            rns_transport::identity::PrivateIdentity::new_from_name("control-lag-recovery");
        let transport = rns_transport::transport::Transport::new(
            rns_transport::transport::TransportConfig::new("control-lag", &transport_identity, true),
        );
        let remote = rns_transport::identity::PrivateIdentity::new_from_rand(rand_core::OsRng);
        for seed in 0..8_u8 {
            let link_id = AddressHash::new([seed; 16]);
            record_identified_peer(&control, link_id, *remote.as_identity());
            control.validated_peer_links.lock().expect("validated peer links").insert(link_id);
        }

        prune_released_peer_links(&control, &transport).await;

        assert!(control.identified_peer_links.lock().expect("identified peer links").is_empty());
        assert!(control.validated_peer_links.lock().expect("validated peer links").is_empty());
    }
