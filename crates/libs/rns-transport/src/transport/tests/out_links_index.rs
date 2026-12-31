use super::*;
use std::time::Instant;

fn make_destination(signer: &PrivateIdentity) -> DestinationDesc {
    let identity = *signer.as_identity();
    DestinationDesc {
        identity,
        address_hash: identity.address_hash,
        name: DestinationName::new("lxmf", "out_links_index"),
    }
}

fn link_data_probe(link_id: LinkId) -> Packet {
    Packet {
        header: Header {
            header_type: HeaderType::Type1,
            packet_type: PacketType::Data,
            destination_type: DestinationType::Link,
            ..Default::default()
        },
        ifac: None,
        destination: link_id,
        transport: None,
        context: PacketContext::None,
        data: PacketDataBuffer::new(),
    }
}

fn unknown_lrproof(link_id: LinkId) -> Packet {
    Packet {
        header: Header {
            header_type: HeaderType::Type1,
            packet_type: PacketType::Proof,
            destination_type: DestinationType::Link,
            ..Default::default()
        },
        ifac: None,
        destination: link_id,
        transport: None,
        context: PacketContext::LinkRequestProof,
        data: PacketDataBuffer::new(),
    }
}

fn make_pending_pair(
    transport: &Transport,
    destination: DestinationDesc,
    signer: &PrivateIdentity,
) -> (Arc<Mutex<Link>>, LinkId, Link, Packet) {
    let mut outbound = Link::new(destination, transport.link_out_event_tx.clone());
    let req = outbound.request();
    let link_id = *outbound.id();
    let peer = Link::new_from_request(
        &req,
        signer.sign_key().clone(),
        destination,
        broadcast::channel(8).0,
    )
    .expect("responder link");
    (Arc::new(Mutex::new(outbound)), link_id, peer, req)
}

fn make_active_pair(
    transport: &Transport,
    destination: DestinationDesc,
    signer: &PrivateIdentity,
    iface: AddressHash,
) -> (Arc<Mutex<Link>>, LinkId, Link) {
    let mut outbound = Link::new(destination, transport.link_out_event_tx.clone());
    let req = outbound.request();
    let mut peer = Link::new_from_request(
        &req,
        signer.sign_key().clone(),
        destination,
        broadcast::channel(8).0,
    )
    .expect("responder link");
    assert!(matches!(
        outbound.handle_packet(&peer.prove(), iface),
        crate::destination::link::LinkHandleResult::Activated
    ));
    outbound.set_ingress_iface(iface);
    peer.set_ingress_iface(iface);
    peer.handle_packet(&outbound.create_rtt(), iface);
    assert_eq!(outbound.status(), LinkStatus::Active);
    assert_eq!(peer.status(), LinkStatus::Active);
    let link_id = *outbound.id();
    (Arc::new(Mutex::new(outbound)), link_id, peer)
}

