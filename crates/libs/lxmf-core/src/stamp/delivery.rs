//! Delivery stamps, tickets and peering keys — the stamp and ticket members
//! of `LXMF.LXMessage` and the peering-key helpers of `LXMF.LXStamper`.

use alloc::vec::Vec;

use sha2::{Digest, Sha256};

use rns_core::stamp::{StampCost, StampValue, COST_FP};

use super::validation::{cost_from_integer, validate_against_workblocks, ValidatedStamp};
use super::{
    stamp_value, stamp_value_with_prefix, stamp_workblock, MAX_MINEABLE_STAMP_COST, MAX_STAMP_COST,
};

/// `LXStamper.WORKBLOCK_EXPAND_ROUNDS`: the delivery-stamp workblock.
pub const WORKBLOCK_EXPAND_ROUNDS: usize = 3000;

/// `LXStamper.WORKBLOCK_EXPAND_ROUNDS_PEERING`: the peering-key workblock.
pub const PEERING_WORKBLOCK_EXPAND_ROUNDS: usize = 25;

/// `LXMessage.TICKET_LENGTH` (`RNS.Identity.TRUNCATED_HASHLENGTH // 8`).
pub const TICKET_LENGTH: usize = 16;

/// `LXMessage.COST_TICKET`: the stamp value recorded for a message paid by
/// ticket rather than by work — the highest value a 256-bit digest can
/// have, which no mined stamp reaches in practice.
pub const COST_TICKET: u32 = 0x100;

/// `LXMessage.TICKET_EXPIRY`: how long an issued ticket is valid, in seconds.
pub const TICKET_EXPIRY_SECS: u64 = 21 * 24 * 60 * 60;

/// `LXMessage.TICKET_GRACE`: how long past its expiry a ticket is still
/// honoured by its issuer, in seconds.
pub const TICKET_GRACE_SECS: u64 = 5 * 24 * 60 * 60;

/// `LXMessage.TICKET_RENEW`: a ticket with less validity left than this is
/// replaced by a fresh one, in seconds.
pub const TICKET_RENEW_SECS: u64 = 14 * 24 * 60 * 60;

/// `LXMessage.TICKET_INTERVAL`: an issued ticket is re-sent to the same
/// peer at most this often, in seconds.
pub const TICKET_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// How many nonces are tried between two cancellation checks.
const CANCEL_CHECK_MASK: u64 = 0x3ff;

/// The stamp a ticket derives for a message: `truncated_hash(ticket +
/// message_id)` — `LXMessage.get_stamp` when an outbound ticket is held, and
/// what `LXMessage.validate_stamp` compares against each ticket it was given.
pub fn ticket_stamp(ticket: &[u8], message_id: &[u8; 32]) -> Vec<u8> {
    let mut material = Vec::with_capacity(ticket.len() + message_id.len());
    material.extend_from_slice(ticket);
    material.extend_from_slice(message_id);
    Sha256::digest(&material)[..TICKET_LENGTH].to_vec()
}

/// Generates a delivery stamp reaching `stamp_cost` for `message_id`,
/// mirroring `LXStamper.generate_stamp`. Returns `None` when `stamp_cost`
/// is unmineable or the nonce space is exhausted.
pub fn generate_stamp(message_id: &[u8; 32], stamp_cost: u32) -> Option<Vec<u8>> {
    generate_stamp_until_cancelled(message_id, stamp_cost, || false)
}

/// [`generate_stamp`] that gives up as soon as `cancelled` returns `true`.
pub fn generate_stamp_until_cancelled(
    message_id: &[u8; 32],
    stamp_cost: u32,
    cancelled: impl FnMut() -> bool,
) -> Option<Vec<u8>> {
    generate_stamp_with_value_until_cancelled(message_id, stamp_cost, cancelled)
        .map(|(stamp, _value)| stamp)
}

/// [`generate_stamp_until_cancelled`] that also returns the stamp's work
/// value, which `LXStamper.generate_stamp` reports alongside the stamp.
pub fn generate_stamp_with_value_until_cancelled(
    message_id: &[u8; 32],
    stamp_cost: u32,
    cancelled: impl FnMut() -> bool,
) -> Option<(Vec<u8>, u32)> {
    mine(message_id, WORKBLOCK_EXPAND_ROUNDS, stamp_cost, cancelled)
}

