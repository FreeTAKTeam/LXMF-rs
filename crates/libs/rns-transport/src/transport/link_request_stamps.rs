//! RNS 1.6.1 Link request stamps (#768 WP1).
//!
//! A requester stamps a Link request by drawing X25519 keys until the public
//! key meets the Link cost the destination announced (Python `STAMP_LRS`), or
//! the default 12.5 when none was announced and `ALWAYS_STAMP_LRS` is set. A
//! responder values the key against its own Link cost and, under
//! `LR_STAMPS_ENFORCED`, refuses a request that misses it.

use super::*;
use rns_core::stamp::{
    check_link_request_stamp, generate_stamped_key, link_request_stamp_material, StampCost,
    StampSearch,
};

/// `Transport.LINK_STAMP_TIMEOUT`.
const DEFAULT_STAMP_TIMEOUT: Duration = Duration::from_secs(15);

/// How this node stamps and judges Link requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkRequestStampSettings {
    /// Stamp own requests to destinations that announced a Link cost
    /// (`STAMP_LRS`).
    pub stamp_requests: bool,
    /// Also stamp requests to destinations that announced none, to the 12.5
    /// default (`ALWAYS_STAMP_LRS`).
    pub always: bool,
    /// Refuse received requests whose key misses this node's Link cost
    /// (`LR_STAMPS_ENFORCED`).
    pub enforced: bool,
    /// How long a key search may run before the Link fails with
    /// [`LinkCloseReason::StampFailure`](crate::destination::link::LinkCloseReason::StampFailure)
    /// (`LINK_STAMP_TIMEOUT`).
    pub timeout: Duration,
}

impl Default for LinkRequestStampSettings {
    fn default() -> Self {
        Self {
            stamp_requests: false,
            always: false,
            enforced: false,
            timeout: DEFAULT_STAMP_TIMEOUT,
        }
    }
}

impl TransportHandler {
    /// Remembers the Link cost a validated announce carried, or forgets it
    /// when the newest announce carried none, as `Identity.recall_link_cost`
    /// follows the latest announce.
    pub(super) fn record_link_cost(&mut self, destination: AddressHash, cost: Option<StampCost>) {
        match cost.filter(|cost| cost.fp() > 0) {
            Some(cost) => self.announced_link_costs.insert(destination, cost),
            None => self.announced_link_costs.remove(&destination),
        };
    }

    /// Restores the Link cost of a destination's cached announce after a
    /// restart, as Python reads it back from `known_destinations`. A cost an
    /// announce heard since start already recorded is newer and stays.
    pub(super) fn restore_link_cost(&mut self, destination: AddressHash, cost: Option<StampCost>) {
        if let Some(cost) = cost.filter(|cost| cost.fp() > 0) {
            self.announced_link_costs.entry(destination).or_insert(cost);
        }
    }

    /// The cost to stamp a request to `destination` to, if any.
    pub(super) fn link_request_stamp_cost(&self, destination: &AddressHash) -> Option<StampCost> {
        let settings = &self.config.link_request_stamps;
        if !settings.stamp_requests {
            return None;
        }
        let fallback = settings.always.then_some(StampCost::LINK_REQUEST_COST);
        self.announced_link_costs.get(destination).copied().or(fallback)
    }

    /// Whether a Link request to a local destination may be answered: always,
    /// unless enforcement is on and the request key misses the Link cost this
    /// node announces (the 12.5 default without announce stamping).
    pub(super) fn admits_link_request(&self, packet: &Packet) -> bool {
        let data = packet.data.as_slice();
        if data.len() < 64 {
            return true; // Malformed; `Link::new_from_request` refuses it.
        }
        let required = self.config.announce_stamps.link_cost(&packet.destination);
        let key = |range: std::ops::Range<usize>| -> [u8; 32] {
            data[range].try_into().expect("32-byte key")
        };
        let destination: &[u8; 16] =
            packet.destination.as_slice().try_into().expect("address hash length");
        let stamp = check_link_request_stamp(destination, &key(0..32), &key(32..64), required);
        log::debug!(
            "tp({}): link request for {} has stamp value {}",
            self.config.name,
            packet.destination,
            stamp.value.as_f64()
        );
        stamp.valid || !self.config.link_request_stamps.enforced
    }
}

/// Searches, off the runtime, for a key pair whose X25519 key stamps a Link
/// request to `destination` at `cost`. `None` if the search ran past
/// `timeout`; the caller then fails the Link without sending a request.
pub(super) async fn stamped_request_identity(
    destination: AddressHash,
    cost: StampCost,
    timeout: Duration,
) -> Option<PrivateIdentity> {
    let search = tokio::task::spawn_blocking(move || {
        let signing_key = rns_core::identity::random_signing_key(OsRng);
        let destination_bytes: &[u8; 16] =
            destination.as_slice().try_into().expect("address hash length");
        let verifying_key = signing_key.verifying_key().to_bytes();
        let material = link_request_stamp_material(destination_bytes, &verifying_key);
        let deadline = std::time::Instant::now().checked_add(timeout);
        let stop = || deadline.is_some_and(|limit| std::time::Instant::now() >= limit);
        match generate_stamped_key(&material, cost, &mut OsRng, None, stop) {
            StampSearch::Found { result, .. } => {
                Some(PrivateIdentity::new(result.secret, signing_key))
            }
            StampSearch::Cancelled { .. } | StampSearch::RoundLimit { .. } => None,
        }
    });
    let identity = match search.await {
        Ok(identity) => identity,
        Err(error) => {
            log::warn!(
                "link request stamp worker for {destination} failed ({error}); sending it unstamped"
            );
            return None;
        }
    };
    if identity.is_none() {
        log::warn!("link request stamp for {destination} not found in time; failing the link");
    }
    identity
}

#[cfg(test)]
#[path = "link_request_stamps_tests.rs"]
mod tests;
