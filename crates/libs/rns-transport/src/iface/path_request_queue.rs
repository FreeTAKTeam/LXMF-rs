//! Relayed path requests that wait for an interface's announce budget.

use super::*;

/// Most lookups of one requester that wait on one interface. The transport
/// admits as many unanswered lookups per requesting interface.
const MAX_QUEUED_PATH_REQUESTS_PER_REQUESTER: usize = 1_024;

#[derive(Debug, Clone)]
struct QueuedPathRequest {
    /// Shared by every interface queue the same request landed in.
    message: Arc<TxMessage>,
    /// Nobody waits for the answer after this.
    expires_at: Instant,
}

/// Relayed lookups that wait for the announce budget of one interface.
///
/// Requesters take turns, so that one that asks for a great many destinations
/// only makes its own lookups wait.
#[derive(Debug, Default)]
pub(super) struct PathRequestQueue {
    /// The requester at the front is served next. None is ever empty.
    requesters: VecDeque<(AddressHash, VecDeque<QueuedPathRequest>)>,
    /// The budget was last spent on a lookup, so a waiting announce is next.
    spent_last: bool,
}

impl PathRequestQueue {
    pub(super) fn is_empty(&self) -> bool {
        self.requesters.is_empty()
    }

    /// Lookups that leave before a new one of `requester` does, or `None` when
    /// that requester has too many waiting.
    fn ahead_of(&self, requester: AddressHash) -> Option<usize> {
        let own = self
            .requesters
            .iter()
            .find(|(address, _)| *address == requester)
            .map_or(0, |(_, waiting)| waiting.len());
        (own < MAX_QUEUED_PATH_REQUESTS_PER_REQUESTER).then(|| {
            self.requesters
                .iter()
                .filter(|(address, _)| *address != requester)
                .map(|(_, waiting)| waiting.len().min(own + 1))
                .sum::<usize>()
                + own
        })
    }

    fn push(&mut self, requester: AddressHash, request: QueuedPathRequest) {
        match self.requesters.iter_mut().find(|(address, _)| *address == requester) {
            Some((_, waiting)) => waiting.push_back(request),
            None => self.requesters.push_back((requester, VecDeque::from([request]))),
        }
    }

    fn pop(&mut self) -> Option<QueuedPathRequest> {
        let (requester, mut waiting) = self.requesters.pop_front()?;
        let next = waiting.pop_front();
        if !waiting.is_empty() {
            self.requesters.push_back((requester, waiting));
        }
        next
    }

    pub(super) fn expire(&mut self, now: Instant) {
        self.retain(|request| request.expires_at > now);
    }

    fn retain(&mut self, mut keep: impl FnMut(&QueuedPathRequest) -> bool) {
        for (_, waiting) in &mut self.requesters {
            waiting.retain(&mut keep);
        }
        self.requesters.retain(|(_, waiting)| !waiting.is_empty());
    }
}

/// The destination a path request asks for.
fn requested_destination(packet: &Packet) -> Option<&[u8]> {
    packet.data.as_slice().get(..crate::hash::ADDRESS_HASH_SIZE)
}

impl InterfaceManager {
    /// Relays a path request. An interface that is over its announce budget
    /// keeps it until the budget allows it, instead of dropping it as Python
    /// does, but only if that happens within `lifetime`: a slow interface has
    /// room for a few lookups and a fast one for many.
    pub async fn relay_path_request(
        &mut self,
        message: TxMessage,
        allowed_modes: Option<&[InterfaceMode]>,
        lifetime: Duration,
    ) -> TxDispatchTrace {
        self.send_with_options(message, None, false, true, true, allowed_modes, Some(lifetime))
            .await
    }

    pub(super) fn queue_path_request(
        iface: &mut LocalInterface,
        requester: AddressHash,
        message: Arc<TxMessage>,
        lifetime: Duration,
        now: Instant,
    ) -> bool {
        iface.path_request_queue.expire(now);
        let Some(ahead) = iface.path_request_queue.ahead_of(requester) else {
            return false;
        };
        // Waiting announces and lookups take turns.
        let turns = ahead + iface.announce_queue.len().min(ahead + 1);
        let wait =
            announce_wait(&message.packet, iface.announce_bitrate_bps, iface.announce_cap_percent)
                .saturating_mul(turns as u32);
        let expires_at = now + lifetime;
        if iface.announce_allowed_at.max(now) + wait > expires_at {
            log::debug!("no room for a relayed path request on {} in time", iface.address);
            return false;
        }
        iface.path_request_queue.push(requester, QueuedPathRequest { message, expires_at });
        true
    }