#[tokio::test]
async fn out_links_index_activation_routes_proof_and_data() {
    let local_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("out-links-act", &local_id, false));
    let mut channel =
        transport.iface_manager().lock().await.new_channel_with_role(8, IfaceRole::Unicast);
    let iface = *channel.address();

    let signer = PrivateIdentity::new_from_rand(OsRng);
    let dest = make_destination(&signer);
    let (outbound, link_id, mut peer, _req) = make_pending_pair(&transport, dest, &signer);
    let unknown_id = AddressHash::new_from_rand(OsRng);
    let mut events = transport.out_link_events();

    {
        let mut handler = transport.handler.lock().await;
        handler.out_links.insert(dest.address_hash, link_id, outbound.clone());
        handler.out_links.assert_consistent();
        assert!(Arc::ptr_eq(
            handler.out_links.get_by_id(&link_id).expect("indexed by link_id"),
            &outbound
        ));
        let found = handler.local_link_for_id(&link_id).await.expect("local_link_for_id hit");
        assert!(Arc::ptr_eq(&found, &outbound));
        assert!(handler.local_link_for_id(&unknown_id).await.is_none());
    }

    // Activate via handle_proof -> handle_outbound_link_proof.
    let lrproof = peer.prove();
    handle_proof(lrproof, transport.get_handler(), iface).await;

    assert_eq!(outbound.lock().await.status(), LinkStatus::Active);
    let rtt_tx = channel.tx_channel.try_recv().expect("RTT sent on activation");
    assert_eq!(rtt_tx.packet.context, PacketContext::LinkRTT);
    peer.handle_packet(&rtt_tx.packet, iface);
    assert_eq!(peer.status(), LinkStatus::Active);

    {
        let handler = transport.handler.lock().await;
        handler.out_links.assert_consistent();
        assert!(handler.should_learn_unicast_route(&link_data_probe(link_id)).await);
        assert!(!handler.should_learn_unicast_route(&link_data_probe(unknown_id)).await);
    }

    // Deliver encrypted inbound Link data through handle_data.
    let payload = b"indexed-outbound-link-data";
    let data_pkt = peer.data_packet(payload).expect("encrypt data packet");
    handle_data(&data_pkt, iface, transport.handler.lock().await).await;

    let mut received = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while tokio::time::Instant::now() < deadline {
        match timeout(Duration::from_millis(200), events.recv()).await {
            Ok(Ok(ev)) if ev.id == link_id => {
                if let LinkEvent::Data(data) = ev.event {
                    received = Some(data.as_slice().to_vec());
                    break;
                }
            }
            Ok(Ok(_)) => continue,
            _ => break,
        }
    }
    assert_eq!(received.as_deref(), Some(payload.as_slice()));
    transport.handler.lock().await.out_links.assert_consistent();
}

#[tokio::test]
async fn out_links_index_reset_reopen_rekey_and_replace() {
    let local_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("out-links-reset", &local_id, false));
    let channel =
        transport.iface_manager().lock().await.new_channel_with_role(8, IfaceRole::Unicast);
    let iface = *channel.address();

    let signer = PrivateIdentity::new_from_rand(OsRng);
    let dest = make_destination(&signer);

    // 1. Insert, reset_out_link, verify both indexes removed.
    let (link1, old_id, _peer1) = make_active_pair(&transport, dest, &signer, iface);
    {
        let mut handler = transport.handler.lock().await;
        handler.out_links.insert(dest.address_hash, old_id, link1.clone());
        handler.out_links.assert_consistent();
    }

    transport.reset_out_link(&dest.address_hash).await;
    {
        let handler = transport.handler.lock().await;
        assert!(handler.out_links.get_by_dest(&dest.address_hash).is_none());
        assert!(handler.out_links.get_by_id(&old_id).is_none());
        assert!(handler.local_link_for_id(&old_id).await.is_none());
        handler.out_links.assert_consistent();
    }

    // 2. Reopen new link for same destination; old_id stays absent.
    let (link2, id2, _peer2, _req2) = make_pending_pair(&transport, dest, &signer);
    assert_ne!(id2, old_id);
    {
        let mut handler = transport.handler.lock().await;
        handler.out_links.insert(dest.address_hash, id2, link2.clone());
        assert!(handler.out_links.get_by_id(&old_id).is_none());
        assert!(Arc::ptr_eq(handler.out_links.get_by_id(&id2).expect("new link indexed"), &link2));
        handler.out_links.assert_consistent();
    }

    // 3. In-place rekey/restart via restart() + request() + send_packet_observed_with_trace.
    let rekey_req = {
        let mut guard = link2.lock().await;
        guard.restart();
        guard.request()
    };
    let id3 = *link2.lock().await.id();
    assert_ne!(id3, id2);
    let mut rekey_peer = Link::new_from_request(
        &rekey_req,
        signer.sign_key().clone(),
        dest,
        broadcast::channel(8).0,
    )
    .expect("responder for rekey");
    {
        let mut handler = transport.handler.lock().await;
        let _ = handler.send_packet_observed_with_trace(rekey_req, |_| {}).await;
        assert!(handler.out_links.get_by_id(&id2).is_none(), "old_id evicted after rekey");
        assert!(Arc::ptr_eq(
            handler.out_links.get_by_id(&id3).expect("new_id indexed after rekey"),
            &link2
        ));
        assert!(handler.local_link_for_id(&id2).await.is_none());
        assert!(handler.local_link_for_id(&id3).await.is_some());
        assert!(!handler.should_learn_unicast_route(&link_data_probe(id2)).await);
        assert!(handler.should_learn_unicast_route(&link_data_probe(id3)).await);
        handler.out_links.assert_consistent();
    }

    // Proof addressed to id3 activates link2; proof for id2 misses.
    handle_proof(unknown_lrproof(id2), transport.get_handler(), iface).await;
    assert_eq!(link2.lock().await.status(), LinkStatus::Pending);
    handle_proof(rekey_peer.prove(), transport.get_handler(), iface).await;
    assert_eq!(link2.lock().await.status(), LinkStatus::Active);
    transport.handler.lock().await.out_links.assert_consistent();

    // 4. Same-destination replacement via out_links.insert evicts previous LinkId.
    let (link4, id4, _peer4) = make_active_pair(&transport, dest, &signer, iface);
    assert_ne!(id4, id3);
    {
        let mut handler = transport.handler.lock().await;
        let previous = handler.out_links.insert(dest.address_hash, id4, link4.clone());
        assert!(previous.is_some_and(|p| Arc::ptr_eq(&p, &link2)));
        assert!(handler.out_links.get_by_id(&id3).is_none(), "replaced link_id evicted");
        assert!(Arc::ptr_eq(
            handler.out_links.get_by_id(&id4).expect("replacement link_id indexed"),
            &link4
        ));
        assert!(Arc::ptr_eq(
            handler.out_links.get_by_dest(&dest.address_hash).expect("replacement dest indexed"),
            &link4
        ));
        handler.out_links.assert_consistent();
    }
}

