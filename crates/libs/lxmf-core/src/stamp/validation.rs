//! LXMF 1.3.1 stamp validation, shared by delivery stamps, propagation stamps
//! and peering keys.
//!
//! LXMF 1.3.1 values stamps with the RNS 1.6 fractional primitive
//! (`RNS.Stamps.stamp_valid` / `stamp_value`): a stamp meets a cost when
//! `SHA-256(workblock ‖ stamp)` is at or below the cost's target, and its
//! value is a fixed-point number on a `1/256` grid. For whole costs the
//! target is `2^(256 - cost)`, which is what leading-zero counting checked,
//! so integer costs keep their meaning.
//!
//! During the upstream transition (LXMF `fbcb642`, "Transitionally accept
//! both non-expanded and expanded workblock stamps") every validator first
//! tries the non-expanded workblock, which is the stamp material itself, and
//! only then the expanded one. LXMF 1.3.2 (`cabeb74`) mines over the
//! non-expanded workblock, and so does Rust (see `mining`); the expanded
//! check stays for stamps from LXMF 1.3.1 and earlier.

use rns_core::stamp::{stamp_digest, value_from_digest, StampCost, StampValue, COST_FP};

use super::stamp_workblock;

/// Which workblock a stamp met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StampWorkblock {
    /// The stamp material itself (`stamp_workblock(..., no_expand=True)`).
    NonExpanded,
    /// The HKDF-expanded workblock of the stamp kind.
    Expanded,
}

/// A stamp that met its cost: its fractional value and the workblock it met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidatedStamp {
    pub value: StampValue,
    pub workblock: StampWorkblock,
}

impl ValidatedStamp {
    /// The integer part of the value (Python `cost_int`), which for a valid
    /// stamp equals the leading zero bits that earlier LXMF counted.
    pub const fn integer_value(&self) -> u32 {
        self.value.integer()
    }
}

/// A whole-number cost as the fixed-point cost Python 1.3.1 compares with.
/// Like `cost_to_fp`, costs above `RNS.Transport.STAMP_COST_CAP` clamp to it.
pub fn cost_from_integer(cost: u32) -> StampCost {
    StampCost::from_fp_saturating(cost.saturating_mul(COST_FP))
}

/// The LXMF 1.3.1 check: the non-expanded workblock first, then the workblock
/// expanded by `expand_rounds`. `None` when the stamp meets neither.
pub fn validate_against_workblocks(
    material: &[u8],
    expand_rounds: usize,
    stamp: &[u8],
    cost: StampCost,
) -> Option<ValidatedStamp> {
    let target = cost.target();

    let digest = stamp_digest(material, stamp);
    if target.is_met_by(&digest) {
        return Some(ValidatedStamp {
            value: value_from_digest(&digest),
            workblock: StampWorkblock::NonExpanded,
        });
    }

    let workblock = stamp_workblock(material, expand_rounds);
    let digest = stamp_digest(&workblock, stamp);
    target.is_met_by(&digest).then(|| ValidatedStamp {
        value: value_from_digest(&digest),
        workblock: StampWorkblock::Expanded,
    })
}
