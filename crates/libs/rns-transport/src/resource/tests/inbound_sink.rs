//! Issue #766: an inbound Resource written out as each segment completes.
use super::*;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Written {
    fn bytes(&self) -> Vec<u8> {
        self.0.lock().expect("written").clone()
    }
}

impl Write for Written {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("written").extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Refusing;

impl Write for Refusing {
    fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("synthetic resource writer failure"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What a sink was asked: response flag, metadata, whole size, segment count.
type Offers = Arc<Mutex<Vec<(bool, Option<Vec<u8>>, u64, u32)>>>;

fn accepting_sink(written: &Written, offers: &Offers) -> InboundResourceSink {
    let (written, offers) = (written.clone(), offers.clone());
    Box::new(move |offer: &InboundResourceOffer<'_>| {
        offers.lock().expect("offers").push((
            offer.is_response,
            offer.metadata.map(<[u8]>::to_vec),
            offer.data_size,
            offer.total_segments,
        ));
        Some(Box::new(written.clone()) as InboundResourceWriter)
    })
}

fn deliver(
    manager: &mut ResourceManager,
    link: &mut Link,
    advertisement: &ResourceAdvertisement,
    part: &[u8],
) {
    let packet = resource_packet(
        PacketContext::ResourceAdvrtisement,
        &advertisement.pack().expect("advertisement"),
        *link.id(),
    );
    manager.handle_packet(&packet, link);
    manager.handle_packet(&resource_packet(PacketContext::Resource, part, *link.id()), link);
}

fn with_metadata(metadata: &[u8], data: &[u8]) -> Vec<u8> {
    let mut wire = vec![0x00, 0x00, metadata.len() as u8];
    wire.extend_from_slice(metadata);
    wire.extend_from_slice(data);
    wire
}

fn completed(manager: &mut ResourceManager, hash: Hash) -> ResourceComplete {
    manager
        .drain_events()
        .into_iter()
        .find_map(|event| match event.kind {
            ResourceEventKind::Complete(complete) if event.hash == hash => Some(complete),
            _ => None,
        })
        .expect("completed resource")
}

#[test]
fn split_resource_is_written_as_each_segment_completes() {
    let (mut manager, mut link) = manager_with_test_link();
    let (written, offers) = (Written::default(), Offers::default());
    manager.set_link_sink(*link.id(), Some(accepting_sink(&written, &offers)));

    let (metadata, first, second) = (b"meta", b"first-segment", b"second-segment");
    let first_wire = with_metadata(metadata, first);
    let total = (first_wire.len() + second.len()) as u64;
    let (mut first_adv, first_part) = split_test_segment(&first_wire, None, 1, 2, total);
    first_adv.flags |= FLAG_METADATA;
    let original_hash = first_adv.hash;
    let (mut second_adv, second_part) =
        split_test_segment(second, Some(original_hash), 2, 2, total);
    second_adv.flags |= FLAG_METADATA;

    deliver(&mut manager, &mut link, &first_adv, &first_part);
    assert_eq!(written.bytes(), first);
    let assembly = manager.incoming_segments.get(&original_hash).expect("open assembly");
    assert!(assembly.data.is_empty(), "a written segment is not retained");

    deliver(&mut manager, &mut link, &second_adv, &second_part);
    assert_eq!(written.bytes(), [first.as_slice(), second].concat());
    let complete = completed(&mut manager, original_hash);
    assert!(complete.data.is_empty(), "a written Resource completes without a body");
    assert_eq!(complete.metadata.as_deref(), Some(metadata.as_slice()));
    assert_eq!(*offers.lock().expect("offers"), [(false, Some(metadata.to_vec()), total, 2)]);
}

#[test]
fn single_segment_resource_goes_to_the_writer() {
    let (mut manager, mut link) = manager_with_test_link();
    let (written, offers) = (Written::default(), Offers::default());
    manager.set_link_sink(*link.id(), Some(accepting_sink(&written, &offers)));

    let data = b"one-segment";
    let (mut advertisement, part) = split_test_segment(data, None, 1, 1, data.len() as u64);
    advertisement.flags = 0;
    deliver(&mut manager, &mut link, &advertisement, &part);

    assert_eq!(written.bytes(), data);
    assert!(completed(&mut manager, advertisement.hash).data.is_empty());
}

#[test]
fn declined_resource_assembles_in_memory() {
    let (mut manager, mut link) = manager_with_test_link();
    manager.set_link_sink(*link.id(), Some(Box::new(|_: &InboundResourceOffer<'_>| None)));

    let data = b"kept-in-memory";
    let (mut advertisement, part) = split_test_segment(data, None, 1, 1, data.len() as u64);
    advertisement.flags = 0;
    deliver(&mut manager, &mut link, &advertisement, &part);

    assert_eq!(completed(&mut manager, advertisement.hash).data, data);
}

#[test]
fn enveloped_response_is_never_offered() {
    let (mut manager, mut link) = manager_with_test_link();
    let (written, offers) = (Written::default(), Offers::default());
    manager.set_link_sink(*link.id(), Some(accepting_sink(&written, &offers)));
    let request_id = Some(ByteBuf::from(vec![7u8; ADDRESS_HASH_SIZE]));

    let envelope = b"packed-response-envelope";
    let (mut advertisement, part) = split_test_segment(envelope, None, 1, 1, envelope.len() as u64);
    advertisement.flags = FLAG_RESPONSE;
    advertisement.request_id = request_id.clone();
    deliver(&mut manager, &mut link, &advertisement, &part);
    assert_eq!(completed(&mut manager, advertisement.hash).data, envelope);
    assert!(offers.lock().expect("offers").is_empty());

    let (metadata, file) = (b"meta", b"raw-file-response");
    let wire = with_metadata(metadata, file);
    let (mut advertisement, part) = split_test_segment(&wire, None, 1, 1, wire.len() as u64);
    advertisement.flags = FLAG_RESPONSE | FLAG_METADATA;
    advertisement.request_id = request_id;
    deliver(&mut manager, &mut link, &advertisement, &part);
    assert!(completed(&mut manager, advertisement.hash).data.is_empty());
    assert_eq!(written.bytes(), file);
    assert_eq!(
        *offers.lock().expect("offers"),
        [(true, Some(metadata.to_vec()), wire.len() as u64, 1)]
    );
}

#[test]
fn failing_writer_fails_the_assembly() {
    let (mut manager, mut link) = manager_with_test_link();
    manager.set_link_sink(
        *link.id(),
        Some(Box::new(|_: &InboundResourceOffer<'_>| {
            Some(Box::new(Refusing) as InboundResourceWriter)
        })),
    );

    let (first, second) = (b"first-segment", b"second-segment");
    let total = (first.len() + second.len()) as u64;
    let (advertisement, part) = split_test_segment(first, None, 1, 2, total);
    deliver(&mut manager, &mut link, &advertisement, &part);

    assert!(!manager.incoming_segments.contains_key(&advertisement.hash));
    let events = manager.drain_events();
    assert!(!events.iter().any(|event| matches!(event.kind, ResourceEventKind::Complete(_))));
    let failure = events
        .iter()
        .find_map(|event| match &event.kind {
            ResourceEventKind::InboundFailed(failure) if event.hash == advertisement.hash => {
                Some(failure)
            }
            _ => None,
        })
        .expect("inbound failure for the refused write");
    assert_eq!(failure.reason, "writer_failed");
}

#[test]
fn sink_is_dropped_with_link_state() {
    let (mut manager, link) = manager_with_test_link();
    manager.set_link_sink(*link.id(), Some(Box::new(|_: &InboundResourceOffer<'_>| None)));
    manager.remove_link_state(*link.id());
    assert!(manager.link_sinks.is_empty());
}
