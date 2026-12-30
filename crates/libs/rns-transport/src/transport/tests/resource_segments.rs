//! A split Resource is sent while the build of its second segment is held open.
//! The runtimes have threads to spare, so that a build which blocks one of them
//! makes these tests fail rather than hang.
use super::*;
use crate::resource::{ResourceCompletion, ResourceEvent, ResourceOutcome, MAX_EFFICIENT_SIZE};
use sha2::Digest;
use std::io;
use std::sync::mpsc::{channel, Receiver, Sender};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// Generous: these waits only bound how long a broken build takes to fail.
const PATIENCE: Duration = Duration::from_secs(10);
/// Three segments, so that the reader still belongs to the finished second one.
const SIZE: usize = MAX_EFFICIENT_SIZE * 2 + 1_000;

#[derive(Clone, Copy)]
enum HeldRead {
    Data,
    Error,
    Panic,
}

/// Delivers `held_from` bytes, then blocks until the test drops its gate.
struct HeldReader {
    held_from: usize,
    offset: usize,
    entered: UnboundedSender<()>,
    gate: StdMutex<Receiver<()>>,
    then: HeldRead,
}

impl io::Read for HeldReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.offset >= self.held_from {
            self.entered.send(()).map_err(io::Error::other)?;
            let opened = self.gate.lock().expect("gate").recv();
            assert!(opened.is_err(), "the gate opens by being dropped");
            match self.then {
                HeldRead::Data => {}
                HeldRead::Error => return Err(io::Error::other("source went away")),
                HeldRead::Panic => panic!("synthetic reader panic"),
            }
        }
        let length = buffer.len().min(SIZE - self.offset);
        buffer[..length].fill(0x5a);
        self.offset += length;
        Ok(length)
    }
}

struct HeldBuild {
    transport: Option<Transport>,
    handler: Arc<Mutex<TransportHandler>>,
    link: Arc<Mutex<Link>>,
    peer: Link,
    channel: crate::iface::InterfaceChannel,
    hash: Hash,
    completion: ResourceCompletion,
    events: broadcast::Receiver<ResourceEvent>,
    entered: UnboundedReceiver<()>,
    gate: Option<Sender<()>>,
    first: ResourceAdvertisement,
}

async fn attach_link(
    transport: &Transport,
) -> (Arc<Mutex<Link>>, Link, crate::iface::InterfaceChannel) {
    let channel =
        transport.iface_manager().lock().await.new_channel_with_role(64, IfaceRole::Unicast);
    let signer = PrivateIdentity::new_from_rand(OsRng);
    let destination =
        SingleInputDestination::new(signer.clone(), DestinationName::new("lxmf", "segments")).desc;
    let mut link = Link::new(destination, transport.link_out_event_tx.clone());
    let request = link.request();
    let mut peer = Link::new_from_request(
        &request,
        signer.sign_key().clone(),
        destination,
        broadcast::channel(8).0,
    )
    .expect("responder");
    let iface = *channel.address();
    assert!(matches!(link.handle_packet(&peer.prove(), iface), LinkHandleResult::Activated));
    peer.handle_packet(&link.create_rtt(), iface);
    let link_id = *link.id();
    let link = Arc::new(Mutex::new(link));
    transport.handler.lock().await.out_links.insert(
        destination.address_hash,
        link_id,
        link.clone(),
    );
    (link, peer, channel)
}

impl HeldBuild {
    async fn start(then: HeldRead) -> Self {
        let identity = PrivateIdentity::new_from_rand(OsRng);
        let transport = Transport::new(TransportConfig::new("segments", &identity, false));
        let (link, peer, mut channel_a) = attach_link(&transport).await;
        let link_id = *link.lock().await.id();
        let events = transport.resource_events();
        let (entered_tx, entered) = unbounded_channel();
        let (gate, held) = channel();
        let reader = HeldReader {
            held_from: MAX_EFFICIENT_SIZE,
            offset: 0,
            entered: entered_tx,
            gate: StdMutex::new(held),
            then,
        };
        let mut completion = None;
        let hash = transport
            .send_resource_from_reader_with_completion(
                &link_id,
                reader,
                SIZE as u64,
                None,
                false,
                |_, observed| completion = Some(observed),
            )
            .await
            .expect("first segment sent");
        let sent = channel_a.tx_channel.try_recv().expect("first advertisement").packet;
        let first = decrypt_resource_advertisement(&peer, &sent);
        Self {
            handler: transport.handler.clone(),
            transport: Some(transport),
            link,
            peer,
            channel: channel_a,
            hash,
            completion: completion.expect("observed"),
            events,
            entered,
            gate: Some(gate),
            first,
        }
    }

    fn transport(&self) -> &Transport {
        self.transport.as_ref().expect("transport still running")
    }

    /// Delivers the peer's proof of the first segment. Returns the task because
    /// a build under the lock would never let it finish while the gate is shut.
    async fn prove_first(&self) -> tokio::task::JoinHandle<()> {
        let mut hasher = sha2::Sha256::new();
        hasher.update(vec![0x5a; MAX_EFFICIENT_SIZE]);
        hasher.update(self.first.hash.as_slice());
        let proof = ResourceProof {
            resource_hash: self.first.hash,
            proof: Hash::new(hasher.finalize().into()),
        };
        let packet = Packet {
            header: Header {
                destination_type: DestinationType::Link,
                packet_type: PacketType::Proof,
                ..Default::default()
            },
            destination: *self.peer.id(),
            context: PacketContext::ResourceProof,
            data: PacketDataBuffer::new_from_slice(&proof.encode()),
            ..Default::default()
        };
        tokio::spawn(handle_proof(packet, self.handler.clone(), *self.channel.address()))
    }