/// `LXMessage.validate_stamp`: tickets first, then the workblock. A stamp
/// derived from one of `tickets` is worth [`COST_TICKET`]; otherwise the
/// integer part of the stamp's value is returned when it reaches
/// `target_cost`. See [`validate_stamp_value`] for the LXMF 1.3.1 rules.
pub fn validate_stamp(
    stamp: Option<&[u8]>,
    message_id: &[u8; 32],
    target_cost: u32,
    tickets: &[Vec<u8>],
) -> Option<u32> {
    let stamp = stamp?;

    if tickets.iter().any(|ticket| ticket_stamp(ticket, message_id) == stamp) {
        return Some(COST_TICKET);
    }

    if target_cost > MAX_STAMP_COST {
        return None;
    }
    validate_against_workblocks(
        message_id,
        WORKBLOCK_EXPAND_ROUNDS,
        stamp,
        cost_from_integer(target_cost),
    )
    .map(|validated| validated.integer_value())
}

/// LXMF 1.3.1 `LXMessage.validate_stamp` at a fractional cost: tickets
/// first (worth [`COST_TICKET`]), then the non-expanded workblock, then the
/// delivery workblock.
pub fn validate_stamp_value(
    stamp: Option<&[u8]>,
    message_id: &[u8; 32],
    target: StampCost,
    tickets: &[Vec<u8>],
) -> Option<StampValue> {
    let stamp = stamp?;
    if tickets.iter().any(|ticket| ticket_stamp(ticket, message_id) == stamp) {
        return Some(ticket_value());
    }
    validate_against_workblocks(message_id, WORKBLOCK_EXPAND_ROUNDS, stamp, target)
        .map(|validated| validated.value)
}

/// [`COST_TICKET`] on the fixed-point grid.
fn ticket_value() -> StampValue {
    let all_zero = [0u8; 32];
    let value = rns_core::stamp::value_from_digest(&all_zero);
    debug_assert_eq!(value.fp(), COST_TICKET * COST_FP);
    value
}

/// The work value of a stamp that failed [`validate_stamp`], for reporting
/// how far short of the target it fell.
pub fn invalid_stamp_value(stamp: Option<&[u8]>, message_id: &[u8; 32]) -> Option<u32> {
    let stamp = stamp?;
    let workblock = stamp_workblock(message_id, WORKBLOCK_EXPAND_ROUNDS);
    Some(stamp_value(&workblock, stamp))
}

/// `LXStamper.generate_stamp` with `WORKBLOCK_EXPAND_ROUNDS_PEERING`: the
/// key a propagation node presents to peer with another.
pub fn generate_peering_key(peering_id: &[u8], target_cost: u32) -> Option<Vec<u8>> {
    mine(peering_id, PEERING_WORKBLOCK_EXPAND_ROUNDS, target_cost, || false)
        .map(|(key, _value)| key)
}

/// `LXStamper.validate_peering_key`: the integer part of the key's value
/// when it reaches `target_cost`. See [`validate_peering_key_value`].
pub fn validate_peering_key(
    peering_id: &[u8],
    peering_key: &[u8],
    target_cost: u32,
) -> Option<u32> {
    if target_cost > MAX_STAMP_COST {
        return None;
    }
    validate_peering_key_value(peering_id, peering_key, cost_from_integer(target_cost))
        .map(|validated| validated.integer_value())
}

/// LXMF 1.3.1 `LXStamper.validate_peering_key` at a fractional cost: the
/// non-expanded workblock first, then the peering workblock.
pub fn validate_peering_key_value(
    peering_id: &[u8],
    peering_key: &[u8],
    target: StampCost,
) -> Option<ValidatedStamp> {
    validate_against_workblocks(peering_id, PEERING_WORKBLOCK_EXPAND_ROUNDS, peering_key, target)
}

/// The search every kind shares: an 8-byte little-endian nonce, counted up
/// until `sha256(workblock + nonce)` has `stamp_cost` leading zero bits.
/// Returns the stamp and its value.
fn mine(
    material: &[u8],
    expand_rounds: usize,
    stamp_cost: u32,
    mut cancelled: impl FnMut() -> bool,
) -> Option<(Vec<u8>, u32)> {
    // `COST_TICKET` is `MAX_STAMP_COST`, and a caller reaches this with a cost
    // a peer announced. Admitting it would spend the whole nonce space looking
    // for an all-zero digest, so the sentinel and everything above it fail
    // fast rather than being mined for.
    if stamp_cost > MAX_MINEABLE_STAMP_COST {
        return None;
    }

    let workblock = stamp_workblock(material, expand_rounds);
    let mut workblock_hasher = Sha256::new();
    workblock_hasher.update(&workblock);
    let mut nonce = 0u64;
    loop {
        if nonce & CANCEL_CHECK_MASK == 0 && cancelled() {
            return None;
        }
        let stamp = nonce.to_le_bytes();
        let value = stamp_value_with_prefix(&workblock_hasher, &stamp);
        if value >= stamp_cost {
            return Some((stamp.to_vec(), value));
        }
        nonce = nonce.wrapping_add(1);
        if nonce == 0 {
            return None;
        }
    }
}
