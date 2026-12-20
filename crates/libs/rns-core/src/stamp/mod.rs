//! Reticulum network stamps, ported from Python `RNS.Stamps` (RNS 1.6.1,
//! `cff4d03fdbd6`).
//!
//! RNS 1.6 attaches proof-of-work stamps to announces, path requests and
//! Link requests, and can stamp an Identity's own key. These are **network**
//! stamps and are separate from the LXMF delivery and propagation stamps in
//! `lxmf-wire`: they are 14 bytes, use the stamp material itself as the
//! workblock (no expansion) and are valued on a fractional fixed-point scale.
//!
//! Costs and values are fixed-point numbers with [`COST_FP_BITS`] fractional
//! bits, so `15.8` is carried as `4045 / 256`. A stamp is valid for a cost
//! when `SHA-256(workblock || stamp)`, read as a big-endian integer, is at or
//! below that cost's [`StampTarget`]. Integer costs give the same targets as
//! the older integer scheme (`2^(256 - cost)`).
//!
//! This module holds the shared algorithm only. Announce, path request and
//! Link request framing, enforcement policy and background mining belong to
//! the callers (#768 WP1).

mod announce;
mod link_request;
mod path_request;
mod search;
mod table;
#[cfg(test)]
mod tests;

use alloc::vec::Vec;
use core::fmt;

use sha2::{Digest, Sha256};

pub use announce::{
    check_announce_stamp, AnnounceStamp, AnnounceStampExtension, AnnounceStampPolicy,
    ANNOUNCE_EXTENSION_LENGTH, ANNOUNCE_EXTENSION_MARKER,
};
pub use link_request::{check_link_request_stamp, LinkRequestStamp};
pub use path_request::{
    check_path_request_stamp, path_request_extension, PathRequestStamp, PathRequestStampPolicy,
    PATH_REQUEST_EXTENSION_LENGTH, PATH_REQUEST_LENGTH, PATH_REQUEST_RELAYED_FLAG,
    PATH_REQUEST_STAMPED_FLAG, PATH_REQUEST_STAMPED_LENGTH, RELAYED_PATH_REQUEST_EXTENSION,
};
pub use search::{generate_stamp, generate_stamped_key, StampSearch, StampedKey};
use table::TAB;

/// `RNS.Identity.STAMPLENGTH`: bytes in a detached network stamp.
pub const STAMP_LENGTH: usize = 14;
/// `RNS.Stamps.COST_FP_BITS`: fractional bits of a fixed-point cost or value.
pub const COST_FP_BITS: u32 = 8;
/// `RNS.Stamps.COST_FP`: the fixed-point representation of `1.0`.
pub const COST_FP: u32 = 1 << COST_FP_BITS;
/// `RNS.Stamps.MANTISSA_BITS`.
pub const MANTISSA_BITS: u32 = 33;
/// `RNS.Transport.STAMP_COST_CAP`: the highest cost any stamp can be asked for.
pub const STAMP_COST_CAP: u32 = 100;
/// `RNS.Transport.LINK_COST_CAP`: the highest Link request cost a
/// destination may require.
pub const LINK_COST_CAP: u32 = 40;
/// `RNS.Stamps.TAB_DIGEST`: SHA-256 of the comma-joined decimal table.
pub const TAB_DIGEST_HEX: &str = "55ba3ce1df224895b0dfdc102eb4359fc2f5a7efefee68df0cc90c8a8ac24f48";

const MAX_COST_FP: u32 = STAMP_COST_CAP * COST_FP;
const DIGEST_BITS: u32 = 256;
const TARGET_LENGTH: usize = 33;

/// A stamp cost in fixed point (`1/256` steps), at most [`STAMP_COST_CAP`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StampCost(u16);

impl StampCost {
    pub const ZERO: Self = Self(0);
    /// [`STAMP_COST_CAP`] in fixed point.
    pub const MAX: Self = Self(MAX_COST_FP as u16);
    /// `RNS.Transport.DESTINATION_COST` (23.5): required announce value.
    pub const DESTINATION_COST: Self = Self(6016);
    /// `RNS.Transport.DESTINATION_VALUE` (25.0): value mined for own announces.
    pub const DESTINATION_VALUE: Self = Self(6400);
    /// `RNS.Transport.PR_COST` (15.8): required path request value.
    pub const PATH_REQUEST_COST: Self = Self(4045);
    /// `RNS.Transport.PR_VALUE` (15.8): value mined for own path requests.
    pub const PATH_REQUEST_VALUE: Self = Self(4045);
    /// `RNS.Transport.LR_COST` (12.5): Link request cost when none is announced.
    pub const LINK_REQUEST_COST: Self = Self(3200);

