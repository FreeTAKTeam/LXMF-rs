//! Builds the segments of outbound split Resources on the blocking pool, so
//! that neither the transport handler nor a Link is locked meanwhile.

use super::resource_wire::{publish_resource_events, send_on_link_interface};
use super::*;
use crate::resource::{BuiltSegment, LinkSealer, PreparedSend, SegmentTransfer};
use tokio::task::{Id, JoinSet};

/// In-memory sends up to this size are built by the caller, still off the
/// locks: a few milliseconds at most, so most messages need no other thread.
const INLINE_BUILD_MAX: usize = 16 * 1024;

/// Worker that prepares one segment ahead for every split send. It owns the
/// builds: when it ends, builds that have not started are dropped and results
/// of running ones are ignored.
pub(super) async fn build_segments(
    handler_arc: Arc<Mutex<TransportHandler>>,
    cancel: CancellationToken,
) {
    let wanted = handler_arc.lock().await.resource_manager.segment_builds_wanted();
    let mut builds: JoinSet<BuiltSegment> = JoinSet::new();
    // A panicking build returns no value; this names the transfer it ends.
    let mut transfers: HashMap<Id, SegmentTransfer> = HashMap::new();
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = wanted.notified() => {
                let next = handler_arc.lock().await.resource_manager.take_segment_builds();
                for build in next {
                    let transfer = build.transfer();
                    let id = builds.spawn_blocking(move || build.run()).id();
                    transfers.insert(id, transfer);
                }
            }
            Some(finished) = builds.join_next_with_id() => {
                let built = match finished {
                    Ok((id, built)) => {
                        transfers.remove(&id);
                        Some(built)
                    }
                    Err(error) => transfers
                        .remove(&error.id())
                        .map(|transfer| BuiltSegment::failed(transfer, error.into())),
                };
                if let Some(built) = built {
                    deliver_segment(&handler_arc, built).await;
                }
            }
        }
    }
}

/// Files a finished segment and advertises it if its turn has come. The handler
/// lock is held throughout, so a cancelled transfer cannot be advertised.
async fn deliver_segment(handler_arc: &Arc<Mutex<TransportHandler>>, built: BuiltSegment) {
    let mut handler = handler_arc.lock().await;
    let (status, iface) = match handler.local_link_for_id(&built.transfer.link_id).await {
        Some(link) => {
            let link = link.lock().await;
            (link.status(), link.ingress_iface())
        }
        None => (LinkStatus::Closed, None),
    };
    let advertisement = handler.resource_manager.finish_segment_build(built, status);
    publish_resource_events(&mut handler).await;
    if let Some(packet) = advertisement {
        send_on_link_interface(&mut handler, iface, packet).await;
    }
}

/// The payload size of a send from memory, for [`Transport::prepare_resource`].
pub(super) fn in_memory(data: &[u8], metadata: Option<&Vec<u8>>) -> Option<usize> {
    Some(data.len().saturating_add(metadata.map_or(0, Vec::len)))
}

impl Transport {
    /// Builds the first segment of a send from a snapshot of `link` and the
    /// MTU its fragments have to fit: the negotiated one, not that of the local
    /// interface alone. `in_memory` is the payload size, or `None` if the data
    /// comes from a reader, which may block.
    pub(super) async fn prepare_resource<F>(
        &self,
        link: &Arc<Mutex<Link>>,
        iface: Option<AddressHash>,
        in_memory: Option<usize>,
        prepare: F,
    ) -> Result<PreparedSend, RnsError>
    where
        F: FnOnce(&LinkSealer, usize) -> Result<PreparedSend, RnsError> + Send + 'static,
    {
        let interface_mtu = self.resource_mtu_for_iface(iface).await;
        let (sealer, mtu) = {
            let link = link.lock().await;
            (LinkSealer::new(&link)?, interface_mtu.min(link.link_mtu()))
        };
        if in_memory.is_some_and(|size| size <= INLINE_BUILD_MAX) {
            return prepare(&sealer, mtu);
        }
        match tokio::task::spawn_blocking(move || prepare(&sealer, mtu)).await {
            Ok(prepared) => prepared,
            Err(error) => match error.try_into_panic() {
                Ok(panic) => std::panic::resume_unwind(panic),
                Err(_) => Err(RnsError::ConnectionError),
            },
        }
    }
}
