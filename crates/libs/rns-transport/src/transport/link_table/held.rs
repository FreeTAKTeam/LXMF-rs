//! Link requests that wait at this relay for a new path.
//!
//! A destination that restarts comes back on another connection, and a client
//! behind this relay can't know that. Its request would be lost here, and other
//! relays drop its repeats as duplicates, so the client waits until the whole
//! Link times out. Python drops the request; the wire format is the same.

use std::collections::VecDeque;
use tokio::sync::MutexGuard;
use tokio::time::{Duration, Instant};

use crate::destination::link::ESTABLISHMENT_TIMEOUT_PER_HOP;
use crate::hash::AddressHash;
use crate::iface::{TxMessage, TxMessageType};
use crate::packet::Packet;
use crate::transport::path::handle_link_request_as_intermediate;
use crate::transport::TransportHandler;

/// The time the client allows for this hop.
const HOLD: Duration = ESTABLISHMENT_TIMEOUT_PER_HOP;
const MAX_HELD: usize = 1024;
/// Asked again this often: the destination may still be starting.
const SEARCH_AGAIN: Duration = Duration::from_secs(2);

struct Held {
    request: Packet,
    received_from: AddressHash,
    until: Instant,
    /// On one request per destination, the first or the first after it expired.
    search_at: Option<Instant>,
}

/// Oldest first: all are held equally long.
#[derive(Default)]
pub(in crate::transport) struct HeldLinkRequests(VecDeque<Held>);

impl HeldLinkRequests {
    #[cfg(test)]
    pub(in crate::transport) fn len(&self) -> usize {
        self.0.len()
    }

    fn prune(&mut self, now: Instant) {
        while self.0.front().is_some_and(|held| held.until <= now) {
            self.0.pop_front();
        }
    }

    fn searches_for(&self, destination: &AddressHash) -> bool {
        self.0
            .iter()
            .any(|held| held.search_at.is_some() && held.request.destination == *destination)
    }

    fn push(&mut self, request: Packet, received_from: AddressHash, now: Instant) {
        let search_at = (!self.searches_for(&request.destination)).then(|| now + SEARCH_AGAIN);
        self.0.push_back(Held { request, received_from, until: now + HOLD, search_at });
    }

    /// Destinations to ask for again, and who asked for them.
    fn due(&mut self, now: Instant) -> Vec<(AddressHash, AddressHash)> {
        self.prune(now);
        let due = self.0.iter_mut().filter(|held| held.search_at.is_some_and(|at| at <= now));
        due.map(|held| {
            held.search_at = Some(now + SEARCH_AGAIN);
            (held.request.destination, held.received_from)
        })
        .collect()
    }

    fn take(&mut self, destination: &AddressHash, now: Instant) -> Vec<Held> {
        self.prune(now);
        let (taken, kept) = std::mem::take(&mut self.0)
            .into_iter()
            .partition::<VecDeque<_>, _>(|held| held.request.destination == *destination);
        self.0 = kept;
        taken.into()
    }
}

impl TransportHandler {
    /// The next hop, unless the interface it was learned on is gone. Such a path
    /// is removed here instead of at the next cleanup.
    pub(in crate::transport) async fn live_next_hop(
        &mut self,
        destination: &AddressHash,
    ) -> Option<(AddressHash, AddressHash)> {
        let route = self.path_table.next_hop_full(destination)?;
        let live = {
            let mut manager = self.iface_manager.lock().await;
            manager.cleanup();
            manager.mode(&route.1).is_some()
        };
        if !live {
            self.path_table.expire_path(destination);
        }
        live.then_some(route)
    }

    /// Keeps a Link request that names this relay as its next hop, and asks for
    /// a path under the same rules as a path request from that interface.
    /// Returns false if the request is not kept.
    pub(in crate::transport) async fn hold_link_request(
        &mut self,
        request: &Packet,
        received_from: AddressHash,
    ) -> bool {
        let addressed_here = request.transport == Some(*self.config.identity.address_hash());
        if !self.config.transport_enabled || !addressed_here {
            return false;
        }
        let now = Instant::now();
        let held = &mut self.link_table.held;
        held.prune(now);
        if held.0.len() >= MAX_HELD {
            log::warn!(
                "tp({}): dropping link request to {}: {MAX_HELD} already wait for a path",
                self.config.name,
                request.destination
            );
            return false;
        }
        if !held.searches_for(&request.destination)
            && !self.search_path(&request.destination, received_from).await
        {
            return false;
        }
        self.link_table.held.push(request.clone(), received_from, now);
        true
    }

    /// Runs once a second.
    pub(in crate::transport) async fn search_again_for_held_link_requests(&mut self) {
        for (destination, requester) in self.link_table.held.due(Instant::now()) {
            // On a slow interface the last lookup may not have left yet.
            if !self.iface_manager.lock().await.path_request_waits(&destination) {
                self.search_path(&destination, requester).await;
            }
        }
    }

    async fn search_path(&mut self, destination: &AddressHash, requester: AddressHash) -> bool {
        let search = self.iface_manager.lock().await.unknown_path_search(&requester);
        let Some(search) = search else { return false };
        let packet = self.path_requests.generate(destination, None);
        let message = TxMessage { tx_type: TxMessageType::Broadcast(Some(requester)), packet };
        let sent = self.send_recursive_path_request_with_modes(message, search.mode_filter()).await;
        let asked = sent.sent_ifaces > 0 || sent.queued_ifaces > 0;
        if asked {
            self.path_requests.record_outgoing_request(destination);
        }
        asked
    }
}

/// Sends on the requests that waited for the path just learned.
pub(in crate::transport) async fn forward_held_link_requests(
    handler: &mut MutexGuard<'_, TransportHandler>,
    destination: &AddressHash,
) {
    for held in handler.link_table.held.take(destination, Instant::now()) {
        let Some((next_hop, iface)) = handler.path_table.next_hop_full(destination) else { return };
        // Never back to where it came from.
        if iface != held.received_from {
            log::debug!(
                "tp({}): new path for a held link request to {destination}",
                handler.config.name
            );
            let from = held.received_from;
            handle_link_request_as_intermediate(from, next_hop, iface, &held.request, handler)
                .await;
        }
    }
}
