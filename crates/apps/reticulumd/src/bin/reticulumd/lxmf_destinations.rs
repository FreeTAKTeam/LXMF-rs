//! Local LXMF destinations with the proof policy Python's `LXMRouter` applies.
//!
//! A destination proves nothing unless told to, on Links as well as for
//! single packets, so every LXMF destination this daemon serves is created
//! here. Without a proof, a sender keeps retrying a message that arrived.
use rns_transport::destination::{DestinationName, ProofStrategy, SingleInputDestination};
use rns_transport::identity::PrivateIdentity;
use rns_transport::packet::{DestinationType, Packet};
use rns_transport::transport::Transport;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Proves every message packet, as `LXMRouter.delivery_packet` does. Single
/// packets are proven later, once the message is accepted and stored.
pub(super) async fn add_delivery_destination(
    transport: &Transport,
    identity: PrivateIdentity,
) -> Arc<Mutex<SingleInputDestination>> {
    let destination = transport
        .add_destination_with_deferred_proofs(identity, DestinationName::new("lxmf", "delivery"))
        .await;
    destination.lock().await.set_proof_strategy(ProofStrategy::All);
    destination
}

/// Proves uploads sent over a Link. `LXMRouter.propagation_packet` ignores
/// single packets, so those get no proof.
pub(super) async fn add_propagation_destination(
    transport: &Transport,
    identity: PrivateIdentity,
) -> Arc<Mutex<SingleInputDestination>> {
    let destination =
        transport.add_destination(identity, DestinationName::new("lxmf", "propagation")).await;
    {
        let mut destination = destination.lock().await;
        destination.set_proof_requested_callback(Box::new(|packet: &Packet| {
            packet.header.destination_type == DestinationType::Link
        }));
        destination.set_proof_strategy(ProofStrategy::App);
    }
    destination
}

#[cfg(test)]
#[path = "lxmf_destinations_tests.rs"]
mod tests;
