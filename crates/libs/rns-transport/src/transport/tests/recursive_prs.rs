//! Issue #649 residual: per-interface `recursive_prs` (`Transport.path_request`)
//! makes an unknown path request search recursively from any mode, ahead of
//! the boundary mode filter, and reaches accepted children by inheritance.
use super::*;
use crate::iface::{IfaceRole, InterfaceSharedConfig};

fn recursive() -> InterfaceSharedConfig {
    InterfaceSharedConfig { recursive_prs: Some(true), ..Default::default() }
}

async fn request_unknown(handler: &Arc<Mutex<TransportHandler>>, iface: AddressHash, tag: &[u8]) {
    let destination = AddressHash::new_from_hash(&Hash::new_from_slice(tag));
    let path_request = {
        let mut guard = handler.lock().await;
        guard.path_requests.generate(&destination, Some(vec![0xC3; crate::hash::ADDRESS_HASH_SIZE]))
    };
    handle_path_request(&path_request, &mut handler.lock().await, iface).await;
}

fn assert_silent(channel: &mut crate::iface::InterfaceChannel, label: &str) {
    assert!(
        matches!(channel.tx_channel.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)),
        "{label}"
    );
}

#[tokio::test]
async fn rns_1_5_5_recursive_prs_searches_from_full_and_accepted_children() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("recursive-prs", &identity, true);
    config.set_retransmit(true);
    let transport = Transport::new(config);
    let handler = transport.get_handler();
    let (mut learned, parent, mut child) = {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        let learned = manager.new_channel(16);
        let parent =
            manager.new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Full);
        let child = manager.new_channel(16);
        // Two requests leave on `learned` back to back; pacing is tested below.
        assert!(manager.set_announce_pacing(*learned.address(), 0, 2));
        (learned, *parent.address(), child)
    };

    request_unknown(&handler, parent, b"recursive-prs-off").await;
    assert_silent(&mut learned, "a full-mode interface without recursive_prs does not search");

    {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        assert!(manager.try_set_shared_config(parent, recursive()).expect("plain config"));
        assert!(manager.inherit_runtime_config(parent, *child.address()));
    }
    request_unknown(&handler, parent, b"recursive-prs-parent").await;
    let relayed = timeout(Duration::from_millis(200), learned.tx_channel.recv())
        .await
        .expect("recursive_prs forwards the unknown path request")
        .expect("recursive request");
    assert!(matches!(relayed.tx_type, TxMessageType::Broadcast(Some(iface)) if iface == parent));
    // The child inherited the flag; its own request is relayed on the others.
    let _ = child.tx_channel.try_recv();
    request_unknown(&handler, *child.address(), b"recursive-prs-child").await;
    timeout(Duration::from_millis(200), learned.tx_channel.recv())
        .await
        .expect("inherited recursive_prs forwards the child's request")
        .expect("child recursive request");
}

#[tokio::test]
async fn rns_1_5_5_recursive_prs_on_boundary_drops_the_boundary_mode_filter() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("recursive-boundary", &identity, true);
    config.set_retransmit(true);
    let transport = Transport::new(config);
    let handler = transport.get_handler();
    let (mut full, requester) = {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        let full =
            manager.new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Full);
        let requester =
            manager.new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Boundary);
        let requester = *requester.address();
        assert!(manager.try_set_shared_config(requester, recursive()).expect("plain config"));
        (full, requester)
    };

    request_unknown(&handler, requester, b"recursive-boundary").await;
    timeout(Duration::from_millis(200), full.tx_channel.recv())
        .await
        .expect("recursive_prs is checked before the boundary-only search filter")
        .expect("unfiltered recursive request");
}

/// One inbound request for `destination` with its own tag, as a client retry.
async fn receive_request(transport: &Transport, iface: AddressHash, destination: &AddressHash) {
    let handler = transport.get_handler();
    let packet = {
        let mut guard = handler.lock().await;
        guard.path_requests.generate(destination, None)
    };
    let message =
        crate::iface::RxMessage { address: iface, packet, source: crate::iface::IfaceSource::None };
    if let Some((_, queued)) =
        preprocess_inbound_message(&handler, &transport.iface_messages_tx, message).await
    {
        crate::transport::inbound_processing::process_inbound_message(handler, queued).await;
    }
}