    /// Drops the waiting copies of a lookup that was answered.
    pub fn forget_queued_path_requests(&mut self, destination: &AddressHash) {
        for iface in &mut self.ifaces {
            iface.path_request_queue.retain(|request| {
                requested_destination(&request.message.packet) != Some(destination.as_slice())
            });
        }
    }

    /// Whether a lookup of `destination` has yet to leave on some interface.
    pub(crate) fn path_request_waits(&self, destination: &AddressHash) -> bool {
        self.ifaces
            .iter()
            .flat_map(|iface| &iface.path_request_queue.requesters)
            .flat_map(|(_, waiting)| waiting)
            .any(|request| {
                requested_destination(&request.message.packet) == Some(destination.as_slice())
            })
    }

    /// Notified when a lookup starts to wait for an interface's budget.
    pub(crate) fn path_request_queued(&self) -> Arc<tokio::sync::Notify> {
        self.path_request_queued.clone()
    }

    /// For each interface with waiting lookups, when its budget allows the next
    /// one; that may have passed.
    pub(crate) fn path_request_releases(&self) -> impl Iterator<Item = Instant> + '_ {
        self.ifaces
            .iter()
            .filter(|iface| {
                iface.outgoing && !iface.stop.is_cancelled() && !iface.path_request_queue.is_empty()
            })
            .map(|iface| iface.announce_allowed_at)
    }

    /// The next waiting announce or lookup, and whether it is a lookup. The two
    /// kinds take turns; callers expire stale entries first.
    pub(super) fn take_next_paced(
        iface: &mut LocalInterface,
        now: Instant,
    ) -> Option<(TxMessage, bool)> {
        let lookup_turn = iface.announce_queue.is_empty() || !iface.path_request_queue.spent_last;
        if lookup_turn
            && !iface.path_request_queue.is_empty()
            && !Self::should_egress_limit_pr(iface, now)
        {
            iface.path_request_queue.spent_last = true;
            return iface
                .path_request_queue
                .pop()
                .map(|request| (Arc::unwrap_or_clone(request.message), true));
        }
        iface.path_request_queue.spent_last = false;
        Self::take_next_announce(iface).map(|message| (message, false))
    }

    fn outgoing_pr_frequency(iface: &mut LocalInterface, now: Instant) -> f64 {
        while let Some(oldest) = iface.outgoing_pr_history.front().copied() {
            if now.duration_since(oldest) > OUTGOING_PR_FREQ_DECAY {
                iface.outgoing_pr_history.pop_front();
            } else {
                break;
            }
        }

        let Some(oldest) = iface.outgoing_pr_history.front().copied() else {
            return 0.0;
        };
        let span = now.duration_since(oldest);
        if span.is_zero() {
            0.0
        } else {
            iface.outgoing_pr_history.len() as f64 / span.as_secs_f64()
        }
    }

    pub(super) fn should_egress_limit_pr(iface: &mut LocalInterface, now: Instant) -> bool {
        // RNS 1.5.2 deliberately leaves the local shared-instance carrier
        // outside Backbone ingress/egress dataplane control. The shared
        // instance already owns admission and pacing for that socket; adding
        // a second limiter here can unnecessarily throttle local clients.
        if iface.is_shared_instance || iface.shared_config.egress_control != Some(true) {
            return false;
        }
        let threshold = iface
            .shared_config
            .ec_pr_freq
            .filter(|value| value.is_finite() && *value >= 0.0)
            .unwrap_or(DEFAULT_EGRESS_PR_FREQ_HZ);
        Self::outgoing_pr_frequency(iface, now) > threshold
            && iface.outgoing_pr_history.len() >= OUTGOING_PR_MIN_LIMIT_SAMPLES
    }

    pub(super) fn record_outgoing_pr(iface: &mut LocalInterface, now: Instant) {
        iface.outgoing_pr_history.push_back(now);
        while iface.outgoing_pr_history.len() > OUTGOING_PR_FREQ_SAMPLES {
            iface.outgoing_pr_history.pop_front();
        }
    }
}
