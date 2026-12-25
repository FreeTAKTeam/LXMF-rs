use std::sync::Arc;

use tokio::sync::Mutex;
use tokio::time::{self, Duration, Instant};
use tokio_util::sync::CancellationToken;

use crate::iface::InterfaceManager;

/// When to look again at an interface whose budget is free but which could not
/// take a waiting lookup, because of egress control or a full channel.
const RECHECK: Duration = Duration::from_millis(100);

/// Sends each lookup that waits for an interface's announce budget as soon as
/// the budget allows it. The announce tick alone would add up to a second.
pub(in crate::transport) async fn release_path_requests(
    iface_manager: Arc<Mutex<InterfaceManager>>,
    cancel: CancellationToken,
) {
    let queued = iface_manager.lock().await.path_request_queued();
    loop {
        let next = release_due(&mut *iface_manager.lock().await).await;
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = queued.notified() => {}
            _ = time::sleep_until(next.unwrap_or_else(Instant::now)), if next.is_some() => {}
        }
    }
}

/// Releases what is due and says when to come back for the rest.
async fn release_due(manager: &mut InterfaceManager) -> Option<Instant> {
    let now = Instant::now();
    if manager.path_request_releases().any(|at| at <= now) {
        manager.release_queued_announces().await;
    }
    manager.path_request_releases().map(|at| if at <= now { now + RECHECK } else { at }).min()
}
