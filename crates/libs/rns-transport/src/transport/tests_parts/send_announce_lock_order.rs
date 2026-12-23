use super::*;

/// #843: inbound work takes the handler and then a local destination, as a
/// path request for that destination does. `send_announce` used to hold the
/// destination while it waited for the handler, so when the two met they
/// waited on each other and the transport stopped for good. The interleaving
/// is driven step by step on one thread, so it is the same on every run.
#[tokio::test(flavor = "current_thread")]
async fn send_announce_does_not_hold_the_destination_while_waiting_for_the_handler() {
    let local = PrivateIdentity::new_from_name("announce-lock-order");
    let transport = Arc::new(Transport::new(TransportConfig::new("lock-order", &local, true)));
    let destination =
        transport.add_destination(local, DestinationName::new("lxmf", "delivery")).await;
    let handler = transport.get_handler();

    // Hold the handler so the announce queues for it.
    let held = handler.lock().await;
    let announce = tokio::spawn({
        let transport = transport.clone();
        let destination = destination.clone();
        async move { transport.send_announce(&destination, None).await }
    });
    tokio::task::yield_now().await;

    // Inbound work queues for the handler behind the announce and then
    // wants the destination, as a path request for it does.
    let inbound = tokio::spawn({
        let handler = handler.clone();
        let destination = destination.clone();
        async move {
            let _handler = handler.lock().await;
            let _destination = destination.lock().await;
        }
    });
    tokio::task::yield_now().await;
    drop(held);

    tokio::time::timeout(Duration::from_secs(5), async {
        inbound.await.expect("inbound task");
        announce.await.expect("announce task");
    })
    .await
    .expect("send_announce and inbound work deadlocked on the handler and destination locks");
}
