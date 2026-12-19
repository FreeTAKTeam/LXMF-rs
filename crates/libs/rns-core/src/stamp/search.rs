//! Single-threaded stamp and stamped-key search (Python `_loop_hash` and
//! `_loop_key`). Worker pools, priorities and timeouts are the caller's.

use core::fmt;

use rand_core::CryptoRngCore;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::identity::random_x25519_secret;

use super::{value_from_digest, StampCost, StampValue, STAMP_LENGTH};

/// `RNS.Stamps.STOP_CHECK_INTERVAL`: hash rounds between cancellation checks.
const STOP_CHECK_INTERVAL: u64 = 64;
const COUNTER_OFFSET: usize = STAMP_LENGTH - 8;

/// How a search ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StampSearch<T> {
    /// `rounds` counts the failed candidates before the one found.
    Found {
        result: T,
        value: StampValue,
        rounds: u64,
    },
    Cancelled {
        rounds: u64,
    },
    RoundLimit {
        rounds: u64,
    },
}

impl<T> StampSearch<T> {
    pub fn found(self) -> Option<(T, StampValue)> {
        match self {
            Self::Found { result, value, .. } => Some((result, value)),
            Self::Cancelled { .. } | Self::RoundLimit { .. } => None,
        }
    }
}

/// An X25519 key pair whose public key is itself a stamp over some material
/// (Python `generate_stamped_key`). Only for X25519, never for signing keys.
#[derive(Clone)]
pub struct StampedKey {
    pub secret: StaticSecret,
    pub public_key: [u8; 32],
}

impl PartialEq for StampedKey {
    fn eq(&self, other: &Self) -> bool {
        self.public_key == other.public_key && self.secret.to_bytes() == other.secret.to_bytes()
    }
}

impl Eq for StampedKey {}

impl fmt::Debug for StampedKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StampedKey")
            .field("public_key", &self.public_key)
            .finish_non_exhaustive()
    }
}

/// Python `generate_stamp(material, cost, expand_rounds=0, size=14)`: finds a
/// detached stamp reaching `cost` over the unexpanded `material`.
///
/// `cancelled` is polled every 64 candidates. `max_rounds` of `None` searches
/// until found or cancelled.
pub fn generate_stamp<R: CryptoRngCore + ?Sized>(
    material: &[u8],
    cost: StampCost,
    rng: &mut R,
    max_rounds: Option<u64>,
    mut cancelled: impl FnMut() -> bool,
) -> StampSearch<[u8; STAMP_LENGTH]> {
    let target = cost.target();
    let prefix = Sha256::new_with_prefix(material);
    let mut stamp = [0u8; STAMP_LENGTH];
    rng.fill_bytes(&mut stamp);
    let mut rounds = 0u64;
    loop {
        if rounds.is_multiple_of(STOP_CHECK_INTERVAL) && cancelled() {
            return StampSearch::Cancelled { rounds };
        }
        let digest: [u8; 32] = prefix.clone().chain_update(stamp).finalize().into();
        if target.is_met_by(&digest) {
            return StampSearch::Found { result: stamp, value: value_from_digest(&digest), rounds };
        }
        rounds += 1;
        if max_rounds.is_some_and(|limit| rounds >= limit) {
            return StampSearch::RoundLimit { rounds };
        }
        next_candidate(&mut stamp, rng);
    }
}

/// Random prefix, counting suffix; a fresh random candidate on wrap-around.
fn next_candidate<R: CryptoRngCore + ?Sized>(stamp: &mut [u8; STAMP_LENGTH], rng: &mut R) {
    let mut counter = [0u8; 8];
    counter.copy_from_slice(&stamp[COUNTER_OFFSET..]);
    let next = u64::from_be_bytes(counter).wrapping_add(1);
    if next == 0 {
        rng.fill_bytes(stamp);
    } else {
        stamp[COUNTER_OFFSET..].copy_from_slice(&next.to_be_bytes());
    }
}

/// Python `generate_stamped_key(material, cost)`: draws X25519 keys until the
/// public key, used as the stamp, reaches `cost` over `material`.
///
/// `cancelled` is polled before every key, as Python does.
pub fn generate_stamped_key<R: CryptoRngCore + ?Sized>(
    material: &[u8],
    cost: StampCost,
    rng: &mut R,
    max_rounds: Option<u64>,
    mut cancelled: impl FnMut() -> bool,
) -> StampSearch<StampedKey> {
    let target = cost.target();
    let prefix = Sha256::new_with_prefix(material);
    let mut rounds = 0u64;
    loop {
        if cancelled() {
            return StampSearch::Cancelled { rounds };
        }
        let secret = random_x25519_secret(&mut *rng);
        let public_key = PublicKey::from(&secret).to_bytes();
        let digest: [u8; 32] = prefix.clone().chain_update(public_key).finalize().into();
        if target.is_met_by(&digest) {
            return StampSearch::Found {
                result: StampedKey { secret, public_key },
                value: value_from_digest(&digest),
                rounds,
            };
        }
        rounds += 1;
        if max_rounds.is_some_and(|limit| rounds >= limit) {
            return StampSearch::RoundLimit { rounds };
        }
    }
}
