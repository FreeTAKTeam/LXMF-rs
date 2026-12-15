use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use tokio::time::{Duration, Instant};

use bzip2::read::BzDecoder;
use bzip2::write::BzEncoder;
use bzip2::Compression;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use sha2::Digest;

use crate::crypt::fernet::{FERNET_MAX_PADDING_SIZE, FERNET_OVERHEAD_SIZE};
use crate::destination::link::Link;
use crate::error::RnsError;
use crate::hash::{AddressHash, Hash, ADDRESS_HASH_SIZE, HASH_SIZE};
use crate::packet::DestinationType;
use crate::packet::{Header, Packet, PacketContext, PacketDataBuffer, PacketType, PACKET_MDU};

/// Fragments requested per round at the start of a transfer.
///
/// This is the *initial* window, not a fixed one — it grows toward
/// [`WINDOW_MAX_SLOW`] as rounds complete and further to [`WINDOW_MAX_FAST`]
/// on a link measured fast enough to justify it, and shrinks again on a
/// timeout. The whole ladder is the reference's (`RNS/Resource.py`).
pub const WINDOW: usize = 4;
/// The window never shrinks below this, however bad the link gets.
pub const WINDOW_MIN: usize = 2;
/// The ceiling a transfer starts with, before the link has been measured.
pub const WINDOW_MAX_SLOW: usize = 10;
/// The ceiling adopted after [`VERY_SLOW_RATE_THRESHOLD`] consecutive rounds
/// below [`RATE_VERY_SLOW`] — asking for more than this on such a link just
/// builds a queue of fragments that time out.
pub const WINDOW_MAX_VERY_SLOW: usize = 4;
/// The ceiling adopted after [`FAST_RATE_THRESHOLD`] consecutive rounds above
/// [`RATE_FAST`].
///
/// **Also the global maximum, and that is load-bearing.** A sending peer
/// keeps its serving window anchored `WINDOW_MAX` fragments behind the
/// hashmap frontier (`receiver_min_consecutive_height = max(part_index - 1 -
/// WINDOW_MAX, 0)`, `RNS/Resource.py`), so a receiver that asked for more
/// than this in one round would be asking for fragments the sender has
/// already stopped serving — and it drops them silently. Raising this
/// without the sender agreeing re-creates the stall it was raised to fix.
pub const WINDOW_MAX_FAST: usize = 75;
/// How far the window and its floor may drift apart. Once the gap exceeds
/// this, growing the window also raises the floor, so a link that has proven
/// itself does not fall all the way back on a single timeout.
pub const WINDOW_FLEXIBILITY: usize = 4;
/// Consecutive fast rounds required before the fast ceiling is unlocked.
/// Defined relative to the slow ceiling exactly as the reference does, so
/// the two cannot drift apart.
pub const FAST_RATE_THRESHOLD: u32 = (WINDOW_MAX_SLOW - WINDOW - 2) as u32;
/// Consecutive very-slow rounds required before the window is capped down.
pub const VERY_SLOW_RATE_THRESHOLD: u32 = 2;
/// 50 kbit/s, in bytes per second — above this a link is treated as fast.
pub const RATE_FAST: f64 = (50 * 1000) as f64 / 8.0;
/// 2 kbit/s, in bytes per second — below this a link is treated as very slow.
pub const RATE_VERY_SLOW: f64 = (2 * 1000) as f64 / 8.0;
pub const MAPHASH_LEN: usize = 4;
pub const RANDOM_HASH_SIZE: usize = 4;
pub const ADVERTISEMENT_OVERHEAD: usize = 134;
const HEADER_MINSIZE: usize = 2 + 1 + ADDRESS_HASH_SIZE;
const HEADER_MAXSIZE: usize = 2 + 1 + (ADDRESS_HASH_SIZE * 2);
const IFAC_MIN_SIZE: usize = 1;
const RETICULUM_MTU: usize = PACKET_MDU + HEADER_MAXSIZE + IFAC_MIN_SIZE;
pub(crate) const DEFAULT_RESOURCE_INTERFACE_MTU: usize = RETICULUM_MTU;
pub const LINK_PACKET_MDU: usize =
    ((RETICULUM_MTU - IFAC_MIN_SIZE - HEADER_MINSIZE - FERNET_OVERHEAD_SIZE)
        / FERNET_MAX_PADDING_SIZE)
        * FERNET_MAX_PADDING_SIZE
        - 1;
