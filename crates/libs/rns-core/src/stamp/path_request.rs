//! The path request stamp extension (Python `Transport.request_path` and
//! `Transport.inbound`, RNS 1.6.1).
//!
//! From 1.6.0 a path request is `destination | transport id | tag`, 16 bytes
//! each. A stamped request appends 16 more bytes:
//!
//! | Bytes | Field |
//! | --- | --- |
//! | 1 | marker `0xC1` |
//! | 1 | flags: `0x00` stamped by its origin, `0xFF` relayed unstamped |
//! | 14 | stamp over [`super::path_request_stamp_material`] |
//!
//! A relay that forwards an unstamped request while it stamps its own adds
//! the `0xFF` flag and an all-zero stamp, so the next stamp-aware node can
//! tell "relayed from an old node" from "never stamped".

use super::announce::ANNOUNCE_EXTENSION_MARKER;
#[cfg(doc)]
use super::path_request_stamp_material;
use super::{stamp_valid, stamp_value, StampCost, StampValue, STAMP_LENGTH};

/// Bytes in one path request field (destination, transport id or tag).
const FIELD_LENGTH: usize = 16;
/// `Transport.PR_LENGTH`: an unstamped 1.6 request.
pub const PATH_REQUEST_LENGTH: usize = 3 * FIELD_LENGTH;
/// `Transport.PR_EXT_PAYLOADLENGTH`.
pub const PATH_REQUEST_EXTENSION_LENGTH: usize = 2 + STAMP_LENGTH;
/// `Transport.PR_STAMPED_LENGTH`: the longest request Python accepts.
pub const PATH_REQUEST_STAMPED_LENGTH: usize = PATH_REQUEST_LENGTH + PATH_REQUEST_EXTENSION_LENGTH;
/// Flag of an extension the requester stamped itself.
pub const PATH_REQUEST_STAMPED_FLAG: u8 = 0x00;
/// Flag a stamping relay puts on a request it forwards unstamped.
pub const PATH_REQUEST_RELAYED_FLAG: u8 = 0xFF;

/// The extension a requester appends with its own stamp.
pub fn path_request_extension(stamp: &[u8; STAMP_LENGTH]) -> [u8; PATH_REQUEST_EXTENSION_LENGTH] {
    let mut out = [0u8; PATH_REQUEST_EXTENSION_LENGTH];
    out[0] = ANNOUNCE_EXTENSION_MARKER;
    out[1] = PATH_REQUEST_STAMPED_FLAG;
    out[2..].copy_from_slice(stamp);
    out
}

/// The extension a stamping relay appends to a request that arrived
/// unstamped: the relayed flag and an all-zero stamp.
pub const RELAYED_PATH_REQUEST_EXTENSION: [u8; PATH_REQUEST_EXTENSION_LENGTH] = {
    let mut out = [0u8; PATH_REQUEST_EXTENSION_LENGTH];
    out[0] = ANNOUNCE_EXTENSION_MARKER;
    out[1] = PATH_REQUEST_RELAYED_FLAG;
    out
};

/// What a received path request carries, judged against one required cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathRequestStamp {
    /// No extension: a pre-1.6 or non-stamping requester.
    #[default]
    Unstamped,
    /// An extension without the `0xC1` marker.
    Unrecognized,
    /// The relayed flag on a stamp that does not meet the cost: forwarded by
    /// a stamping relay from a node that did not stamp.
    Relayed,
    /// A stamp that misses the required cost.
    Insufficient { value: StampValue },
    /// A stamp that meets the required cost.
    Valid { value: StampValue },
}

impl PathRequestStamp {
    pub fn is_valid(&self) -> bool {
        matches!(self, Self::Valid { .. })
    }

    /// The stamp value, when a stamp was judged.
    pub fn value(&self) -> Option<StampValue> {
        match self {
            Self::Insufficient { value } | Self::Valid { value } => Some(*value),
            Self::Unstamped | Self::Unrecognized | Self::Relayed => None,
        }
    }
}

/// How a node treats received path request stamps: the required cost
/// (`pr_cost`, default 15.8) and whether requests without a valid stamp are
/// dropped (`STAMPS_ENFORCED`, off in RNS 1.6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathRequestStampPolicy {
    pub required: StampCost,
    pub enforced: bool,
}

impl Default for PathRequestStampPolicy {
    fn default() -> Self {
        Self { required: StampCost::PATH_REQUEST_COST, enforced: false }
    }
}

impl PathRequestStampPolicy {
    /// Whether a request with this stamp may be processed further.
    pub fn admits(&self, stamp: &PathRequestStamp) -> bool {
        !self.enforced || stamp.is_valid()
    }
}

/// Judges the extension of a path request for `destination_hash` and `tag`
/// as Python does: the stamp is checked whatever the flag says, and the
/// relayed flag only explains a stamp that fails.
pub fn check_path_request_stamp(
    destination_hash: &[u8; 16],
    tag: &[u8],
    extension: Option<&[u8; PATH_REQUEST_EXTENSION_LENGTH]>,
    required: StampCost,
) -> PathRequestStamp {
    let Some(extension) = extension else {
        return PathRequestStamp::Unstamped;
    };
    if extension[0] != ANNOUNCE_EXTENSION_MARKER {
        return PathRequestStamp::Unrecognized;
    }
    let stamp = &extension[2..];
    let material = super::path_request_stamp_material(destination_hash, tag);
    let value = stamp_value(&material, stamp);
    if stamp_valid(stamp, required, &material) {
        PathRequestStamp::Valid { value }
    } else if extension[1] == PATH_REQUEST_RELAYED_FLAG {
        PathRequestStamp::Relayed
    } else {
        PathRequestStamp::Insufficient { value }
    }
}