    /// The proof is in, the build is running and nothing can be sent yet.
    async fn proved(then: HeldRead) -> Self {
        let mut held = Self::start(then).await;
        let proof = held.prove_first().await;
        timeout(PATIENCE, held.entered.recv()).await.expect("build started").expect("reader alive");
        timeout(PATIENCE, proof).await.expect("proof handled during the build").expect("handled");
        held
    }

    /// Lets the build of an ended transfer go on and waits until its result,
    /// which owns the reader, has been discarded.
    async fn release_ended(&mut self) {
        self.gate = None;
        timeout(PATIENCE, async { while self.entered.recv().await.is_some() {} })
            .await
            .expect("the result is discarded");
        // Whoever dropped it may still hold the handler lock.
        drop(self.handler.lock().await);
    }

    async fn expect_second_segment(&mut self) {
        let sent = timeout(PATIENCE, self.channel.tx_channel.recv()).await;
        let packet = sent.expect("advertised").expect("channel open").packet;
        let second = decrypt_resource_advertisement(&self.peer, &packet);
        assert_eq!((second.segment_index, second.original_hash), (2, self.hash));
    }

    async fn assert_ended(mut self, outcome: ResourceOutcome) {
        let ended =
            timeout(PATIENCE, self.completion.wait()).await.expect("ends").expect("outcome");
        assert_eq!(ended, outcome);
        self.release_ended().await;
        while let Ok(sent) = self.channel.tx_channel.try_recv() {
            assert_ne!(
                sent.packet.context,
                PacketContext::ResourceAdvrtisement,
                "sent after the end"
            );
        }
        let event = self.events.try_recv().expect("one terminal event");
        assert_eq!(event.hash, self.hash);
        assert!(self.events.try_recv().is_err(), "only one terminal event");
        assert!(self.handler.lock().await.resource_manager.has_no_outbound_state());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_segment_build_locks_neither_the_node_nor_its_link() {
    let mut held = HeldBuild::start(HeldRead::Data).await;
    let (_other, other_peer, other_channel) = attach_link(held.transport()).await;
    let mut link_events = held.transport().out_link_events();
    let proof = held.prove_first().await;
    timeout(PATIENCE, held.entered.recv()).await.expect("build started").expect("reader alive");

    drop(
        timeout(PATIENCE, held.handler.lock())
            .await
            .expect("handler lock is free during the build"),
    );
    drop(timeout(PATIENCE, held.link.lock()).await.expect("Link lock is free during the build"));
    timeout(PATIENCE, proof).await.expect("proof handled during the build").expect("handled");
    let packet = other_peer.data_packet(b"unrelated traffic").expect("packet");
    let message = crate::iface::RxMessage {
        address: *other_channel.address(),
        packet,
        source: crate::iface::IfaceSource::None,
    };
    other_channel.rx_channel.send(message).await.expect("ingress");
    let event =
        timeout(PATIENCE, link_events.recv()).await.expect("other Link served").expect("event");
    assert!(
        matches!(event.event, LinkEvent::Data(data) if data.as_slice() == b"unrelated traffic")
    );
    assert!(held.channel.tx_channel.try_recv().is_err(), "nothing to advertise yet");

    held.gate = None;
    held.expect_second_segment().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn building_the_first_segment_does_not_lock_the_link() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("segments", &identity, false));
    let (link, _peer, _channel) = attach_link(&transport).await;
    let link_id = *link.lock().await.id();
    let (entered_tx, mut entered) = unbounded_channel();
    let (gate, held) = channel();
    let reader = HeldReader {
        held_from: 0,
        offset: 0,
        entered: entered_tx,
        gate: StdMutex::new(held),
        then: HeldRead::Data,
    };
    let sending = tokio::spawn(async move {
        transport.send_resource_from_reader(&link_id, reader, SIZE as u64, None).await
    });
    timeout(PATIENCE, entered.recv()).await.expect("build started").expect("reader alive");
    drop(timeout(PATIENCE, link.lock()).await.expect("Link lock is free during the build"));
    drop(gate);
    timeout(PATIENCE, sending).await.expect("sent").expect("no panic").expect("advertised");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_segment_build_does_not_wait_for_the_proof() {
    let mut held = HeldBuild::start(HeldRead::Data).await;
    timeout(PATIENCE, held.entered.recv()).await.expect("build started").expect("reader alive");
    held.gate = None;
    held.prove_first().await.await.expect("proof handled");
    held.expect_second_segment().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_during_a_build_sends_no_further_segment() {
    let held = HeldBuild::proved(HeldRead::Data).await;
    let told = held.transport().cancel_resource_on_link(&held.link, held.hash).await;
    assert!(told.expect("cancelled"), "the peer is told");
    held.assert_ended(ResourceOutcome::Cancelled).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_the_link_during_a_build_sends_no_further_segment() {
    let held = HeldBuild::proved(HeldRead::Data).await;
    held.transport().teardown_link(&held.link).await.expect("closed");
    held.assert_ended(ResourceOutcome::Failed).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shutting_down_during_a_build_ends_the_transfer() {
    let mut held = HeldBuild::proved(HeldRead::Data).await;
    held.transport = None;
    held.assert_ended(ResourceOutcome::Failed).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_error_or_panic_during_a_build_fails_the_transfer() {
    for then in [HeldRead::Error, HeldRead::Panic] {
        let mut held = HeldBuild::proved(then).await;
        held.gate = None;
        held.assert_ended(ResourceOutcome::Failed).await;
    }
}
