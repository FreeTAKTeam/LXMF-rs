//! #860: data received over a Link is proven only when the receiving side asked
//! for it, as `RNS.Link.receive` does. Proofs of plain Link data are what
//! turned a fan-out over many Links into a proof storm.
use super::*;
use crate::iface::InterfaceChannel;
use crate::transport::path::handle_link_request;

struct Accepted {
    transport: Transport,
    destination: Arc<Mutex<SingleInputDestination>>,
    ingress: InterfaceChannel,
    peer: Link,
}

impl Accepted {
    /// A peer's Link to a local destination that was registered with no policy.
    async fn new() -> Self {
        let identity = PrivateIdentity::new_from_rand(OsRng);
        let transport = Transport::new(TransportConfig::new("receiver", &identity, true));
        let destination =
            transport.add_destination(identity, DestinationName::new("fanout", "feed")).await;
        let mut ingress =
            transport.iface_manager().lock().await.new_channel_with_role(128, IfaceRole::Unicast);
        let descriptor = destination.lock().await.desc;
        let mut peer = Link::new(descriptor, tokio::sync::broadcast::channel(4).0);
        let request = peer.request();
        let iface = *ingress.address();
        handle_link_request(&request, iface, transport.get_handler().lock().await).await;
        let proof = ingress.tx_channel.recv().await.expect("Link request proof").packet;
        assert!(matches!(peer.handle_packet(&proof, iface), LinkHandleResult::Activated));
        let accepted = Self { transport, destination, ingress, peer };
        let rtt = accepted.peer.create_rtt();
        accepted.receive(&rtt).await;
        accepted
    }

    async fn receive(&self, packet: &Packet) {
        handle_data(packet, *self.ingress.address(), self.transport.get_handler().lock().await)
            .await;
    }

    /// Whether the receiver answers one message with a proof the peer accepts.
    async fn proves(&mut self, message: &[u8]) -> bool {
        let packet = self.peer.data_packet(message).expect("Link data");
        self.receive(&packet).await;
        let Ok(answer) = self.ingress.tx_channel.try_recv() else { return false };
        assert_eq!(answer.packet.header.packet_type, PacketType::Proof);
        let proven = self.peer.validate_packet_proof(&answer.packet).expect("valid proof");
        assert_eq!(proven, packet.hash());
        assert!(self.ingress.tx_channel.try_recv().is_err(), "one packet, one proof");
        true
    }

    async fn link(&self) -> Arc<Mutex<Link>> {
        self.transport.find_in_link(self.peer.id()).await.expect("accepted Link")
    }
}

#[tokio::test]
async fn a_burst_over_a_link_is_delivered_without_proofs_by_default() {
    let mut accepted = Accepted::new().await;
    let mut received = accepted.transport.received_data_events();
    for index in 0..64u8 {
        assert!(!accepted.proves(&[index]).await, "packet {index} must not be proven");
        let data = received.recv().await.expect("delivered without a proof");
        assert_eq!(data.data.as_slice(), &[index]);
    }
}

#[tokio::test]
async fn a_strategy_change_applies_to_links_already_up() {
    let mut accepted = Accepted::new().await;
    assert!(!accepted.proves(b"before").await);

    accepted.destination.lock().await.set_proof_strategy(ProofStrategy::All);
    assert!(accepted.proves(b"all").await);

    accepted.destination.lock().await.set_proof_strategy(ProofStrategy::None);
    assert!(!accepted.proves(b"none again").await);
}

#[tokio::test]
async fn the_app_strategy_asks_the_callback_for_each_link_packet() {
    let mut accepted = Accepted::new().await;
    accepted.destination.lock().await.set_proof_strategy(ProofStrategy::App);
    assert!(!accepted.proves(b"no callback").await);

    let asked = Arc::new(AtomicUsize::new(0));
    let seen = asked.clone();
    accepted.destination.lock().await.set_proof_requested_callback(Box::new(
        move |packet: &Packet| {
            assert_eq!(packet.header.destination_type, DestinationType::Link);
            seen.fetch_add(1, Ordering::SeqCst) == 0
        },
    ));
    assert!(accepted.proves(b"accepted").await);
    assert!(!accepted.proves(b"declined").await);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn deferred_single_packet_proofs_do_not_defer_link_proofs() {
    let mut accepted = Accepted::new().await;
    {
        let mut destination = accepted.destination.lock().await;
        destination.set_deferred_proofs(true);
        destination.set_proof_strategy(ProofStrategy::All);
    }
    assert!(accepted.proves(b"over the Link").await);
}

#[tokio::test]
async fn a_link_with_its_own_strategy_stops_following_the_destination() {
    let mut accepted = Accepted::new().await;
    accepted.link().await.lock().await.set_proof_strategy(ProofStrategy::All);
    assert!(accepted.proves(b"this Link only").await);
    assert_eq!(accepted.destination.lock().await.proof_strategy(), ProofStrategy::None);

    accepted.destination.lock().await.set_proof_strategy(ProofStrategy::None);
    assert!(accepted.proves(b"still its own").await);
}

#[tokio::test]
async fn an_outbound_link_proves_replies_only_when_its_owner_asks() {
    let mut accepted = Accepted::new().await;
    let iface = *accepted.ingress.address();
    let link = accepted.link().await;

    let reply = link.lock().await.data_packet(b"reply").expect("reply");
    assert!(matches!(accepted.peer.handle_packet(&reply, iface), LinkHandleResult::None));

    accepted.peer.set_proof_strategy(ProofStrategy::All);
    let reply = link.lock().await.data_packet(b"second reply").expect("reply");
    let LinkHandleResult::Proof(proof) = accepted.peer.handle_packet(&reply, iface) else {
        panic!("the owner asked for proofs");
    };
    assert_eq!(link.lock().await.validate_packet_proof(&proof).expect("proof"), reply.hash());
}
