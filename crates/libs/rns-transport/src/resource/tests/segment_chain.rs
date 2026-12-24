//! The manager as the transport drives it: segment builds are taken out and
//! handed back, with anything able to happen in between.

use super::super::segment_chain::{SegmentBuild, SegmentTransfer};
use super::*;
use crate::destination::link::LinkStatus;

struct Sending {
    manager: ResourceManager,
    link: Link,
    original: Hash,
}

impl Sending {
    fn new(segments: usize) -> Self {
        let (link, _) = resource_link_pair();
        let mut manager = ResourceManager::new_with_config(Duration::from_secs(1), 2);
        let data = vec![0x5a; MAX_EFFICIENT_SIZE * (segments - 1) + 17];
        let (original, _) = manager.start_send(&link, data, None).expect("split send");
        assert!(manager.take_segment_builds().is_empty(), "nothing before dispatch");
        manager.confirm_outbound_dispatch(original, true);
        Self { manager, link, original }
    }

    fn take_build(&mut self) -> SegmentBuild {
        let mut builds = self.manager.take_segment_builds();
        assert_eq!(builds.len(), 1);
        assert!(self.manager.take_segment_builds().is_empty(), "one build per transfer");
        builds.remove(0)
    }

    /// Proves the segment in flight and returns the packets sent in response.
    fn prove(&mut self) -> Vec<Packet> {
        let (resource_hash, proof) = self
            .manager
            .outgoing
            .iter()
            .map(|(hash, sender)| (*hash, sender.expected_proof))
            .next()
            .expect("segment in flight");
        let proof = ResourceProof { resource_hash, proof };
        self.process(PacketContext::ResourceProof, &proof.encode())
    }

    fn process(&mut self, context: PacketContext, payload: &[u8]) -> Vec<Packet> {
        let mut responses = Vec::new();
        self.manager.process_packet_into(
            &resource_packet(context, payload, *self.link.id()),
            &mut self.link,
            &mut responses,
            DEFAULT_RESOURCE_INTERFACE_MTU,
        );
        responses
    }

    fn finish(&mut self, build: SegmentBuild) -> Option<Packet> {
        self.manager.finish_segment_build(build.run(), self.link.status())
    }

    fn segment_index(&self, advertisement: &Packet) -> u32 {
        decrypt_advertisement(&self.link, advertisement).segment_index
    }

    fn assert_ended_once_with(&mut self, build: SegmentBuild, outcome: ResourceOutcome) {
        let mut completion = None;
        for event in self.manager.drain_events() {
            assert_eq!(event.hash, self.original);
            let ended = match event.kind {
                ResourceEventKind::OutboundFailed => ResourceOutcome::Failed,
                ResourceEventKind::OutboundCancelled => ResourceOutcome::Cancelled,
                ResourceEventKind::OutboundRejected => ResourceOutcome::Rejected,
                other => panic!("unexpected event {other:?}"),
            };
            assert_eq!(completion.replace(ended), None, "one terminal event");
        }
        assert_eq!(completion, Some(outcome));
        assert!(self.finish(build).is_none(), "no segment is advertised after the end");
        assert!(self.manager.drain_events().is_empty());
        assert!(self.manager.has_no_outbound_state());
        assert!(self.manager.outgoing_segment_chains.is_empty());
        assert!(self.manager.take_segment_builds().is_empty());
    }
}

#[test]
fn a_segment_built_ahead_is_advertised_by_the_proof_itself() {
    let mut sending = Sending::new(3);
    for next_index in [2, 3] {
        let build = sending.take_build();
        assert!(sending.finish(build).is_none(), "the segment before it is not proved yet");
        assert!(sending.manager.take_segment_builds().is_empty(), "only one segment ahead");
        let advertised = sending.prove();
        assert_eq!(advertised.len(), 1);
        assert_eq!(sending.segment_index(&advertised[0]), next_index);
    }
    assert!(sending.manager.take_segment_builds().is_empty(), "nothing after the last segment");
    assert!(sending.prove().is_empty());
    let events = sending.manager.drain_events();
    assert!(matches!(
        events.as_slice(),
        [ResourceEvent { kind: ResourceEventKind::OutboundComplete, .. }]
    ));
    assert!(sending.manager.has_no_outbound_state());
}

#[test]
fn a_proof_that_overtakes_the_build_waits_for_it() {
    let mut sending = Sending::new(2);
    let build = sending.take_build();
    assert!(sending.prove().is_empty());
    assert!(sending.prove().is_empty(), "a repeated proof changes nothing");

    // The peer owes nothing now, so no timeout may end the transfer and a late
    // request for the proved segment is not served.
    let much_later = Instant::now() + Duration::from_secs(3600);
    for _ in 0..10 {
        assert!(sending.manager.poll_outgoing(much_later).is_empty());
    }
    let map_hash = sending.manager.outgoing[&sending.original].map_hashes[0];
    let request = ResourceRequest {
        hashmap_exhausted: false,
        last_map_hash: None,
        resource_hash: sending.original,
        requested_hashes: vec![map_hash],
    };
    assert!(sending.process(PacketContext::ResourceRequest, &request.encode()).is_empty());
    assert!(sending.manager.drain_events().is_empty());

    let advertisement = sending.finish(build).expect("advertised by the finished build");
    assert_eq!(sending.segment_index(&advertisement), 2);
    assert_eq!(sending.manager.outgoing.len(), 1);
    assert_eq!(sending.manager.poll_outgoing(much_later).len(), 1, "retries work again");
}

