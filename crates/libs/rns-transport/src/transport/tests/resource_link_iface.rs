//! Resource packets that leave outside the part and request path are Link
//! packets too. A transport that does not broadcast has to send them on the
//! Link's own interface, as #484 did for the `send_to_*_links` helpers.
use super::*;
use crate::resource::{ResourceEvent, ResourceEventKind};
use crate::transport::resource_wire::retry_resource_transfers;

/// Runs the retry worker's pass as if a minute had gone by with no answer.
async fn retry_after_silence(transport: &Transport) {
    let later = Instant::now() + Duration::from_secs(60);
    retry_resource_transfers(&mut *transport.handler.lock().await, later).await;
}

/// Two transports built as a client is: nothing unrouted is broadcast.
async fn client_pair() -> NativePair {
    NativePair::with_broadcast(128, false).await
}

#[tokio::test]
async fn split_resource_completes_between_transports_that_do_not_broadcast() {
    let mut pair = client_pair().await;
    let mut events = pair.peer.resource_events();
    let data: Vec<u8> =
        (0..crate::resource::MAX_EFFICIENT_SIZE + 4_096).map(|byte| (byte % 251) as u8).collect();
    let link_id = *pair.link.lock().await.id();

    pair.local.send_resource(&link_id, data.clone(), None).await.expect("first advertisement");
    pair.pump().await;

    let received = loop {
        match events.try_recv() {
            Ok(ResourceEvent { kind: ResourceEventKind::Complete(complete), .. }) => {
                break complete.data
            }
            Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
            Err(_) => panic!("the second segment was never advertised"),
        }
    };
    assert!(received == data, "both segments arrive in order");
}

#[tokio::test]
async fn retried_advertisement_leaves_on_the_links_interface() {
    let mut pair = client_pair().await;
    let link_id = *pair.link.lock().await.id();
    pair.local.send_resource(&link_id, vec![7; 2_000], None).await.expect("advertisement");
    let lost = pair.to_peer.tx_channel.try_recv().expect("first advertisement");
    assert_eq!(lost.packet.context, PacketContext::ResourceAdvrtisement);

    retry_after_silence(&pair.local).await;

    let retried = pair.to_peer.tx_channel.try_recv().expect("the retry reaches the interface");
    assert_eq!(retried.tx_type, TxMessageType::Direct(*pair.to_peer.address()));
    assert_eq!(retried.packet.context, PacketContext::ResourceAdvrtisement);
}
