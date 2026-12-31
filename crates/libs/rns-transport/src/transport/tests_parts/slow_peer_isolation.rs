//! #861: a peer that stops reading must not hold the transport's locks, delay
//! the other subscribers of a fan-out, or cost its sender a wait per packet.
use super::*;
use crate::iface::{InterfaceChannel, TxMessageType};

/// An active outbound Link bound to a fresh interface with `capacity` slots.
async fn subscriber(transport: &Transport, capacity: usize) -> InterfaceChannel {
    let channel = transport.iface_manager().lock().await.new_channel(capacity);
    let signer = PrivateIdentity::new_from_rand(OsRng);
    let identity = *signer.as_identity();
    let destination = DestinationDesc {
        identity,
        address_hash: identity.address_hash,
        name: DestinationName::new("lxmf", "delivery"),
    };
    let (mut outbound, _inbound) = activated_link_pair(destination, &signer);
    outbound.set_ingress_iface(*channel.address());
    let outbound_id = *outbound.id();
    transport.get_handler().lock().await.out_links.insert(
        destination.address_hash,
        outbound_id,
        Arc::new(Mutex::new(outbound)),
    );
    channel
}

async fn fill(transport: &Transport, channel: &InterfaceChannel) {
    let filler = crate::iface::TxMessage {
        tx_type: TxMessageType::Direct(*channel.address()),
        packet: Packet::default(),
    };
    transport.get_handler().lock().await.send(filler).await;
}

async fn assert_transport_locks_are_free(transport: &Transport) {
    timeout(Duration::from_millis(50), async {
        let handler = transport.get_handler();
        let _handler = handler.lock().await;
        let manager = transport.iface_manager();
        let _manager = manager.lock().await;
    })
    .await
    .expect("no transport lock is held while a sender waits for room");
}

#[tokio::test]
async fn a_stalled_subscriber_does_not_stall_the_node_or_its_neighbours() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let transport = Arc::new(Transport::new(TransportConfig::new("fanout", &identity, false)));
    let mut stalled = subscriber(&transport, 1).await;
    let mut healthy = subscriber(&transport, 16).await;
    fill(&transport, &stalled).await;

    let publisher = transport.clone();
    let first =
        tokio::spawn(async move { publisher.send_to_all_out_links_with_report(b"one").await });
    timeout(Duration::from_millis(100), healthy.tx_channel.recv())
        .await
        .expect("the healthy subscriber is served before the stalled one times out")
        .expect("open queue");
    // The publisher is waiting for the stalled subscriber now.
    assert_transport_locks_are_free(&transport).await;
    let report = first.await.expect("fan-out");
    assert_eq!((report.matched_links, report.sent_links, report.failed_links), (2, 1, 1));

    let started = tokio::time::Instant::now();
    let report = transport.send_to_all_out_links_with_report(b"two").await;
    assert_eq!((report.sent_links, report.failed_links), (1, 1));
    assert!(started.elapsed() < Duration::from_millis(100), "the stall is remembered");
    healthy.tx_channel.try_recv().expect("second event");

    while stalled.tx_channel.try_recv().is_ok() {}
    let report = transport.send_to_all_out_links_with_report(b"three").await;
    assert_eq!((report.sent_links, report.failed_links), (2, 0), "the subscriber recovered");
}

#[tokio::test]
async fn a_request_to_a_stalled_peer_waits_without_a_transport_lock() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let transport = Arc::new(Transport::new(TransportConfig::new("request", &identity, false)));
    let stalled = subscriber(&transport, 1).await;
    let link = {
        let handler = transport.get_handler();
        let handler = handler.lock().await;
        handler.out_links.values().next().expect("subscriber link").clone()
    };
    fill(&transport, &stalled).await;

    let request = Link::request_payload("/stalled", rmpv::Value::Nil).expect("request");
    let sender = transport.clone();
    let (observed, registered) = tokio::sync::oneshot::channel();
    let sending = tokio::spawn(async move {
        sender
            .send_request_on_link_observed(
                &link,
                request,
                Duration::from_secs(5),
                None,
                |receipt| {
                    observed.send(receipt).expect("external observer");
                },
            )
            .await
    });
    let receipt = registered.await.expect("registered before the wait");
    assert_transport_locks_are_free(&transport).await;
    assert!(matches!(sending.await.expect("send task"), Err(RnsError::ConnectionError)));
    assert_eq!(receipt.status(), crate::destination::link::RequestStatus::Failed);
}