pub const HASHMAP_MAX_LEN: usize =
    (LINK_PACKET_MDU.saturating_sub(ADVERTISEMENT_OVERHEAD)) / MAPHASH_LEN;
/// Sender-side serving window guard from Reticulum 1.4.2. The receiver may
/// request hashes from this moving window, not from the whole resource.
pub const COLLISION_GUARD_SIZE: usize = 2 * WINDOW_MAX_FAST + HASHMAP_MAX_LEN;

const FLAG_ENCRYPTED: u8 = 0x01;
const FLAG_COMPRESSED: u8 = 0x02;
const FLAG_SPLIT: u8 = 0x04;
const FLAG_REQUEST: u8 = 0x08;
const FLAG_RESPONSE: u8 = 0x10;
const FLAG_METADATA: u8 = 0x20;

const METADATA_MAX_SIZE: usize = 16 * 1024 * 1024 - 1;
const AUTO_COMPRESS_MAX_SIZE: usize = 64 * 1024 * 1024;
pub const MAX_EFFICIENT_SIZE: usize = 1024 * 1024 - 1;
const MAX_INBOUND_RESOURCE_TRANSFER_SIZE: u64 = AUTO_COMPRESS_MAX_SIZE as u64;
const MAX_INBOUND_RESOURCE_PARTS: u64 = 8_192;
pub const DEFAULT_RESOURCE_RETRY_INTERVAL_SECS: u64 = 2;
pub const DEFAULT_RESOURCE_MAX_RETRIES: u8 = 16;
const DEFAULT_RESOURCE_MAX_ADV_RETRIES: u8 = 4;

/// Fragment payload size for a link of `link_mtu`.
///
/// This used to return `PACKET_MDU` (464) for *any* MTU at or above the
/// legacy 500, so a larger MTU could only ever make fragments smaller (for
/// LoRa), never bigger — pinning every transfer to 464-byte fragments even
/// on a gigabit TCP path. The reference derives it the same way this now
/// does (`RNS/Resource.py`: `sdu = link.mtu - HEADER_MAXSIZE - IFAC_MIN_SIZE`),
/// which is what lets it move ~8 KB fragments over a link that negotiated
/// 8192 instead of ~17x as many 464-byte ones.
pub(crate) fn resource_packet_mdu_for_mtu(link_mtu: usize) -> Result<usize, RnsError> {
    link_mtu
        .checked_sub(HEADER_MAXSIZE + IFAC_MIN_SIZE)
        .filter(|mdu| *mdu > 0)
        .ok_or(RnsError::InvalidArgument)
}

fn resource_hashmap_segment_len_for_mtu(interface_mtu: usize) -> Result<usize, RnsError> {
    let encrypted_control_mdu = if interface_mtu >= DEFAULT_RESOURCE_INTERFACE_MTU {
        LINK_PACKET_MDU
    } else {
        let payload_capacity = interface_mtu
            .checked_sub(IFAC_MIN_SIZE + HEADER_MINSIZE + FERNET_OVERHEAD_SIZE)
            .ok_or(RnsError::InvalidArgument)?;
        (payload_capacity / FERNET_MAX_PADDING_SIZE)
            .checked_mul(FERNET_MAX_PADDING_SIZE)
            .and_then(|value| value.checked_sub(1))
            .ok_or(RnsError::InvalidArgument)?
    };
    encrypted_control_mdu
        .checked_sub(ADVERTISEMENT_OVERHEAD)
        .map(|available| available / MAPHASH_LEN)
        .filter(|entries| *entries > 0)
        .ok_or(RnsError::InvalidArgument)
}

/// Exponentially weighted moving average: alpha = 7/8.
pub(crate) fn ewma(old: Duration, sample: Duration) -> Duration {
    let micros =
        (old.as_micros() as u64).saturating_mul(7).saturating_add(sample.as_micros() as u64) / 8;
    Duration::from_micros(micros)
}

