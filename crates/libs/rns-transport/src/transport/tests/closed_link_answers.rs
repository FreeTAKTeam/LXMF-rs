//! An owner may still be working on an answer when the other end closes the
//! Link that asked.

use super::*;

#[tokio::test]
async fn an_answer_for_a_link_that_has_closed_is_not_sent() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("late-answer", &identity, true));
    let mut channel =
        transport.iface_manager().lock().await.new_channel_with_role(8, IfaceRole::Unicast);
    let iface = *channel.address();
    let (mut asker, mut link) = link_pair(iface, iface);
    let link_id = *link.id();
    let close = asker.teardown().expect("close packet");
    link.handle_packet(&close, iface);
    assert_eq!(link.status(), LinkStatus::Closed);
    transport.handler.lock().await.in_links.insert(link_id, Arc::new(Mutex::new(link)));

    for size in [16, 5_000] {
        let sent = transport.send_response(&link_id, vec![1; 16], vec![2; size], None).await;
        assert!(sent.is_err(), "{size} bytes");
        assert!(channel.tx_channel.try_recv().is_err(), "{size} bytes left the node");
    }
}

#[tokio::test]
async fn a_resource_that_stalls_on_a_closed_link_asks_for_nothing() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("late-retry", &identity, true));
    let mut channel =
        transport.iface_manager().lock().await.new_channel_with_role(8, IfaceRole::Unicast);
    let iface = *channel.address();
    let (sender, mut link) = link_pair(iface, iface);
    let link_id = *link.id();
    let prepared = ResourceManager::prepare_send(&sender, vec![1; 1_000], None, None, false, 500)
        .expect("Resource");
    let (_, mut advertisement) = ResourceManager::new().track_prepared(prepared);

    let mut handler = transport.handler.lock().await;
    let mut plain = PacketDataBuffer::new();
    let length = link
        .decrypt(advertisement.data.as_slice(), plain.acquire_buf_max())
        .expect("advertisement")
        .len();
    plain.resize(length);
    advertisement.data = plain;
    let asked = handler.resource_manager.handle_packet(&advertisement, &mut link);
    assert_eq!(asked.len(), 1, "the first request for parts");
    link.close();
    handler.in_links.insert(link_id, Arc::new(Mutex::new(link)));
    let later = tokio::time::Instant::now() + Duration::from_secs(600);
    crate::transport::resource_wire::retry_resource_transfers(&mut handler, later).await;
    drop(handler);
    assert!(channel.tx_channel.try_recv().is_err());
}