#[test]
fn every_way_to_end_a_transfer_reaches_a_pending_build() {
    type End = fn(&mut Sending);
    let ends: [(End, ResourceOutcome); 5] = [
        (
            |sending| {
                let frame = sending.manager.cancel_outgoing(sending.original, &sending.link);
                assert!(frame.expect("cancelled").is_some(), "the peer is told");
            },
            ResourceOutcome::Cancelled,
        ),
        (
            |sending| {
                let link_id = *sending.link.id();
                sending.manager.abort_owned_outgoing(sending.original, link_id);
            },
            ResourceOutcome::Cancelled,
        ),
        (
            |sending| {
                sending.manager.cancel_request_state(
                    *sending.link.id(),
                    b"request",
                    Some(sending.original),
                    &Default::default(),
                    None,
                );
            },
            ResourceOutcome::Cancelled,
        ),
        (
            |sending| {
                let hash = sending.original;
                sending.process(PacketContext::ResourceReceiverCancel, hash.as_slice());
            },
            ResourceOutcome::Rejected,
        ),
        (
            |sending| sending.manager.remove_link_state(*sending.link.id()),
            ResourceOutcome::Failed,
        ),
    ];
    for (end, outcome) in ends {
        for proved in [false, true] {
            let mut sending = Sending::new(3);
            let build = sending.take_build();
            if proved {
                assert!(sending.prove().is_empty());
            }
            end(&mut sending);
            sending.assert_ended_once_with(build, outcome);
        }
    }
}

#[test]
fn a_build_error_is_reported_when_the_segment_before_it_is_proved() {
    let (link, _) = resource_link_pair();
    let mut manager = ResourceManager::new_with_config(Duration::from_secs(1), 2);
    let data = vec![0x6d; MAX_EFFICIENT_SIZE + 1];
    let reader = FailingReader { data: data.clone(), offset: 0, fail_at: MAX_EFFICIENT_SIZE };
    let (original, _) = manager
        .start_send_from_reader(&link, reader, data.len() as u64, None)
        .expect("first segment");
    manager.confirm_outbound_dispatch(original, true);
    let mut sending = Sending { manager, link, original };

    let build = sending.take_build();
    assert!(sending.finish(build).is_none());
    assert!(sending.manager.drain_events().is_empty(), "segment one is still being sent");
    assert!(sending.manager.take_segment_builds().is_empty(), "a failed build is not repeated");

    assert!(sending.prove().is_empty());
    let events = sending.manager.drain_events();
    assert!(matches!(
        events.as_slice(),
        [ResourceEvent { hash, kind: ResourceEventKind::OutboundFailed, .. }] if *hash == original
    ));
    assert!(sending.manager.has_no_outbound_state());
    assert!(sending.manager.outgoing_segment_chains.is_empty());
}

#[test]
fn a_closed_link_ends_the_transfer_instead_of_advertising() {
    for built_first in [false, true] {
        let mut sending = Sending::new(2);
        let build = sending.take_build();
        if built_first {
            assert!(sending.finish(build).is_none());
            sending.link.close();
            assert!(sending.prove().is_empty());
        } else {
            assert!(sending.prove().is_empty());
            sending.link.close();
            assert_eq!(sending.link.status(), LinkStatus::Closed);
            assert!(sending.finish(build).is_none());
        }
        let events = sending.manager.drain_events();
        assert!(matches!(
            events.as_slice(),
            [ResourceEvent { kind: ResourceEventKind::OutboundFailed, .. }]
        ));
        assert!(sending.manager.has_no_outbound_state());
    }
}

#[test]
fn a_build_without_a_result_ends_its_transfer() {
    let mut sending = Sending::new(2);
    let transfer: SegmentTransfer = sending.take_build().transfer();
    assert!(sending.prove().is_empty());
    let lost = BuiltSegment::failed(transfer, std::io::Error::other("build panicked"));
    assert!(sending.manager.finish_segment_build(lost, LinkStatus::Active).is_none());
    assert!(matches!(
        sending.manager.drain_events().as_slice(),
        [ResourceEvent { kind: ResourceEventKind::OutboundFailed, .. }]
    ));
    assert!(sending.manager.has_no_outbound_state());
}

/// An initiator that cancels while it is still building the next segment can
/// only name the segment it finished last.
#[test]
fn a_remote_cancel_between_segments_ends_the_assembly() {
    let (mut receiver, mut link) = manager_with_test_link();
    let data = [0x51; 32];
    let (advertisement, part) = split_test_segment(&data, None, 1, 2, data.len() as u64 * 2);
    let link_id = *link.id();
    let mut handle = |context, payload: &[u8]| {
        receiver.handle_packet(&resource_packet(context, payload, link_id), &mut link);
        receiver.drain_events()
    };
    handle(PacketContext::ResourceAdvrtisement, &advertisement.pack().expect("packed"));
    let _ = handle(PacketContext::Resource, &part);
    let events = handle(PacketContext::ResourceInitiatorCancel, advertisement.hash.as_slice());
    assert!(matches!(
        events.as_slice(),
        [ResourceEvent { hash, kind: ResourceEventKind::InboundFailed(failure), .. }]
            if *hash == advertisement.original_hash && failure.reason == "remote_cancelled"
    ));
    assert!(receiver.incoming_segments.is_empty());
}
