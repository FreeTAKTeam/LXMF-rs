//! Per-Link inbound Resource writer (issue #766).
//!
//! `RNS/Resource.py` appends each verified segment of an inbound Resource to a
//! file and hands the caller a handle. A sink gives a caller the same: asked
//! once per Resource, it may return a writer that takes each segment's data as
//! the segment completes, so a split Resource is never held whole.

use std::collections::HashMap;
use std::io::Write;

use super::ResourceManager;
use crate::hash::{AddressHash, Hash};

/// What is known about an inbound Resource once its first segment is verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InboundResourceOffer<'a> {
    pub link_id: AddressHash,
    pub original_hash: Hash,
    pub request_id: Option<&'a [u8]>,
    pub is_response: bool,
    pub metadata: Option<&'a [u8]>,
    /// Logical size of the whole Resource, metadata block included.
    pub data_size: u64,
    pub total_segments: u32,
}

/// Takes one Resource's data in order, one segment per write.
pub type InboundResourceWriter = Box<dyn Write + Send + Sync>;

/// Returns a writer for an offered Resource, or `None` to assemble it in memory.
/// Called under the transport handler lock, so it must not re-enter `Transport`.
pub type InboundResourceSink =
    Box<dyn FnMut(&InboundResourceOffer<'_>) -> Option<InboundResourceWriter> + Send + Sync>;

pub(super) struct LinkSink(InboundResourceSink);

impl std::fmt::Debug for LinkSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("InboundResourceSink")
    }
}

pub(super) struct SegmentWriter(InboundResourceWriter);

impl std::fmt::Debug for SegmentWriter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("InboundResourceWriter")
    }
}

impl SegmentWriter {
    pub(super) fn write_segment(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.0.write_all(data)
    }

    pub(super) fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl ResourceManager {
    pub fn set_link_sink(&mut self, link_id: AddressHash, sink: Option<InboundResourceSink>) {
        match sink {
            Some(sink) => self.link_sinks.insert(link_id, LinkSink(sink)),
            None => self.link_sinks.remove(&link_id),
        };
    }
}

/// Asks the Link's sink for a writer. A request, and a response without
/// metadata, carry a packed envelope that is read whole, so neither is offered.
pub(super) fn writer_for(
    sinks: &mut HashMap<AddressHash, LinkSink>,
    offer: &InboundResourceOffer<'_>,
    is_request: bool,
) -> Option<SegmentWriter> {
    if is_request || (offer.is_response && offer.metadata.is_none()) {
        return None;
    }
    let sink = sinks.get_mut(&offer.link_id)?;
    (sink.0)(offer).map(SegmentWriter)
}
