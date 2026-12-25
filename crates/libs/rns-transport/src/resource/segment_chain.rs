//! The part of an outbound split Resource that is not on the wire yet.
//!
//! Building a segment (reader I/O, bz2, AES, hashing) takes far too long for
//! the transport handler or Link lock, so the manager only hands the work out
//! and takes the result back. [`SegmentBuild::run`] in between needs neither.
//! Like `RNS/Resource.py`, one segment is prepared ahead: the next build starts
//! when a segment is advertised, not when its proof arrives.
//!
//! A proved segment stays in `outgoing` as `Complete` until its successor
//! replaces it. The transfer therefore always has an active sender, and every
//! cancel, close and cleanup path finds it even while a build is pending.

use super::*;
use crate::crypt::fernet::{CachedFernet, PlainText};
use crate::destination::link::LinkStatus;
use tokio::sync::Notify;

/// What building a segment needs from its Link, copied out so that the Link
/// lock is not held during the build. A Link's session key is fixed for the
/// lifetime of its id.
#[derive(Clone)]
pub(crate) struct LinkSealer {
    link_id: AddressHash,
    cipher: CachedFernet,
}

impl LinkSealer {
    /// Fails when the Link has no session: before its handshake or once closed.
    pub(crate) fn new(link: &Link) -> Result<Self, RnsError> {
        Ok(Self { link_id: *link.id(), cipher: link.session_cipher()?.clone() })
    }

    pub(super) fn link_id(&self) -> AddressHash {
        self.link_id
    }

    pub(super) fn encrypt<'a>(
        &self,
        plain: &[u8],
        out: &'a mut [u8],
    ) -> Result<&'a [u8], RnsError> {
        Ok(self.cipher.encrypt(OsRng, PlainText::from(plain), out)?.as_bytes())
    }
}

impl std::fmt::Debug for LinkSealer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("LinkSealer").field("link_id", &self.link_id).finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(super) struct SegmentChain {
    pub(super) link_id: AddressHash,
    pub(super) original_hash: Hash,
    next: NextSegment,
}

#[derive(Debug)]
enum NextSegment {
    Unbuilt(PendingSegments),
    /// Handed out as a [`SegmentBuild`]; the source comes back with the result.
    Building,
    /// `None` when this is the last segment.
    Built(Box<ResourceSender>, Option<PendingSegments>),
    /// Reported only once the segment before it is proved: that one is still
    /// a valid transfer in progress.
    Failed(RnsError),
    /// The last segment is on the wire.
    Exhausted,
}

impl SegmentChain {
    pub(super) fn new(pending: PendingSegments) -> Self {
        Self {
            link_id: pending.sealer.link_id(),
            original_hash: pending.original_hash,
            next: NextSegment::Unbuilt(pending),
        }
    }

    fn take_build(&mut self) -> Option<SegmentBuild> {
        match std::mem::replace(&mut self.next, NextSegment::Building) {
            NextSegment::Unbuilt(pending) => Some(SegmentBuild { pending }),
            other => {
                self.next = other;
                None
            }
        }
    }

    #[cfg(test)]
    pub(super) fn unbuilt(&mut self) -> Option<&mut PendingSegments> {
        match &mut self.next {
            NextSegment::Unbuilt(pending) => Some(pending),
            _ => None,
        }
    }
}

/// One segment to build, away from every lock.
pub(crate) struct SegmentBuild {
    pending: PendingSegments,
}

impl SegmentBuild {
    pub(crate) fn transfer(&self) -> SegmentTransfer {
        SegmentTransfer {
            link_id: self.pending.sealer.link_id(),
            original_hash: self.pending.original_hash,
        }
    }

    /// Blocking: reads the source and runs the compression and encryption.
    pub(crate) fn run(self) -> BuiltSegment {
        let transfer = self.transfer();
        let next = match self.pending.build_next() {
            Ok((sender, rest)) => NextSegment::Built(Box::new(sender), rest),
            Err(error) => NextSegment::Failed(error),
        };
        BuiltSegment { transfer, next }
    }
}

/// Names the split transfer that a build belongs to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SegmentTransfer {
    pub(crate) link_id: AddressHash,
    pub(crate) original_hash: Hash,
}

pub(crate) struct BuiltSegment {
    pub(crate) transfer: SegmentTransfer,
    next: NextSegment,
}

