//! Link request stamps (Python `Link.validate_request` and `Link.__initiate`,
//! RNS 1.6.1).
//!
//! A stamped Link request carries no extra bytes: the requester draws X25519
//! keys until the public key, used as the stamp, meets the cost over
//! [`super::link_request_stamp_material`], the destination hash and the
//! requester's Ed25519 verifying key.

#[cfg(doc)]
use super::link_request_stamp_material;
use super::{stamp_valid, stamp_value, StampCost, StampValue};

/// A received Link request's key, judged against one required cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkRequestStamp {
    pub value: StampValue,
    pub valid: bool,
}

/// Values the X25519 key of a Link request to `destination_hash`, as the
/// responder does before it builds the Link.
pub fn check_link_request_stamp(
    destination_hash: &[u8; 16],
    public_key: &[u8; 32],
    verifying_key: &[u8; 32],
    required: StampCost,
) -> LinkRequestStamp {
    let material = super::link_request_stamp_material(destination_hash, verifying_key);
    LinkRequestStamp {
        value: stamp_value(&material, public_key),
        valid: stamp_valid(public_key, required, &material),
    }
}
