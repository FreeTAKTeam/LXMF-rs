//! LXMF stamps (proof-of-work), ported from Python `LXMF.LXStamper` and the
//! stamp and ticket members of `LXMF.LXMessage`.
//!
//! Issue #519 audit: a stamp is **not** a salt or nonce and plays no role in
//! the cryptographic envelope — the message payload is encrypted separately
//! via ephemeral-X25519 + Fernet before the stamp is appended in cleartext.
//! It is an anti-spam proof-of-work value that propagation nodes validate on
//! every inbound client transfer (`LXMRouter.propagation_packet` →
//! `validate_pn_stamps`) and that a delivery destination validates when it
//! enforces a cost (`LXMessage.validate_stamp`). A fixed all-zero stamp has
//! negligible work value, so nodes enforcing a stamp cost (Python default:
//! target 16, flexibility 3, i.e. minimum accepted 13) reject such messages
//! with `ERROR_INVALID_STAMP`.
//!
//! Each stamp kind has an expanded workblock — delivery stamps
//! ([`WORKBLOCK_EXPAND_ROUNDS`]), propagation stamps
//! ([`PROPAGATION_WORKBLOCK_EXPAND_ROUNDS`]) and peering keys
//! ([`PEERING_WORKBLOCK_EXPAND_ROUNDS`]) — built by [`stamp_workblock`].
//! Validation accepts the non-expanded workblock LXMF 1.3.2 mines over and
//! then the expanded one; Rust mines over the expanded one at the exact
//! fractional cost so older peers accept its stamps too (see `mining`).

mod delivery;
mod mining;
#[cfg(test)]
mod mining_tests;
mod propagation_cost;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transitional_tests;
mod validation;

pub use delivery::{
    generate_peering_key, generate_peering_key_for_cost, generate_stamp, generate_stamp_for_cost,
    generate_stamp_until_cancelled, generate_stamp_with_value_until_cancelled, invalid_stamp_value,
    ticket_stamp, validate_peering_key, validate_peering_key_value, validate_stamp,
    validate_stamp_value, COST_TICKET, PEERING_WORKBLOCK_EXPAND_ROUNDS, TICKET_EXPIRY_SECS,
    TICKET_GRACE_SECS, TICKET_INTERVAL_SECS, TICKET_LENGTH, TICKET_RENEW_SECS,
    WORKBLOCK_EXPAND_ROUNDS,
};
pub use propagation_cost::{JsonNumber, PropagationCost, PropagationCostError};
pub use validation::{
    cost_from_integer, validate_against_workblocks, StampWorkblock, ValidatedStamp,
};

use alloc::vec::Vec;

use hkdf::Hkdf;
/// The RNS fixed-point cost and value types the fractional APIs take.
pub use rns_core::stamp::{StampCost, StampValue};
use sha2::{Digest, Sha256};

use mining::{mine, mineable_cost};

/// Size in bytes of an LXMF propagation stamp
/// (`RNS.Identity.HASHLENGTH // 8`).
pub const PROPAGATION_STAMP_SIZE: usize = 32;

/// Stamp cost mined for a relay whose announced cost is not known. This is
/// `LXMRouter.PROPAGATION_COST` up to LXMF 1.3.1 (16, minimum accepted 13);
/// LXMF 1.3.2 raised the default to 22.5 (see [`PropagationCost`]) and fails
/// the send instead of guessing. A node's own default target is
/// [`PropagationCost::DEFAULT_TARGET`].
pub const DEFAULT_PROPAGATION_STAMP_COST: u32 = 16;

/// `LXStamper.WORKBLOCK_EXPAND_ROUNDS_PN_LEGACY`: the expanded
/// propagation-stamp workblock, which Rust mines over.
pub const PROPAGATION_WORKBLOCK_EXPAND_ROUNDS: usize = 1000;

/// Maximum stamp cost a value can carry: the stamp value is the number of
/// leading zero bits of a SHA-256 digest, so it can never exceed 256. A
/// validator accepts a target this high, since [`COST_TICKET`] is exactly it
/// and a ticket-paid message is worth that much. A miner does not: reaching
/// 256 needs an all-zero digest, so a search for one runs out the whole 64-bit
/// nonce space and finds nothing.
pub const MAX_STAMP_COST: u32 = 256;

/// The highest cost a search can actually be given. [`MAX_STAMP_COST`] and
/// above are rejected before the workblock is built rather than mined for,
/// which is the bound to clamp a peer's announced cost against.
pub const MAX_MINEABLE_STAMP_COST: u32 = MAX_STAMP_COST - 1;

/// `LXMessage.LXMF_OVERHEAD`: 2 destination hashes + signature + timestamp
/// + msgpack struct overhead.
const LXMF_OVERHEAD: usize = (2 * 16) + 64 + 8 + 8;

/// Generates a 32-byte propagation stamp reaching `stamp_cost` for the given
/// transient id over the expanded propagation workblock. Returns `None` when `stamp_cost` exceeds
/// [`MAX_MINEABLE_STAMP_COST`] or if the nonce space is exhausted, which is
/// unreachable for realistic costs.
pub fn generate_propagation_stamp(transient_id: &[u8; 32], stamp_cost: u32) -> Option<Vec<u8>> {
    generate_propagation_stamp_until_cancelled(transient_id, stamp_cost, || false)
}

