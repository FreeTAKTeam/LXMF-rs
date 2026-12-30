//! Addresses that recently had no local destination, for a short time.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use tokio::time::Instant;

use crate::hash::AddressHash;

#[derive(Default)]
pub(super) struct NegativeCache {
    expiry: HashMap<AddressHash, Instant>,
    /// Oldest first. Holds stale pairs for addresses removed since.
    order: VecDeque<(Instant, AddressHash)>,
}

impl NegativeCache {
    pub fn contains(&mut self, addr: &AddressHash, now: Instant) -> bool {
        while self.order.front().is_some_and(|(expires_at, _)| *expires_at <= now) {
            self.drop_oldest();
        }
        self.expiry.get(addr).is_some_and(|expires_at| *expires_at > now)
    }

    pub fn insert(&mut self, addr: AddressHash, now: Instant, max: usize, ttl: Duration) {
        if max == 0 || ttl.is_zero() {
            return;
        }
        while self.order.len() >= max {
            self.drop_oldest();
        }
        let expires_at = now + ttl;
        self.expiry.insert(addr, expires_at);
        self.order.push_back((expires_at, addr));
    }

    pub fn remove(&mut self, addr: &AddressHash) {
        self.expiry.remove(addr);
    }

    fn drop_oldest(&mut self) {
        if let Some((expires_at, addr)) = self.order.pop_front() {
            if self.expiry.get(&addr) == Some(&expires_at) {
                self.expiry.remove(&addr);
            }
        }
    }
}