#[tokio::test]
async fn out_links_index_teardown_and_detached_old_link() {
    let local_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("out-links-teardown", &local_id, false));
    let channel =
        transport.iface_manager().lock().await.new_channel_with_role(8, IfaceRole::Unicast);
    let iface = *channel.address();

    let signer = PrivateIdentity::new_from_rand(OsRng);
    let dest = make_destination(&signer);
    let (old_link, old_id, _old_peer) = make_active_pair(&transport, dest, &signer, iface);

    {
        let mut handler = transport.handler.lock().await;
        handler.out_links.insert(dest.address_hash, old_id, old_link.clone());
        handler.out_links.assert_consistent();
    }

    // Teardown of active link removes both by_dest and by_id.
    let mut observed = false;
    assert!(transport
        .teardown_link_observed(&old_link, || observed = true)
        .await
        .expect("teardown"));
    assert!(observed);
    {
        let handler = transport.handler.lock().await;
        assert!(handler.out_links.get_by_dest(&dest.address_hash).is_none());
        assert!(handler.out_links.get_by_id(&old_id).is_none());
        assert_eq!(handler.out_links.len(), 0);
        assert_eq!(handler.out_links.id_index_len(), 0);
        handler.out_links.assert_consistent();
    }

    // Insert link A, replace destination with link B, then tear down detached A.
    let (link_a, id_a, _peer_a) = make_active_pair(&transport, dest, &signer, iface);
    let (link_b, id_b, _peer_b) = make_active_pair(&transport, dest, &signer, iface);
    assert_ne!(id_a, id_b);
    {
        let mut handler = transport.handler.lock().await;
        handler.out_links.insert(dest.address_hash, id_a, link_a.clone());
        handler.out_links.insert(dest.address_hash, id_b, link_b.clone());
        assert!(handler.out_links.get_by_id(&id_a).is_none());
        handler.out_links.assert_consistent();
    }

    let mut observed_detached = false;
    assert!(transport
        .teardown_link_observed(&link_a, || observed_detached = true)
        .await
        .expect("detached teardown"));
    assert!(observed_detached);
    assert_eq!(link_a.lock().await.status(), LinkStatus::Closed);
    assert_eq!(link_b.lock().await.status(), LinkStatus::Active);
    {
        let handler = transport.handler.lock().await;
        assert!(Arc::ptr_eq(
            handler.out_links.get_by_dest(&dest.address_hash).expect("link_b by_dest intact"),
            &link_b
        ));
        assert!(Arc::ptr_eq(
            handler.out_links.get_by_id(&id_b).expect("link_b by_id intact"),
            &link_b
        ));
        assert!(handler.out_links.get_by_id(&id_a).is_none());
        handler.out_links.assert_consistent();
    }
}

