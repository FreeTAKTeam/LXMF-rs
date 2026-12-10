//! Resource packets that leave outside the part and request path are Link
//! packets too. A transport that does not broadcast has to send them on the
//! Link's own interface, as #484 did for the `send_to_*_links` helpers.
use super::*;
use crate::resource::{ResourceEvent, ResourceEventKind};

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
