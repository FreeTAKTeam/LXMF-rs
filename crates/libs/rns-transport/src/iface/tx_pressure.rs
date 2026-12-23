//! What happens to a direct packet when its interface's tx queue is full (#861).
//!
//! The queue fills when a peer reads slower than packets arrive for it. The
//! dispatcher runs under the transport handler and interface manager locks, so
//! it must not wait for that peer. It parks the packet behind the queue for the
//! same time it used to wait, and returns. Local Link senders wait for room
//! before they take any lock, so they are still slowed to the peer's pace.

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use super::{
    InterfaceManager, InterfaceTxSender, TxIfaceSendResult, TxMessage,
    DEFAULT_IFACE_TX_QUEUE_CAPACITY, IFACE_TX_ENQUEUE_TIMEOUT_MS,
};
use crate::hash::AddressHash;

/// Most direct packets parked behind one full queue.
pub(super) const MAX_PARKED_DIRECT_PACKETS: usize = DEFAULT_IFACE_TX_QUEUE_CAPACITY;

const TX_ENQUEUE_TIMEOUT: Duration = Duration::from_millis(IFACE_TX_ENQUEUE_TIMEOUT_MS);

/// Shared by every interface record that feeds one tx queue.
#[derive(Debug, Default)]
pub(super) struct TxPressure {
    parked: AtomicUsize,
    /// A sender waited the full timeout and nothing has been queued since.
    stalled: AtomicBool,
}

struct ParkedSlot(Arc<TxPressure>);

impl Drop for ParkedSlot {
    fn drop(&mut self) {
        self.0.parked.fetch_sub(1, Ordering::Relaxed);
    }
}

impl TxPressure {
    pub(super) fn note_progress(&self) {
        self.stalled.store(false, Ordering::Relaxed);
    }

    /// Queues `message` as soon as `sender` has room, for at most the enqueue
    /// timeout. Parked packets keep their order: tokio serves waiting senders
    /// first come, first served, and later `try_send` calls cannot pass them.
    /// `Sent` therefore means accepted for sending, as for a queued packet.
    pub(super) fn park(
        self: &Arc<Self>,
        sender: &InterfaceTxSender,
        address: AddressHash,
        message: TxMessage,
    ) -> TxIfaceSendResult {
        let slot = ParkedSlot(self.clone());
        if self.parked.fetch_add(1, Ordering::Relaxed) >= MAX_PARKED_DIRECT_PACKETS {
            log::warn!("tx queue and its overflow are full on {address}, dropping direct packet");
            return TxIfaceSendResult::Failed;
        }
        // The first poll takes the place in line, so it happens here and not in
        // the task. `unconstrained` keeps a spent tokio budget from skipping it.
        let mut permit = Box::pin(tokio::task::unconstrained(sender.clone().reserve_owned()));
        match permit.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(Ok(permit)) => {
                drop(permit.send(message));
                self.note_progress();
                return TxIfaceSendResult::Sent;
            }
            Poll::Ready(Err(_)) => return TxIfaceSendResult::Closed,
            Poll::Pending => {}
        }
        tokio::spawn(async move {
            match tokio::time::timeout(TX_ENQUEUE_TIMEOUT, permit).await {
                Ok(Ok(permit)) => {
                    drop(permit.send(message));
                    slot.0.note_progress();
                }
                Ok(Err(_)) => log::debug!("tx queue closed on {address} with a packet parked"),
                Err(_) => {
                    log::warn!("tx queue full timeout on {address}, dropping direct packet");
                }
            }
        });
        TxIfaceSendResult::Sent
    }
}

/// A tx queue that had no room when it was looked up.
pub(crate) struct FullTxQueue {
    sender: InterfaceTxSender,
    pressure: Arc<TxPressure>,
    address: AddressHash,
}

impl FullTxQueue {
    /// Waits for room, holding no transport lock. `false` means the peer took
    /// nothing for the enqueue timeout. Until its queue moves again, later
    /// calls say so at once, so a stalled peer costs one wait and not one per
    /// packet. A closed queue is left for the dispatch to report.
    pub(crate) async fn wait_for_room(self) -> bool {
        if self.pressure.stalled.load(Ordering::Relaxed) {
            return false;
        }
        if tokio::time::timeout(TX_ENQUEUE_TIMEOUT, self.sender.reserve()).await.is_ok() {
            return true;
        }
        self.pressure.stalled.store(true, Ordering::Relaxed);
        log::warn!("tx queue on {} took nothing for {TX_ENQUEUE_TIMEOUT:?}", self.address);
        false
    }
}

impl InterfaceManager {
    /// The tx queue of `address` when it is full right now.
    pub(crate) fn full_tx_queue(&self, address: &AddressHash) -> Option<FullTxQueue> {
        let iface = self.ifaces.iter().find(|iface| iface.address == *address)?;
        (iface.tx_send.capacity() == 0).then(|| FullTxQueue {
            sender: iface.tx_send.clone(),
            pressure: iface.tx_pressure.clone(),
            address: *address,
        })
    }
}

#[cfg(test)]
#[path = "tests/tx_pressure.rs"]
mod tests;