#[tokio::test]
async fn out_links_index_check_links_and_close_transport_requests() {
    let local_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("out-links-cleanup", &local_id, true));
    let channel =
        transport.iface_manager().lock().await.new_channel_with_role(8, IfaceRole::Unicast);
    let iface = *channel.address();

    let s_closed = PrivateIdentity::new_from_rand(OsRng);
    let d_closed = make_destination(&s_closed);
    let (closed_link, closed_id, _) = make_active_pair(&transport, d_closed, &s_closed, iface);
    closed_link.lock().await.close();

    let s_expired = PrivateIdentity::new_from_rand(OsRng);
    let d_expired = make_destination(&s_expired);
    let (expired_link, expired_id, _, _) = make_pending_pair(&transport, d_expired, &s_expired);
    {
        let mut guard = expired_link.lock().await;
        guard.set_establishment_timeout(Duration::from_millis(10));
        guard.set_establishment_start_for_test(Instant::now() - Duration::from_secs(5));
    }

    let s_restarted = PrivateIdentity::new_from_rand(OsRng);
    let d_restarted = make_destination(&s_restarted);
    let (restarted_link, old_restarted_id, _) =
        make_active_pair(&transport, d_restarted, &s_restarted, iface);

    let s_live = PrivateIdentity::new_from_rand(OsRng);
    let d_live = make_destination(&s_live);
    let (live_link, live_id, _) = make_active_pair(&transport, d_live, &s_live, iface);

    {
        let mut handler = transport.handler.lock().await;
        handler.out_links.insert(d_closed.address_hash, closed_id, closed_link.clone());
        handler.out_links.insert(d_expired.address_hash, expired_id, expired_link.clone());
        handler.out_links.insert(
            d_restarted.address_hash,
            old_restarted_id,
            restarted_link.clone(),
        );
        handler.out_links.insert(d_live.address_hash, live_id, live_link.clone());
        handler.out_links.assert_consistent();
    }

    // Restart link in-place WITHOUT dispatching through send_packet_observed_with_trace;
    // handle_check_links must sync the new LinkId.
    let new_restarted_id = {
        let mut guard = restarted_link.lock().await;
        guard.restart();
        guard.request();
        *guard.id()
    };
    assert_ne!(new_restarted_id, old_restarted_id);

    super::super::jobs::handle_check_links(transport.handler.lock().await).await;

    {
        let handler = transport.handler.lock().await;
        handler.out_links.assert_consistent();
        assert!(handler.out_links.get_by_dest(&d_closed.address_hash).is_none());
        assert!(handler.out_links.get_by_id(&closed_id).is_none());
        assert!(handler.out_links.get_by_dest(&d_expired.address_hash).is_none());
        assert!(handler.out_links.get_by_id(&expired_id).is_none());
        assert!(handler.out_links.get_by_id(&old_restarted_id).is_none());
        assert!(Arc::ptr_eq(
            handler.out_links.get_by_id(&new_restarted_id).expect("restarted link synced"),
            &restarted_link
        ));
        assert!(Arc::ptr_eq(
            handler.out_links.get_by_id(&live_id).expect("live link preserved"),
            &live_link
        ));
        assert_eq!(handler.out_links.len(), 2);
        assert_eq!(handler.out_links.id_index_len(), 2);
    }

    super::super::requests::close_transport_requests(&transport.get_handler()).await;
    {
        let handler = transport.handler.lock().await;
        assert_eq!(handler.out_links.len(), 0);
        assert_eq!(handler.out_links.id_index_len(), 0);
        handler.out_links.assert_consistent();
    }
}

