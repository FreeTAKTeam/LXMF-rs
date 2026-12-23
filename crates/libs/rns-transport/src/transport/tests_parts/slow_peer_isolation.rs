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
    transport
        .get_handler()
        .lock()
        .await
        .out_links
        .insert(destination.address_hash, Arc::new(Mutex::new(outbound)));
    channel
}

#[tokio::test]
async fn a_stalled_subscriber_does_not_stall_the_node_or_its_neighbours() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let transport = Arc::new(Transport::new(TransportConfig::new("fanout", &identity, false)));
    let mut stalled = subscriber(&transport, 1).await;
    let mut healthy = subscriber(&transport, 16).await;
    let filler = crate::iface::TxMessage {
        tx_type: TxMessageType::Direct(*stalled.address()),
        packet: Packet::default(),
    };
    transport.get_handler().lock().await.send(filler).await;

    let publisher = transport.clone();
    let first =
        tokio::spawn(async move { publisher.send_to_all_out_links_with_report(b"one").await });
    timeout(Duration::from_millis(100), healthy.tx_channel.recv())
        .await
        .expect("the healthy subscriber is served before the stalled one times out")
        .expect("open queue");
    // The publisher is waiting for the stalled subscriber now.
    timeout(Duration::from_millis(50), async {
        let handler = transport.get_handler();
        let _handler = handler.lock().await;
        let manager = transport.iface_manager();
        let _manager = manager.lock().await;
    })
    .await
    .expect("no transport lock is held during that wait");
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
