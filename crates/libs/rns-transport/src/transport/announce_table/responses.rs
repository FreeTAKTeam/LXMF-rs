//! When the answers to path requests for known paths are due.
use alloc::sync::Arc;
use alloc::vec::Vec;

use tokio::sync::Notify;
use tokio::time::Instant;

use super::AnnounceTable;
use crate::hash::AddressHash;
use crate::iface::TxMessage;

impl AnnounceTable {
    /// Notified when an answer starts to wait for its time.
    pub(crate) fn response_queued(&self) -> Arc<Notify> {
        Arc::clone(&self.response_queued)
    }

    /// When the next answer needs work; that may have passed. An answer whose
    /// announce is still on disk needs it now, so that it is ready when due.
    pub(crate) fn next_response_at(&self, now: Instant) -> Option<Instant> {
        if !self.disk_responses.is_empty() {
            return Some(now);
        }
        self.responses.values().map(|response| response.timeout).min()
    }

    /// Takes the answers that are due and leaves ordinary announces alone.
    pub(crate) fn drain_due_responses_at(
        &mut self,
        transport_id: &AddressHash,
        now: Instant,
    ) -> Vec<TxMessage> {
        let retry_limit = self.retry_limit;
        let mut messages = Vec::new();
        self.responses.retain(|_, response| {
            messages.extend(response.retransmit_at(transport_id, now));
            response.retries <= retry_limit
        });
        messages
    }
}