    /// A fixed-point cost, refused above [`STAMP_COST_CAP`].
    pub const fn from_fp(fp: u16) -> Result<Self, StampCostError> {
        if fp as u32 > MAX_COST_FP {
            Err(StampCostError::AboveCap { fp })
        } else {
            Ok(Self(fp))
        }
    }

    /// A fixed-point cost clamped to [`STAMP_COST_CAP`], as Python clamps.
    pub const fn from_fp_saturating(fp: u32) -> Self {
        if fp > MAX_COST_FP {
            Self::MAX
        } else {
            Self(fp as u16)
        }
    }

    /// Python `cost_to_fp`: round half up onto the `1/256` grid and clamp to
    /// `0..=STAMP_COST_CAP`. Python raises for NaN and infinities; so does
    /// this.
    pub fn from_cost(cost: f64) -> Result<Self, StampCostError> {
        if !cost.is_finite() {
            return Err(StampCostError::NotFinite);
        }
        // Same IEEE operations as `math.floor(float(cost) * COST_FP + 0.5)`.
        // Truncation equals floor on the positive range left after clamping.
        let scaled = cost * f64::from(COST_FP) + 0.5;
        let fp = if scaled <= 0.0 {
            0
        } else if scaled >= f64::from(MAX_COST_FP) {
            MAX_COST_FP
        } else {
            scaled as u32
        };
        Ok(Self::from_fp_saturating(fp))
    }

    pub const fn fp(self) -> u16 {
        self.0
    }

    /// Display value; comparisons should use [`Self::fp`].
    pub fn as_f64(self) -> f64 {
        f64::from(self.0) / f64::from(COST_FP)
    }

    /// Python `fp_to_bytes`: `[integer part, fractional part]`.
    ///
    /// Announces carry these two bytes in the opposite order; see #768.
    pub const fn to_bytes(self) -> [u8; 2] {
        fp_to_bytes(self.0)
    }

    /// The highest digest a stamp may hash to and still meet this cost.
    pub fn target(self) -> StampTarget {
        StampTarget::from_cost(self)
    }
}

/// Python `fp_to_bytes` for any 16-bit fixed-point number.
pub const fn fp_to_bytes(fp: u16) -> [u8; 2] {
    fp.to_be_bytes()
}

/// Python `fp_from_bytes`. The result is not capped: callers decide whether
/// a decoded cost above [`STAMP_COST_CAP`] is a format error.
pub const fn fp_from_bytes(bytes: [u8; 2]) -> u16 {
    u16::from_be_bytes(bytes)
}

/// Why a cost cannot be represented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StampCostError {
    NotFinite,
    AboveCap { fp: u16 },
}

impl fmt::Display for StampCostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFinite => formatter.write_str("stamp cost is not a finite number"),
            Self::AboveCap { fp } => {
                write!(formatter, "stamp cost {fp}/{COST_FP} is above the cap of {STAMP_COST_CAP}")
            }
        }
    }
}

impl core::error::Error for StampCostError {}

/// The value a stamp reached, in fixed point, floored onto the `1/256` grid
/// (Python `stamp_value`). An all-zero digest is worth exactly 256.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StampValue(u32);

impl StampValue {
    pub const fn fp(self) -> u32 {
        self.0
    }

    pub fn as_f64(self) -> f64 {
        f64::from(self.0) / f64::from(COST_FP)
    }

    /// Python `cost_int`: the integer part, for legacy display.
    pub const fn integer(self) -> u32 {
        self.0 >> COST_FP_BITS
    }
}

/// Python `target_from_fp`, as a 264-bit big-endian number (the zero cost
/// target is exactly `2^256`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StampTarget([u8; TARGET_LENGTH]);

impl StampTarget {
    fn from_cost(cost: StampCost) -> Self {
        // divmod(256 * COST_FP - fp, COST_FP)
        let remaining = DIGEST_BITS * COST_FP - u32::from(cost.0);
        let exponent = remaining >> COST_FP_BITS;
        let fraction = (remaining & (COST_FP - 1)) as usize;
        // (TAB[f] << i) >> 33 drops no bits: the cap keeps i >= 156.
        let shift = exponent - MANTISSA_BITS;
        let wide = u128::from(TAB[fraction]) << (shift % 8);
        let lowest = TARGET_LENGTH - 1 - (shift / 8) as usize;
        let mut target = [0u8; TARGET_LENGTH];
        for (offset, byte) in wide.to_le_bytes().iter().take(6).enumerate() {
            target[lowest - offset] = *byte;
        }
        Self(target)
    }

