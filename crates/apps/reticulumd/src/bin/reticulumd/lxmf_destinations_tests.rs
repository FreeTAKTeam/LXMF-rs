use super::*;
use rand_core::OsRng;
use rns_transport::destination::link::{Link, LinkStatus};
use rns_transport::iface::{IfaceRole, IfaceSource, InterfaceChannel, RxMessage};
use rns_transport::packet::PacketType;
use rns_transport::transport::{SendPacketOutcome, TransportConfig};
use std::time::Duration;
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(2);

struct Sender {
    transport: Transport,
    link: Arc<Mutex<Link>>,
    iface: InterfaceChannel,
    peer_iface: InterfaceChannel,
}

async fn forward(channel: &InterfaceChannel, packet: Packet) {
    channel
        .rx_channel
        .send(RxMessage { address: *channel.address(), packet, source: IfaceSource::None })
        .await
        .expect("native ingress");
}

async fn next(channel: &mut InterfaceChannel) -> Packet {
    timeout(WAIT, channel.tx_channel.recv())
        .await
        .expect("native packet timeout")
        .expect("native interface")
        .packet
}

impl Sender {
    /// Opens a Link from a separate Rust node to `destination` on `node`.
    async fn connect(node: &Transport, destination: &Mutex<SingleInputDestination>) -> Self {
        let identity = PrivateIdentity::new_from_rand(OsRng);
        let transport = Transport::new(TransportConfig::new("lxmf-sender", &identity, true));
        let mut iface =
            transport.iface_manager().lock().await.new_channel_with_role(16, IfaceRole::Unicast);
        let mut peer_iface =
            node.iface_manager().lock().await.new_channel_with_role(16, IfaceRole::Unicast);
        let descriptor = destination.lock().await.desc;
        let link = transport.link(descriptor).await;
        forward(&peer_iface, next(&mut iface).await).await;
        forward(&iface, next(&mut peer_iface).await).await;
        timeout(WAIT, async {
            while link.lock().await.status() != LinkStatus::Active {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("native Link activation");
        forward(&peer_iface, next(&mut iface).await).await;
        Self { transport, link, iface, peer_iface }
    }

    /// Sends one message packet and waits for the receipt the peer's proof gives.
    async fn send_and_wait_for_receipt(&mut self) {
        let packet = self.link.lock().await.data_packet(b"message over a Link").expect("packet");
        let mut receipt = None;
        let outcome = self
            .transport
            .send_link_packet_on_bound_iface_observed(&self.link, packet, |observed| {
                receipt = Some(observed);
                true
            })
            .await
            .expect("native send");
        assert_eq!(outcome, Some(SendPacketOutcome::SentDirect));
        forward(&self.peer_iface, next(&mut self.iface).await).await;
        let proof = next(&mut self.peer_iface).await;
        assert_eq!(proof.header.packet_type, PacketType::Proof);
        forward(&self.iface, proof).await;
        let mut receipt = receipt.expect("tracked packet");
        timeout(WAIT, receipt.wait_proved())
            .await
            .expect("delivery receipt timeout")
            .expect("delivery receipt");
    }
}

#[tokio::test]
async fn delivery_destination_gives_a_rust_sender_receipts_over_a_link() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let node = Transport::new(TransportConfig::new("lxmf-node", &identity, true));
    let delivery = add_delivery_destination(&node, identity).await;
    assert!(delivery.lock().await.deferred_proofs(), "single packets are proven once stored");

    Sender::connect(&node, &delivery).await.send_and_wait_for_receipt().await;
}

#[tokio::test]
async fn propagation_destination_gives_receipts_over_a_link_only() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let node = Transport::new(TransportConfig::new("lxmf-node", &identity, true));
    let propagation = add_propagation_destination(&node, identity.clone()).await;
    let mut sender = Sender::connect(&node, &propagation).await;
    sender.send_and_wait_for_receipt().await;

    let public = identity.as_identity();
    let ciphertext = rns_transport::ratchets::encrypt_for_public_key(
        &public.public_key,
        public.address_hash.as_slice(),
        b"single packet",
        OsRng,
    )
    .expect("encrypt");
    let single = Packet {
        destination: propagation.lock().await.desc.address_hash,
        data: rns_transport::packet::PacketDataBuffer::new_from_slice(&ciphertext),
        ..Packet::default()
    };
    let mut received = node.received_data_events();
    forward(&sender.peer_iface, single).await;
    timeout(WAIT, received.recv()).await.expect("single packet timeout").expect("single packet");
    let answer = timeout(Duration::from_millis(100), sender.peer_iface.tx_channel.recv()).await;
    assert!(answer.is_err(), "a single packet to the propagation destination is not proven");
}
