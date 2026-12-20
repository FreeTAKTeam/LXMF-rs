//! The announce stamp extension (Python `Destination.announce` and
//! `Identity.validate_announce`, RNS 1.6.1).
//!
//! A stamped announce ends its signed `app_data` with 18 bytes:
//!
//! | Bytes | Field |
//! | --- | --- |
//! | 1 | marker `0xC1` (never a msgpack object boundary) |
//! | 1 | flags, reserved (emitted as 0, not checked on ingest) |
//! | 14 | stamp over [`super::announce_stamp_material`] |
//! | 1 | Link request cost, fractional byte |
//! | 1 | Link request cost, integer byte; bit 7 reserved |
//!
//! The Link cost bytes are in the opposite order to Python `fp_to_bytes`.

#[cfg(doc)]
use super::announce_stamp_material;
use super::{fp_from_bytes, stamp_valid, stamp_value, StampCost, StampValue, STAMP_LENGTH};

/// `RNS.Identity.EXTPAYLOADMARKER`.
pub const ANNOUNCE_EXTENSION_MARKER: u8 = 0xC1;
/// `RNS.Identity.EXTPAYLOADLENGTH`.
pub const ANNOUNCE_EXTENSION_LENGTH: usize = 2 + STAMP_LENGTH + 2;

const RESERVED_COST_BIT: u8 = 0x80;

/// The decoded 18-byte trailer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnnounceStampExtension {
    pub flags: u8,
    pub stamp: [u8; STAMP_LENGTH],
    pub link_cost: StampCost,
}

impl AnnounceStampExtension {
    /// Encodes the trailer as `Destination.announce` appends it.
    pub fn to_bytes(&self) -> [u8; ANNOUNCE_EXTENSION_LENGTH] {
        let cost = self.link_cost.to_bytes();
        let mut out = [0u8; ANNOUNCE_EXTENSION_LENGTH];
        out[0] = ANNOUNCE_EXTENSION_MARKER;
        out[1] = self.flags;
        out[2..2 + STAMP_LENGTH].copy_from_slice(&self.stamp);
        out[ANNOUNCE_EXTENSION_LENGTH - 2] = cost[1];
        out[ANNOUNCE_EXTENSION_LENGTH - 1] = cost[0];
        out
    }

    /// Reads a trailer from the end of `app_data`, as Python does: too short,
    /// a missing marker, the reserved cost bit or a Link cost above the cap
    /// all mean "not stamped", never an error.
    pub fn from_app_data(app_data: &[u8]) -> Option<Self> {
        let start = app_data.len().checked_sub(ANNOUNCE_EXTENSION_LENGTH)?;
        let trailer = &app_data[start..];
        let anchor = trailer[ANNOUNCE_EXTENSION_LENGTH - 1];
        if trailer[0] != ANNOUNCE_EXTENSION_MARKER || anchor & RESERVED_COST_BIT != 0 {
            return None;
        }
        let fp =
            fp_from_bytes([anchor & !RESERVED_COST_BIT, trailer[ANNOUNCE_EXTENSION_LENGTH - 2]]);
        let link_cost = StampCost::from_fp(fp).ok()?;
        let mut stamp = [0u8; STAMP_LENGTH];
        stamp.copy_from_slice(&trailer[2..2 + STAMP_LENGTH]);
        Some(Self { flags: trailer[1], stamp, link_cost })
    }
}

/// What a received announce carries, judged against one required cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnnounceStamp {
    /// No recognised trailer; `app_data` is left whole.
    #[default]
    Unstamped,
    /// A trailer whose stamp misses the required cost. Python keeps the
    /// trailer in `app_data` and does not record the Link cost.
    Insufficient { stamp: [u8; STAMP_LENGTH], value: StampValue },
    /// A trailer whose stamp meets the required cost; it is removed from
    /// `app_data`.
    Valid { stamp: [u8; STAMP_LENGTH], value: StampValue, link_cost: StampCost },
}

impl AnnounceStamp {
    /// The stamp value, when a trailer was present.
    pub fn value(&self) -> Option<StampValue> {
        match self {
            Self::Unstamped => None,
            Self::Insufficient { value, .. } | Self::Valid { value, .. } => Some(*value),
        }
    }

    /// The announced Link request cost, recorded only for a valid stamp.
    pub fn link_cost(&self) -> Option<StampCost> {
        match self {
            Self::Valid { link_cost, .. } => Some(*link_cost),
            Self::Unstamped | Self::Insufficient { .. } => None,
        }
    }

    pub fn is_valid(&self) -> bool {
        matches!(self, Self::Valid { .. })
    }
}

/// How a node treats received announce stamps: the required cost
/// (`destination_cost`, default 23.5) and whether announces without a valid
/// stamp are dropped (`STAMPS_ENFORCED`, off in RNS 1.6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnnounceStampPolicy {
    pub required: StampCost,
    pub enforced: bool,
}

impl Default for AnnounceStampPolicy {
    fn default() -> Self {
        Self { required: StampCost::DESTINATION_COST, enforced: false }
    }
}

impl AnnounceStampPolicy {
    /// Whether an announce with this stamp may be processed further.
    pub fn admits(&self, stamp: &AnnounceStamp) -> bool {
        !self.enforced || stamp.is_valid()
    }
}

/// Judges the trailer of an announce whose signature already verified over
/// the whole `app_data`, and returns the `app_data` Python would remember:
/// without the trailer when the stamp is valid, unchanged otherwise.
///
/// `material` is [`announce_stamp_material`]: destination hash, the 64-byte
/// announced public key and the name hash.
pub fn check_announce_stamp<'a>(
    material: &[u8],
    app_data: &'a [u8],
    required: StampCost,
) -> (AnnounceStamp, &'a [u8]) {
    let Some(extension) = AnnounceStampExtension::from_app_data(app_data) else {
        return (AnnounceStamp::Unstamped, app_data);
    };
    let value = stamp_value(material, &extension.stamp);
    if stamp_valid(&extension.stamp, required, material) {
        let stripped = &app_data[..app_data.len() - ANNOUNCE_EXTENSION_LENGTH];
        let stamp =
            AnnounceStamp::Valid { stamp: extension.stamp, value, link_cost: extension.link_cost };
        (stamp, stripped)
    } else {
        (AnnounceStamp::Insufficient { stamp: extension.stamp, value }, app_data)
    }
}