fn populate_active_links(
    transport: &Transport,
    handler: &mut TransportHandler,
    count: usize,
    iface: AddressHash,
) -> (Vec<Arc<Mutex<Link>>>, AddressHash, LinkId, Link, DestinationDesc, PrivateIdentity) {
    let signer = PrivateIdentity::new_from_rand(OsRng);
    let mut links = Vec::with_capacity(count);
    let mut target_dest = AddressHash::new_empty();
    let mut target_id = AddressHash::new_empty();
    let mut target_peer = None;
    let mut target_desc = None;

    for i in 0..count {
        let mut dest = make_destination(&signer);
        if i + 1 < count {
            dest.address_hash = AddressHash::new_from_rand(OsRng);
        }
        let (link, link_id, peer) = make_active_pair(transport, dest, &signer, iface);
        handler.out_links.insert(dest.address_hash, link_id, link.clone());
        if i + 1 == count {
            target_dest = dest.address_hash;
            target_id = link_id;
            target_peer = Some(peer);
            target_desc = Some(dest);
        }
        links.push(link);
    }

    handler.out_links.assert_consistent();
    (
        links,
        target_dest,
        target_id,
        target_peer.expect("target peer"),
        target_desc.expect("target desc"),
        signer,
    )
}

#[tokio::test]
async fn out_links_index_o1_dispatch_never_locks_unrelated_links() {
    const ACTIVE_COUNT: usize = 1_024;
    let local_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("out-links-o1", &local_id, false));
    let channel =
        transport.iface_manager().lock().await.new_channel_with_role(8, IfaceRole::Unicast);
    let iface = *channel.address();

    let (active_links, _target_dest, target_id, target_peer, _target_desc, _signer) = {
        let mut handler = transport.handler.lock().await;
        populate_active_links(&transport, &mut handler, ACTIVE_COUNT, iface)
    };
    let target_link = active_links.last().expect("target link").clone();

    // Also insert an unlocked pending link to test LinkRequestProof activation
    // via handle_proof -> handle_outbound_link_proof while all 1,023 unrelated
    // active links remain locked.
    let pending_signer = PrivateIdentity::new_from_rand(OsRng);
    let pending_desc = make_destination(&pending_signer);
    let (pending_link, pending_id, mut pending_peer, _pending_req) =
        make_pending_pair(&transport, pending_desc, &pending_signer);
    transport.handler.lock().await.out_links.insert(
        pending_desc.address_hash,
        pending_id,
        pending_link.clone(),
    );

    let unknown_id = AddressHash::new_from_rand(OsRng);
    let mut events = transport.out_link_events();
    let payload = b"o1-unlocked-target-payload";
    let data_pkt = target_peer.data_packet(payload).expect("target data packet");
    let outbound_pkt = target_link.lock().await.data_packet(b"prove-me").expect("outbound packet");
    let receipt_proof = target_peer.prove_packet(&outbound_pkt);
    let pending_proof = pending_peer.prove();

    // Acquire and HOLD locks on ALL 1,023 unrelated active links simultaneously.
    let mut held_guards = Vec::with_capacity(ACTIVE_COUNT - 1);
    for link in &active_links[..ACTIVE_COUNT - 1] {
        held_guards.push(link.lock().await);
    }

    let wait = Duration::from_secs(2);

    // 1. handle_data for the unlocked target link must succeed and deliver payload.
    timeout(wait, async {
        handle_data(&data_pkt, iface, transport.handler.lock().await).await;
    })
    .await
    .expect("handle_data must not lock unrelated links");

    let mut received = None;
    let deadline = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < deadline {
        match timeout(Duration::from_millis(200), events.recv()).await {
            Ok(Ok(ev)) if ev.id == target_id => {
                if let LinkEvent::Data(data) = ev.event {
                    received = Some(data.as_slice().to_vec());
                    break;
                }
            }
            Ok(Ok(_)) => continue,
            _ => break,
        }
    }
    assert_eq!(received.as_deref(), Some(payload.as_slice()));

    // 2. handle_proof (-> handle_outbound_link_proof) for pending link hit and unknown miss.
    timeout(wait, handle_proof(pending_proof, transport.get_handler(), iface))
        .await
        .expect("handle_proof hit must not lock unrelated links");
    assert_eq!(pending_link.lock().await.status(), LinkStatus::Active);

    timeout(wait, handle_proof(unknown_lrproof(unknown_id), transport.get_handler(), iface))
        .await
        .expect("handle_proof miss must not lock unrelated links");

    // 3. local_link_for_id, should_learn_unicast_route, validated_receipt_hash.
    timeout(wait, async {
        let handler = transport.handler.lock().await;
        let hit = handler.local_link_for_id(&target_id).await.expect("local_link_for_id hit");
        assert!(Arc::ptr_eq(&hit, &target_link));
        assert!(handler.local_link_for_id(&unknown_id).await.is_none());

        assert!(handler.should_learn_unicast_route(&link_data_probe(target_id)).await);
        assert!(!handler.should_learn_unicast_route(&link_data_probe(unknown_id)).await);

        let validated =
            super::super::wire_receipt::validated_receipt_hash(&receipt_proof, &handler)
                .await
                .expect("validated_receipt_hash ok");
        assert_eq!(validated, Some(outbound_pkt.hash().to_bytes()));
        let miss = super::super::wire_receipt::validated_receipt_hash(
            &unknown_lrproof(unknown_id),
            &handler,
        )
        .await
        .expect("validated_receipt_hash miss ok");
        assert_eq!(miss, None);
    })
    .await
    .expect("handler lookups must not lock unrelated links");

    // 4. Transport::find_out_link and Transport::find_any_link.
    timeout(wait, async {
        let found_out = transport.find_out_link(&target_id).await.expect("find_out_link hit");
        assert!(Arc::ptr_eq(&found_out, &target_link));
        assert!(transport.find_out_link(&unknown_id).await.is_none());

        let found_any = transport.find_any_link(&target_id).await.expect("find_any_link hit");
        assert!(Arc::ptr_eq(&found_any, &target_link));
        assert!(transport.find_any_link(&unknown_id).await.is_none());
    })
    .await
    .expect("Transport find_*_link must not lock unrelated links");

    drop(held_guards);
    transport.handler.lock().await.out_links.assert_consistent();
}

