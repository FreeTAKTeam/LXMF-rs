//! LXMF stamp mining at fractional costs.
//!
//! LXMF 1.3.2 (`cabeb74`) mines over the non-expanded workblock, but every
//! LXMF validator from 1.3.1 on still accepts the expanded workblocks
//! (`*_LEGACY`), and LXMF 1.2.x and 0.9.x accept only those. Rust therefore
//! keeps mining over the expanded workblock of each stamp kind, so its stamps
//! pass both the current reference and older peers, and mines to the exact
//! fractional target (`RNS.Stamps.target_from_fp`) a peer announces. Switch
//! to the non-expanded workblock once upstream drops the legacy check.

use alloc::vec::Vec;

use rns_core::stamp::{value_from_digest, StampCost, StampValue};
use sha2::{Digest, Sha256};

use super::validation::cost_from_integer;
use super::{stamp_workblock, MAX_MINEABLE_STAMP_COST};

/// How many nonces are tried between two cancellation checks.
const CANCEL_CHECK_MASK: u64 = 0x3ff;

/// Length of the nonce written at the start of every mined stamp.
const NONCE_LENGTH: usize = 8;

/// A whole-number cost as the fixed-point cost to mine for, or `None` when it
/// cannot be mined. Costs above `RNS.Transport.STAMP_COST_CAP` clamp to it,
/// as Python's `cost_to_fp` does on both the mining and validating side.
pub(super) fn mineable_cost(stamp_cost: u32) -> Option<StampCost> {
    (stamp_cost <= MAX_MINEABLE_STAMP_COST).then(|| cost_from_integer(stamp_cost))
}

/// Searches for a `size`-byte stamp whose `SHA-256(workblock ‖ stamp)` meets
/// `cost`, where the workblock is `material` expanded by `expand_rounds`: an
/// 8-byte little-endian nonce, counted up, followed by zero bytes. Returns the
/// stamp and its value, or `None` when cancelled or when the nonce space runs
/// out, which is unreachable for costs up to the cap.
pub(super) fn mine(
    material: &[u8],
    expand_rounds: usize,
    cost: StampCost,
    size: usize,
    mut cancelled: impl FnMut() -> bool,
) -> Option<(Vec<u8>, StampValue)> {
    let size = size.max(NONCE_LENGTH);
    let target = cost.target();
    let workblock = stamp_workblock(material, expand_rounds);
    let prefix = Sha256::new_with_prefix(&workblock);
    let mut stamp = alloc::vec![0u8; size];
    let mut nonce = 0u64;
    loop {
        if nonce & CANCEL_CHECK_MASK == 0 && cancelled() {
            return None;
        }
        stamp[..NONCE_LENGTH].copy_from_slice(&nonce.to_le_bytes());
        let digest: [u8; 32] = prefix.clone().chain_update(&stamp).finalize().into();
        if target.is_met_by(&digest) {
            return Some((stamp, value_from_digest(&digest)));
        }
        nonce = nonce.wrapping_add(1);
        if nonce == 0 {
            return None;
        }
    }
}