/// Per-link adaptive statistics used to decide when to re-request lost fragments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinkStats {
    /// EWMA of round-trip time (request → part arrival).
    pub(crate) rtt: Duration,
    /// EWMA of inter-arrival interval between consecutive received parts.
    pub(crate) arrival_interval: Duration,
    pub(crate) last_arrival: Option<Instant>,
    /// The window the most recent inbound resource on this link finished on.
    ///
    /// The reference keeps the same thing on the Link itself
    /// (`Link.resource_concluded` stores `resource.window`, and a new inbound
    /// Resource restores it: `previous_window = resource.link
    /// .get_last_resource_window()`, `RNS/Resource.py`). Without it every
    /// resource re-learns a link the previous one just measured — and a file
    /// large enough to be split is many resources, not one. A 46 MB transfer
    /// arrives as 45 segments, so the ladder was restarting from `WINDOW`
    /// forty-five times and spending most of each segment climbing.
    pub(crate) last_window: Option<usize>,
}

impl LinkStats {
    pub(crate) fn new() -> Self {
        Self {
            rtt: Duration::from_millis(500),
            arrival_interval: Duration::from_millis(100),
            last_arrival: None,
            last_window: None,
        }
    }

    pub(crate) fn update_rtt(&mut self, sample: Duration) {
        self.rtt = ewma(self.rtt, sample);
    }