#[tokio::test]
async fn out_links_index_dispatch_scaling_timings() {
    const BATCH: usize = 200;
    let sizes = [1usize, 100, 1_000];
    let mut timings = Vec::with_capacity(sizes.len());

    for n in sizes {
        let local_id = PrivateIdentity::new_from_rand(OsRng);
        let transport = Transport::new(TransportConfig::new("out-links-scale", &local_id, false));
        let channel =
            transport.iface_manager().lock().await.new_channel_with_role(8, IfaceRole::Unicast);
        let iface = *channel.address();

        let (_links, _target_dest, target_id, target_peer, _target_desc, _signer) = {
            let mut handler = transport.handler.lock().await;
            populate_active_links(&transport, &mut handler, n, iface)
        };
        let unknown_id = AddressHash::new_from_rand(OsRng);
        let data_pkt = target_peer.data_packet(b"scale-payload").expect("scale packet");
        let target_probe = link_data_probe(target_id);
        let miss_probe = link_data_probe(unknown_id);

        let start = Instant::now();
        for _ in 0..BATCH {
            {
                let handler = transport.handler.lock().await;
                let _ = handler.local_link_for_id(&target_id).await;
                let _ = handler.should_learn_unicast_route(&target_probe).await;
                let _ = handler.local_link_for_id(&unknown_id).await;
                let _ = handler.should_learn_unicast_route(&miss_probe).await;
            }
            handle_data(&data_pkt, iface, transport.handler.lock().await).await;
        }
        let elapsed = start.elapsed();
        eprintln!(
            "out_links_index scaling: N={n:4} batch={BATCH} elapsed={elapsed:?} ({:.2} us/iter)",
            elapsed.as_secs_f64() * 1_000_000.0 / BATCH as f64
        );
        timings.push((n, elapsed));
    }

    let elapsed_1 = timings[0].1;
    let elapsed_100 = timings[1].1;
    let elapsed_1000 = timings[2].1;

    assert!(
        elapsed_1000 <= elapsed_1.max(Duration::from_millis(2)) * 20,
        "expected near-constant scaling from N=1 ({elapsed_1:?}) to N=1000 ({elapsed_1000:?})"
    );
    assert!(
        elapsed_1000 <= elapsed_100.max(Duration::from_millis(2)) * 5,
        "expected near-constant scaling from N=100 ({elapsed_100:?}) to N=1000 ({elapsed_1000:?})"
    );
}
