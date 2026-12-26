use std::sync::Arc;

use tokio::sync::Mutex;
use tokio::time::{self, Duration, Instant};
use tokio_util::sync::CancellationToken;

use crate::transport::announce_table::load_disk_path_responses;
use crate::transport::TransportHandler;

/// An answer is due only after its deadline, as in Python, and the timer has a
/// resolution of one millisecond.
const AFTER_DEADLINE: Duration = Duration::from_millis(1);

/// Sends each answer to a path request for a known path as soon as its grace
/// period is over. The announce tick alone would add up to a second.
pub(in crate::transport) async fn release_path_responses(
    handler: Arc<Mutex<TransportHandler>>,
    cancel: CancellationToken,
) {
    let queued = handler.lock().await.announce_table.response_queued();
    loop {
        let next = release_due(&handler).await;
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = queued.notified() => {}
            _ = time::sleep_until(next.unwrap_or_else(Instant::now) + AFTER_DEADLINE),
                if next.is_some() => {}
        }
    }
}

/// Reads the announces that waiting answers need, sends the answers that are
/// due and says when to come back for the rest.
async fn release_due(handler: &Mutex<TransportHandler>) -> Option<Instant> {
    load_disk_path_responses(handler).await;
    let mut handler = handler.lock().await;
    let transport_id = *handler.config.identity.address_hash();
    let due = handler.announce_table.drain_due_responses_at(&transport_id, Instant::now());
    for message in due {
        handler.send(message).await;
    }
    handler.announce_table.next_response_at(Instant::now())
}