#[tokio::test]
async fn issue_858_a_request_no_interface_sent_does_not_swallow_the_retry() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("unsent-relay", &identity, true);
    config.set_retransmit(true);
    // Shorter than the wait for the budget below, so nothing is queued.
    config.set_path_request_timeout_secs(1);
    let transport = Transport::new(config);
    let (mut target, requester) = {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        let target = manager.new_channel(16);
        let requester = *manager.new_channel(16).address();
        assert!(manager.try_set_shared_config(requester, recursive()).expect("plain config"));
        // One lookup spends about two seconds of this interface's budget.
        assert!(manager.set_announce_pacing(*target.address(), 12_500, 2));
        (target, requester)
    };
    let first = AddressHash::new_from_rand(OsRng);
    let second = AddressHash::new_from_rand(OsRng);

    receive_request(&transport, requester, &first).await;
    target.tx_channel.try_recv().expect("the first lookup is relayed");
    receive_request(&transport, requester, &first).await;
    assert_silent(&mut target, "a retry of a relayed lookup is batched onto it");

    receive_request(&transport, requester, &second).await;
    assert_silent(&mut target, "the second lookup is over the interface's budget");
    assert_eq!(
        transport.get_handler().lock().await.path_requests.discovery_requesters(&second),
        vec![requester],
        "the requester still waits for an announce"
    );

    assert!(transport.iface_manager().lock().await.set_announce_pacing(
        *target.address(),
        10_000_000,
        2
    ));
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    receive_request(&transport, requester, &second).await;
    target.tx_channel.try_recv().expect("the retry is relayed once the budget allows it");
}

#[tokio::test]
async fn a_lookup_over_budget_is_relayed_without_a_retry() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("queueing-relay", &identity, true);
    config.set_retransmit(true);
    let transport = Transport::new(config);
    let (mut target, requester) = {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        let target = manager.new_channel(16);
        let requester = *manager.new_channel(16).address();
        assert!(manager.try_set_shared_config(requester, recursive()).expect("plain config"));
        // About 210 ms of this interface's budget for each lookup.
        assert!(manager.set_announce_pacing(*target.address(), 125_000, 2));
        (target, requester)
    };
    let started = std::time::Instant::now();
    let lookups: Vec<_> = (0..4).map(|_| AddressHash::new_from_rand(OsRng)).collect();
    for destination in &lookups {
        receive_request(&transport, requester, destination).await;
    }
    for destination in &lookups {
        let relayed = timeout(Duration::from_secs(2), target.tx_channel.recv())
            .await
            .expect("each lookup leaves in turn")
            .expect("tx channel open");
        assert_eq!(&relayed.packet.data.as_slice()[..16], destination.as_slice());
    }
    assert!(started.elapsed() >= Duration::from_millis(600), "the budget still holds");
}

#[tokio::test]
async fn issue_858_stamped_path_requests_are_not_protocol_violations() {
    let transport = Transport::new(TransportConfig::default());
    let handler = transport.get_handler();
    let destination = handler.lock().await.fixed_dest_path_requests;
    let iface = *transport.iface_manager().lock().await.new_channel(8).address();
    let stamped = rns_core::stamp::PATH_REQUEST_STAMPED_LENGTH;
    for (length, expected) in [(stamped - 16, 0), (stamped, 0), (stamped + 1, 1)] {
        let packet = Packet {
            header: Header { packet_type: PacketType::Data, ..Default::default() },
            destination,
            data: PacketDataBuffer::new_from_slice(&vec![length as u8; length]),
            ..Default::default()
        };
        let message = crate::iface::RxMessage {
            address: iface,
            packet,
            source: crate::iface::IfaceSource::None,
        };
        let _ = preprocess_inbound_message(&handler, &transport.iface_messages_tx, message).await;
        let violations = transport
            .iface_manager()
            .lock()
            .await
            .traffic_snapshots()
            .into_iter()
            .find(|snapshot| snapshot.address == iface)
            .expect("interface snapshot")
            .protocol_violations;
        assert_eq!(violations, expected, "{length} byte path request");
    }
}