impl BuiltSegment {
    /// The result of a build that ended without one, by panic or shutdown.
    pub(crate) fn failed(transfer: SegmentTransfer, error: std::io::Error) -> Self {
        Self { transfer, next: NextSegment::Failed(RnsError::ResourceReader(error)) }
    }
}

impl ResourceManager {
    /// Signalled whenever [`Self::take_segment_builds`] has something to give.
    pub(crate) fn segment_builds_wanted(&self) -> std::sync::Arc<Notify> {
        self.segment_builds_wanted.clone()
    }

    /// The next segment of every dispatched split send that has none built or
    /// in progress, so at most one per transfer is ever prepared ahead.
    pub(crate) fn take_segment_builds(&mut self) -> Vec<SegmentBuild> {
        let undispatched = &self.pending_outgoing;
        self.outgoing_segment_chains
            .iter_mut()
            .filter(|(original_hash, _)| !undispatched.contains_key(original_hash))
            .filter_map(|(_, chain)| chain.take_build())
            .collect()
    }

    /// A build whose transfer is already waiting for it, for a manager that is
    /// driven directly and has nobody to prepare segments ahead.
    pub(super) fn take_overdue_segment_build(&mut self) -> Option<SegmentBuild> {
        let chains = &mut self.outgoing_segment_chains;
        self.outgoing
            .values()
            .filter(|sender| sender.status == ResourceStatus::Complete)
            .find_map(|sender| chains.get_mut(&sender.original_hash)?.take_build())
    }

    /// Whether a transfer is idle only because its next segment is not built.
    #[cfg(test)]
    pub(crate) fn awaits_segment_build(&self) -> bool {
        self.outgoing.values().any(|sender| sender.status == ResourceStatus::Complete)
    }

    /// Takes a finished build back. Returns the advertisement to send now if
    /// the transfer was waiting for this segment. A transfer that ended in the
    /// meantime has no chain any more, and its segment is dropped.
    pub(crate) fn finish_segment_build(
        &mut self,
        built: BuiltSegment,
        link_status: LinkStatus,
    ) -> Option<Packet> {
        let original_hash = built.transfer.original_hash;
        let Some(chain) = self.outgoing_segment_chains.get_mut(&original_hash) else {
            log::debug!("discarding segment of ended split resource hash={original_hash}");
            return None;
        };
        chain.next = built.next;
        self.advertise_next_segment(original_hash, link_status)
    }

    /// Moves a split send on to its next segment if the current one is proved
    /// and the next one is built. Otherwise the later of those two events calls
    /// this again.
    pub(super) fn advertise_next_segment(
        &mut self,
        original_hash: Hash,
        link_status: LinkStatus,
    ) -> Option<Packet> {
        let chain = self.outgoing_segment_chains.get_mut(&original_hash)?;
        let (proved_hash, segment_index, total_segments) =
            self.outgoing.iter().find_map(|(hash, sender)| {
                (sender.original_hash == original_hash && sender.status == ResourceStatus::Complete)
                    .then_some((*hash, sender.segment_index, sender.total_segments))
            })?;
        if link_status == LinkStatus::Closed {
            chain.next = NextSegment::Failed(RnsError::ConnectionError);
        }
        let error = match std::mem::replace(&mut chain.next, NextSegment::Exhausted) {
            NextSegment::Built(mut next, rest) => {
                if let Some(rest) = rest {
                    chain.next = NextSegment::Unbuilt(rest);
                    self.segment_builds_wanted.notify_one();
                }
                let advertisement = next.advertisement_packet();
                next.mark_advertised(self.retry_limit);
                self.outgoing.remove(&proved_hash);
                self.outgoing.insert(next.resource_hash, *next);
                return Some(advertisement);
            }
            NextSegment::Failed(error) => error,
            waiting => {
                chain.next = waiting;
                return None;
            }
        };
        // Nothing is waiting on a return value this deep in the packet path, so
        // a build failure has to be reported as an event or the transfer simply
        // stops with both ends believing it is still running.
        log::warn!(
            "split resource segment build failed hash={original_hash} segment={}/{total_segments} error={error:?}",
            segment_index.saturating_add(1),
        );
        let link_id = chain.link_id;
        self.outgoing_segment_chains.remove(&original_hash);
        self.outgoing.remove(&proved_hash);
        self.events.push(ResourceEvent {
            hash: original_hash,
            link_id,
            kind: ResourceEventKind::OutboundFailed,
        });
        None
    }
}