    pub const fn to_bytes(self) -> [u8; TARGET_LENGTH] {
        self.0
    }

    /// Whether `digest`, read as a big-endian integer, is at or below the
    /// target.
    pub fn is_met_by(&self, digest: &[u8; 32]) -> bool {
        let mut widened = [0u8; TARGET_LENGTH];
        widened[1..].copy_from_slice(digest);
        widened <= self.0
    }
}

/// `RNS.Identity.full_hash(workblock + stamp)`.
pub fn stamp_digest(workblock: &[u8], stamp: &[u8]) -> [u8; 32] {
    Sha256::new().chain_update(workblock).chain_update(stamp).finalize().into()
}

/// Python `stamp_valid(stamp, target_cost, workblock)`.
pub fn stamp_valid(stamp: &[u8], cost: StampCost, workblock: &[u8]) -> bool {
    cost.target().is_met_by(&stamp_digest(workblock, stamp))
}

/// Python `stamp_value(workblock, stamp)`.
pub fn stamp_value(workblock: &[u8], stamp: &[u8]) -> StampValue {
    value_from_digest(&stamp_digest(workblock, stamp))
}

/// Python `stamp_value_legacy`: leading zero bits only.
pub fn stamp_value_legacy(workblock: &[u8], stamp: &[u8]) -> u32 {
    leading_zero_bits(&stamp_digest(workblock, stamp))
}

/// The fractional value of an already computed stamp digest.
pub fn value_from_digest(digest: &[u8; 32]) -> StampValue {
    let leading_zeros = leading_zero_bits(digest);
    if leading_zeros == DIGEST_BITS {
        return StampValue(DIGEST_BITS << COST_FP_BITS);
    }
    // Top MANTISSA_BITS + 1 bits from the leading one down, zero-filled past
    // the end of the digest as Python's left shift does.
    let mut padded = [0u8; 40];
    padded[..32].copy_from_slice(digest);
    let start = (leading_zeros / 8) as usize;
    let mut window = [0u8; 8];
    window.copy_from_slice(&padded[start..start + 8]);
    let normalized = u64::from_be_bytes(window) << (leading_zeros % 8);
    let mantissa = normalized >> (u64::BITS - (MANTISSA_BITS + 1));
    // bisect_right(TAB, mantissa); at most 256, so it fits the subtraction.
    let climb = TAB.partition_point(|entry| *entry <= mantissa) as u32;
    StampValue(((leading_zeros + 1) << COST_FP_BITS) - climb)
}

fn leading_zero_bits(digest: &[u8; 32]) -> u32 {
    let mut count = 0;
    for byte in digest {
        count += byte.leading_zeros();
        if *byte != 0 {
            break;
        }
    }
    count
}

/// Python `Identity.get_value()`: the X25519 public key is the stamp and the
/// Ed25519 verifying key is the material.
pub fn identity_value(public_key: &[u8; 32], verifying_key: &[u8; 32]) -> StampValue {
    stamp_value(verifying_key, public_key)
}

/// `Destination.stamp_material()`: what an announce stamp is mined over.
/// `public_key` is the 64-byte announced key (X25519 then Ed25519).
pub fn announce_stamp_material(
    destination_hash: &[u8; 16],
    public_key: &[u8; 64],
    name_hash: &[u8; 10],
) -> Vec<u8> {
    let mut material = Vec::with_capacity(16 + 64 + 10);
    material.extend_from_slice(destination_hash);
    material.extend_from_slice(public_key);
    material.extend_from_slice(name_hash);
    material
}

/// `Transport.pr_stamp_material()`: what a path request stamp is mined over.
pub fn path_request_stamp_material(destination_hash: &[u8; 16], tag: &[u8]) -> Vec<u8> {
    let mut material = Vec::with_capacity(16 + tag.len());
    material.extend_from_slice(destination_hash);
    material.extend_from_slice(tag);
    material
}

/// `Link.stamp_material`: a Link request's X25519 key is stamped over the
/// destination hash and the requester's Ed25519 verifying key.
pub fn link_request_stamp_material(
    destination_hash: &[u8; 16],
    verifying_key: &[u8; 32],
) -> Vec<u8> {
    let mut material = Vec::with_capacity(16 + 32);
    material.extend_from_slice(destination_hash);
    material.extend_from_slice(verifying_key);
    material
}