/// [`generate_propagation_stamp`] that gives up as soon as `cancelled`
/// returns `true` — `LXStamper.cancel_work` for a search running on a
/// caller-owned thread. Polled every 1024 nonces.
pub fn generate_propagation_stamp_until_cancelled(
    transient_id: &[u8; 32],
    stamp_cost: u32,
    cancelled: impl FnMut() -> bool,
) -> Option<Vec<u8>> {
    generate_propagation_stamp_with_value_until_cancelled(transient_id, stamp_cost, cancelled)
        .map(|(stamp, _value)| stamp)
}

/// [`generate_propagation_stamp_until_cancelled`] that also returns the
/// integer part of the stamp's work value, which `LXStamper.generate_stamp`
/// reports alongside the stamp.
pub fn generate_propagation_stamp_with_value_until_cancelled(
    transient_id: &[u8; 32],
    stamp_cost: u32,
    cancelled: impl FnMut() -> bool,
) -> Option<(Vec<u8>, u32)> {
    let cost = mineable_cost(stamp_cost)?;
    generate_propagation_stamp_for_cost(transient_id, cost, cancelled)
        .map(|(stamp, value)| (stamp, value.integer()))
}

/// Propagation stamp at a fractional cost, such as the 22.5 a Python LXMF
/// 1.3.2 propagation node announces.
pub fn generate_propagation_stamp_for_cost(
    transient_id: &[u8; 32],
    cost: StampCost,
    cancelled: impl FnMut() -> bool,
) -> Option<(Vec<u8>, StampValue)> {
    mine(transient_id, PROPAGATION_WORKBLOCK_EXPAND_ROUNDS, cost, PROPAGATION_STAMP_SIZE, cancelled)
}

/// Validates the propagation stamp trailing a transient payload, mirroring
/// `LXStamper.validate_pn_stamp`: the last 32 bytes are the stamp and the
/// transient id is the full hash of the preceding data. Returns the integer
/// part of the stamp's value when it reaches `target_cost`. See
/// [`validate_propagation_stamp_value`] for the LXMF 1.3.1 rules.
pub fn validate_propagation_stamp(transient_data: &[u8], target_cost: u32) -> Option<u32> {
    if target_cost > MAX_STAMP_COST {
        return None;
    }
    validate_propagation_stamp_value(transient_data, cost_from_integer(target_cost))
        .map(|validated| validated.integer_value())
}

/// LXMF 1.3.1+ `validate_pn_stamp` at a fractional cost: the non-expanded
/// workblock first (what LXMF 1.3.2 mines), then the legacy propagation
/// workblock.
pub fn validate_propagation_stamp_value(
    transient_data: &[u8],
    target: StampCost,
) -> Option<ValidatedStamp> {
    if transient_data.len() <= LXMF_OVERHEAD + PROPAGATION_STAMP_SIZE {
        return None;
    }

    let (lxm_data, stamp) = transient_data.split_at(transient_data.len() - PROPAGATION_STAMP_SIZE);
    let transient_id = Sha256::digest(lxm_data);
    validate_against_workblocks(
        transient_id.as_slice(),
        PROPAGATION_WORKBLOCK_EXPAND_ROUNDS,
        stamp,
        target,
    )
}

/// `LXStamper.stamp_workblock`: `expand_rounds` HKDF expansions of 256
/// bytes each, keyed by the material with per-round hashed salts.
pub fn stamp_workblock(material: &[u8], expand_rounds: usize) -> Vec<u8> {
    let mut workblock = Vec::with_capacity(expand_rounds * 256);
    for n in 0..expand_rounds {
        let mut salt_data = Vec::with_capacity(material.len() + 8);
        salt_data.extend_from_slice(material);
        let packed = rmp_serde::to_vec(&n).expect("msgpack encode LXMF stamp workblock round");
        salt_data.extend_from_slice(&packed);
        let salt_hash = Sha256::digest(&salt_data);
        let hk = Hkdf::<Sha256>::new(Some(salt_hash.as_slice()), material);
        let mut okm = [0u8; 256];
        hk.expand(&[], &mut okm).expect("hkdf expand for LXMF stamp workblock");
        workblock.extend_from_slice(&okm);
    }
    workblock
}

/// `LXStamper.stamp_valid`: whether `stamp` reaches `target_cost` against
/// `workblock`.
pub fn stamp_valid(stamp: &[u8], target_cost: u32, workblock: &[u8]) -> bool {
    stamp_value(workblock, stamp) >= target_cost
}

/// `LXStamper.stamp_value`: leading zero bits of `sha256(workblock+stamp)`.
pub fn stamp_value(workblock: &[u8], stamp: &[u8]) -> u32 {
    let mut hasher = Sha256::new();
    hasher.update(workblock);
    hasher.update(stamp);
    stamp_value_from_hash(hasher.finalize().as_slice())
}

fn stamp_value_from_hash(hash: &[u8]) -> u32 {
    let mut value = 0u32;
    for byte in hash {
        if *byte == 0 {
            value += 8;
        } else {
            value += byte.leading_zeros();
            break;
        }
    }
    value
}