    pub(crate) fn record_arrival(&mut self, now: Instant) {
        if let Some(last) = self.last_arrival {
            self.arrival_interval = ewma(self.arrival_interval, now.duration_since(last));
        }
        self.last_arrival = Some(now);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceStatus {
    None,
    Advertised,
    Transferring,
    AwaitingProof,
    Complete,
    Failed,
}

impl ResourceStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Complete | Self::Failed)
    }

    fn accepts_transfer_activity(self) -> bool {
        matches!(self, Self::Advertised | Self::Transferring | Self::AwaitingProof)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceAdvertisement {
    pub transfer_size: u64,
    pub data_size: u64,
    pub parts: u32,
    pub hash: Hash,
    pub random_hash: [u8; RANDOM_HASH_SIZE],
    pub original_hash: Hash,
    pub segment_index: u32,
    pub total_segments: u32,
    pub request_id: Option<ByteBuf>,
    pub flags: u8,
    pub hashmap: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ResourceEvent {
    pub hash: Hash,
    pub link_id: AddressHash,
    pub kind: ResourceEventKind,
}

/// Resource transfer event emitted by `ResourceManager`.
///
/// Downstream consumers should include a catch-all match arm. New terminal
/// variants may be added when previously silent failure classes become
/// operator-visible.
#[derive(Debug, Clone)]
pub enum ResourceEventKind {
    Progress(ResourceProgress),
    /// One segment of a split resource completed and was accepted into the
    /// ordered assembly. The final segment is followed by `Complete`.
    SegmentComplete(ResourceSegmentProgress),
    Complete(ResourceComplete),
    /// Inbound transfer failed before completion. This variant was added for
    /// issue #369 diagnostics and is an intentional public event surface change.
    InboundFailed(ResourceFailure),
    OutboundComplete,
    /// Outbound transfer stopped unsuccessfully. This intentionally does not
    /// imply a timeout: dispatch, Link teardown, retry exhaustion, and lazy
    /// split-segment construction can all terminate with this variant.
    OutboundFailed,
    /// The remote receiver rejected the outbound resource. Reticulum uses
    /// `RESOURCE_RCL` for this terminal outcome; it is distinct from a local
    /// cancellation and from a transfer that failed after starting.
    OutboundRejected,
    OutboundCancelled,
}

#[derive(Debug, Clone)]
pub struct ResourceProgress {
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub received_parts: usize,
    pub total_parts: usize,
}

#[derive(Debug, Clone)]
pub struct ResourceFailure {
    pub reason: String,
    pub progress: ResourceProgress,
}

#[derive(Debug, Clone)]
pub struct ResourceComplete {
    pub data: Vec<u8>,
    pub metadata: Option<Vec<u8>>,
    pub request_id: Option<Vec<u8>>,
    pub is_request: bool,
    pub is_response: bool,
    /// The link's last heard signal when the transfer completed.
    pub signal: Option<crate::transport::PacketSignal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceSegmentProgress {
    pub original_hash: Hash,
    pub segment_index: u32,
    pub total_segments: u32,
    pub total_data_size: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct ResourceAdvertisementFrame {
    #[serde(rename = "t")]
    transfer_size: u64,
    #[serde(rename = "d")]
    data_size: u64,
    #[serde(rename = "n")]
    parts: u32,
    #[serde(rename = "h", with = "serde_bytes")]
    hash: Vec<u8>,
    #[serde(rename = "r", with = "serde_bytes")]
    random_hash: Vec<u8>,
    #[serde(rename = "o", with = "serde_bytes")]
    original_hash: Vec<u8>,
    #[serde(rename = "i")]
    segment_index: u32,
    #[serde(rename = "l")]
    total_segments: u32,
    #[serde(rename = "q")]
    request_id: Option<ByteBuf>,
    #[serde(rename = "f")]
    flags: u8,
    #[serde(rename = "m", with = "serde_bytes")]
    hashmap: Vec<u8>,
}

impl ResourceAdvertisement {
    pub fn pack(&self) -> Result<Vec<u8>, RnsError> {
        let frame = ResourceAdvertisementFrame {
            transfer_size: self.transfer_size,
            data_size: self.data_size,
            parts: self.parts,
            hash: self.hash.as_slice().to_vec(),
            random_hash: self.random_hash.to_vec(),
            original_hash: self.original_hash.as_slice().to_vec(),
            segment_index: self.segment_index,
            total_segments: self.total_segments,
            request_id: self.request_id.clone(),
            flags: self.flags,
            hashmap: self.hashmap.clone(),
        };
        rmp_serde::to_vec_named(&frame).map_err(|_| RnsError::PacketError)
    }

    pub fn unpack(data: &[u8]) -> Result<Self, RnsError> {
        let frame: ResourceAdvertisementFrame =
            rmp_serde::from_slice(data).map_err(|_| RnsError::PacketError)?;
        let hash = Hash::new(copy_hash(&frame.hash)?);
        let original_hash = Hash::new(copy_hash(&frame.original_hash)?);
        let random_hash = copy_fixed::<RANDOM_HASH_SIZE>(&frame.random_hash)?;
        Ok(Self {
            transfer_size: frame.transfer_size,
            data_size: frame.data_size,
            parts: frame.parts,
            hash,
            random_hash,
            original_hash,
            segment_index: frame.segment_index,
            total_segments: frame.total_segments,
            request_id: frame.request_id,
            flags: frame.flags,
            hashmap: frame.hashmap,
        })
    }

    pub fn encrypted(&self) -> bool {
        (self.flags & FLAG_ENCRYPTED) == FLAG_ENCRYPTED
    }

    pub fn compressed(&self) -> bool {
        (self.flags & FLAG_COMPRESSED) == FLAG_COMPRESSED
    }

    pub fn is_request(&self) -> bool {
        (self.flags & FLAG_REQUEST) == FLAG_REQUEST && self.request_id.is_some()
    }

    pub fn is_response(&self) -> bool {
        (self.flags & FLAG_RESPONSE) == FLAG_RESPONSE && self.request_id.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceRequest {
    pub hashmap_exhausted: bool,
    pub last_map_hash: Option<[u8; MAPHASH_LEN]>,
    pub resource_hash: Hash,
    pub requested_hashes: Vec<[u8; MAPHASH_LEN]>,
}

impl ResourceRequest {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            1 + MAPHASH_LEN + HASH_SIZE + self.requested_hashes.len() * MAPHASH_LEN,
        );
        if self.hashmap_exhausted {
            out.push(0xFF);
            if let Some(last) = self.last_map_hash {
                out.extend_from_slice(&last);
            } else {
                out.extend_from_slice(&[0u8; MAPHASH_LEN]);
            }
        } else {
            out.push(0x00);
        }
        out.extend_from_slice(self.resource_hash.as_slice());
        for hash in &self.requested_hashes {
            out.extend_from_slice(hash);
        }
        out
    }

    pub fn decode(data: &[u8]) -> Result<Self, RnsError> {
        if data.len() < 1 + HASH_SIZE {
            return Err(RnsError::PacketError);
        }
        let hashmap_exhausted = data[0] == 0xFF;
        let mut offset = 1;
        let last_map_hash = if hashmap_exhausted {
            if data.len() < 1 + MAPHASH_LEN + HASH_SIZE {
                return Err(RnsError::PacketError);
            }
            let mut last = [0u8; MAPHASH_LEN];
            last.copy_from_slice(&data[offset..offset + MAPHASH_LEN]);
            offset += MAPHASH_LEN;
            Some(last)
        } else {
            None
        };
        let resource_hash = Hash::new(copy_hash(&data[offset..offset + HASH_SIZE])?);
        offset += HASH_SIZE;
        let mut requested_hashes = Vec::new();
        while offset + MAPHASH_LEN <= data.len() {
            let mut entry = [0u8; MAPHASH_LEN];
            entry.copy_from_slice(&data[offset..offset + MAPHASH_LEN]);
            requested_hashes.push(entry);
            offset += MAPHASH_LEN;
        }
        Ok(Self { hashmap_exhausted, last_map_hash, resource_hash, requested_hashes })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceHashUpdate {
    pub resource_hash: Hash,
    pub segment: u32,
    pub hashmap: Vec<u8>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ResourceHashUpdateFrame(u32, #[serde(with = "serde_bytes")] Vec<u8>);

impl ResourceHashUpdate {
    pub fn encode(&self) -> Result<Vec<u8>, RnsError> {
        let mut out = Vec::with_capacity(HASH_SIZE + self.hashmap.len() + 8);
        out.extend_from_slice(self.resource_hash.as_slice());
        let payload =
            rmp_serde::to_vec(&ResourceHashUpdateFrame(self.segment, self.hashmap.clone()))
                .map_err(|_| RnsError::PacketError)?;
        out.extend_from_slice(&payload);
        Ok(out)
    }

    pub fn decode(data: &[u8]) -> Result<Self, RnsError> {
        if data.len() < HASH_SIZE + 1 {
            return Err(RnsError::PacketError);
        }
        let resource_hash = Hash::new(copy_hash(&data[..HASH_SIZE])?);
        let frame: ResourceHashUpdateFrame =
            rmp_serde::from_slice(&data[HASH_SIZE..]).map_err(|_| RnsError::PacketError)?;
        Ok(Self { resource_hash, segment: frame.0, hashmap: frame.1 })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceProof {
    pub resource_hash: Hash,
    pub proof: Hash,
}

impl ResourceProof {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HASH_SIZE * 2);
        out.extend_from_slice(self.resource_hash.as_slice());
        out.extend_from_slice(self.proof.as_slice());
        out
    }

    pub fn decode(data: &[u8]) -> Result<Self, RnsError> {
        if data.len() < HASH_SIZE * 2 {
            return Err(RnsError::PacketError);
        }
        let resource_hash = Hash::new(copy_hash(&data[..HASH_SIZE])?);
        let proof = Hash::new(copy_hash(&data[HASH_SIZE..HASH_SIZE * 2])?);
        Ok(Self { resource_hash, proof })
    }
}

mod inbound_sink;
mod link_admission;
pub use inbound_sink::{InboundResourceOffer, InboundResourceSink, InboundResourceWriter};
pub use link_admission::LinkResourceAdmission;

include!("resource/sender.rs");
include!("resource/receiver.rs");
include!("resource/receiver_request.rs");
include!("resource/manager_start.rs");
include!("resource/manager_segments.rs");
include!("resource/advertisement_limits.rs");
include!("resource/manager.rs");
include!("resource/manager_admission.rs");
include!("resource/completion.rs");
include!("resource/manager_cleanup.rs");
include!("resource/manager_proof.rs");
include!("resource/manager_polling.rs");
include!("resource/utils.rs");
include!("resource/tests.rs");
