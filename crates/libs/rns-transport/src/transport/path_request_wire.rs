//! Path request payloads and their RNS 1.6.1 network stamps (#768 WP1).
//!
//! A 1.6 request is `destination | transport id | tag`, 16 bytes each,
//! optionally followed by the 16-byte stamp extension. Python also accepts
//! the pre-1.6 forms `destination | transport id | tag` with a shorter tag
//! and `destination | tag`; it treats any other length, and anything longer
//! than a stamped request, as a protocol violation.

use rand_core::OsRng;
use rns_core::stamp::{
    check_path_request_stamp, generate_stamp, path_request_extension, path_request_stamp_material,
    PathRequestStamp, PathRequestStampPolicy, StampCost, StampSearch,
    PATH_REQUEST_EXTENSION_LENGTH, PATH_REQUEST_LENGTH, PATH_REQUEST_STAMPED_LENGTH,
    RELAYED_PATH_REQUEST_EXTENSION,
};

use crate::hash::{AddressHash, ADDRESS_HASH_SIZE};

pub type TagBytes = Vec<u8>;

/// `Transport.PR_LEGACY_LENGTH`: a request without a transport id.
const PATH_REQUEST_LEGACY_LENGTH: usize = 2 * ADDRESS_HASH_SIZE;

/// Rounds a path request stamp search may take before the request goes out
/// unstamped: about 70 times the expected work at the 15.8 default.
const MAX_STAMP_ROUNDS: u64 = 1 << 22;

#[derive(Debug, Clone)]
pub struct PathRequest {
    pub destination: AddressHash,
    pub requesting_transport: Option<AddressHash>,
    pub tag_bytes: TagBytes,
    /// The stamp extension as received, forwarded unchanged by a relay.
    pub extension: Option<[u8; PATH_REQUEST_EXTENSION_LENGTH]>,
    /// The extension judged against the receiving node's policy.
    pub stamp: PathRequestStamp,
}

impl PathRequest {
    pub(super) fn decode(data: &[u8], transport_name: &str) -> Option<Self> {
        if data.len() <= ADDRESS_HASH_SIZE {
            log::warn!(
                "tp({}): ignoring malformed path request: no {}",
                transport_name,
                if data.len() < ADDRESS_HASH_SIZE { "destination" } else { "tag" }
            );
            return None;
        }
        let length = data.len();
        if ![PATH_REQUEST_STAMPED_LENGTH, PATH_REQUEST_LENGTH, PATH_REQUEST_LEGACY_LENGTH]
            .contains(&length)
        {
            log::warn!("tp({transport_name}): ignoring path request of invalid size {length}");
            return None;
        }

        let field = |index: usize| {
            let start = index * ADDRESS_HASH_SIZE;
            let mut bytes = [0u8; ADDRESS_HASH_SIZE];
            bytes.copy_from_slice(&data[start..start + ADDRESS_HASH_SIZE]);
            AddressHash::new(bytes)
        };
        let destination = field(0);
        let (requesting_transport, tag_bytes) = if length == PATH_REQUEST_LEGACY_LENGTH {
            (None, field(1).as_slice().into())
        } else {
            (Some(field(1)), field(2).as_slice().into())
        };
        let extension = (length == PATH_REQUEST_STAMPED_LENGTH).then(|| {
            let mut extension = [0u8; PATH_REQUEST_EXTENSION_LENGTH];
            extension.copy_from_slice(&data[PATH_REQUEST_LENGTH..]);
            extension
        });

        Some(Self {
            destination,
            requesting_transport,
            tag_bytes,
            extension,
            stamp: PathRequestStamp::Unstamped,
        })
    }

    /// Judges the extension against `policy` and records the result.
    pub(super) fn judge_stamp(&mut self, policy: &PathRequestStampPolicy) {
        let destination: &[u8; ADDRESS_HASH_SIZE] =
            self.destination.as_slice().try_into().expect("address hash length");
        self.stamp = check_path_request_stamp(
            destination,
            &self.tag_bytes,
            self.extension.as_ref(),
            policy.required,
        );
    }
}

/// How this node stamps and judges path requests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathRequestStampSettings {
    pub policy: PathRequestStampPolicy,
    /// The value own requests are stamped to (`STAMP_PRS` with `PR_VALUE`),
    /// or `None` to send them unstamped.
    pub emission: Option<StampCost>,
}

impl PathRequestStampSettings {
    /// The extension for a request this node originates: a fresh stamp over
    /// `destination` and `tag`, or none if stamping is off or the search
    /// ran too long.
    pub(super) fn own_extension(
        &self,
        destination: &AddressHash,
        tag: &[u8],
    ) -> Option<[u8; PATH_REQUEST_EXTENSION_LENGTH]> {
        let value = self.emission?;
        let destination_bytes: &[u8; ADDRESS_HASH_SIZE] =
            destination.as_slice().try_into().expect("address hash length");
        let material = path_request_stamp_material(destination_bytes, tag);
        match generate_stamp(&material, value, &mut OsRng, Some(MAX_STAMP_ROUNDS), || false) {
            StampSearch::Found { result, .. } => Some(path_request_extension(&result)),
            StampSearch::Cancelled { .. } | StampSearch::RoundLimit { .. } => {
                log::warn!("path request stamp for {destination} not found; sending it unstamped");
                None
            }
        }
    }

    /// The extension a relay forwards: the received one unchanged, or the
    /// relayed marker for an unstamped request while this node stamps.
    pub(super) fn relayed_extension(
        &self,
        received: Option<[u8; PATH_REQUEST_EXTENSION_LENGTH]>,
    ) -> Option<[u8; PATH_REQUEST_EXTENSION_LENGTH]> {
        received.or(self.emission.map(|_| RELAYED_PATH_REQUEST_EXTENSION))
    }
}

#[cfg(test)]
#[path = "path_request_wire_tests.rs"]
mod tests;
