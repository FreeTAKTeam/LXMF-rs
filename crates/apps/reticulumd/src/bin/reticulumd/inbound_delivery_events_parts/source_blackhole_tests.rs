//! Production-path regressions for the inbound source-identity blackhole
//! check (LXMF 1.2.0 `source_blackholed`, issue #648).

use super::{accept_delivery_packet, accept_delivery_resource};
use crate::inbound_worker::propagation::ingest_propagation_envelope_with_transport;
use lxmf::WireMessage;
use rand_core::OsRng;
use reticulum_daemon::lxmf_bridge::build_wire_message_with_options;
use reticulum_daemon::lxmf_stamps::generate_propagation_stamp;
use rns_rpc::{RpcDaemon, RpcRequest};
use rns_transport::destination::{DestinationName, SingleInputDestination};
use rns_transport::identity::PrivateIdentity;
use rns_transport::identity_bridge::{
    to_core_identity, to_core_private_identity, to_transport_private_identity,
};
use rns_transport::transport::{ReceivedPayloadMode, Transport, TransportConfig};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::sync::Mutex as TokioMutex;

/// Shared by the fetched and downloaded propagation path tests.
pub(crate) struct Context {
    pub(crate) transport: Transport,
    pub(crate) delivery_destination: Arc<TokioMutex<SingleInputDestination>>,
    source_private: PrivateIdentity,
    source_hash: [u8; 16],
    destination_hash: [u8; 16],
}

impl Context {
    pub(crate) async fn new() -> Self {
        let delivery_private = PrivateIdentity::new_from_rand(OsRng);
        let source_private = PrivateIdentity::new_from_rand(OsRng);
        let transport_identity =
            to_transport_private_identity(&to_core_private_identity(&delivery_private));
        let transport = Transport::new(TransportConfig::new("test", &transport_identity, true));
        let delivery_destination = Arc::new(TokioMutex::new(SingleInputDestination::new(
            delivery_private,
            DestinationName::new("lxmf", "delivery"),
        )));
        let mut source_destination = SingleInputDestination::new(
            source_private.clone(),
            DestinationName::new("lxmf", "delivery"),
        );
        let mut destination_hash = [0u8; 16];
        destination_hash
            .copy_from_slice(delivery_destination.lock().await.desc.address_hash.as_slice());
        let mut source_hash = [0u8; 16];
        source_hash.copy_from_slice(source_destination.desc.address_hash.as_slice());
        remember_source_destination(&transport, &mut source_destination).await;
        Self { transport, delivery_destination, source_private, source_hash, destination_hash }
    }

    pub(crate) async fn blackhole_source(&self) {
        let identity = self.source_private.as_identity().address_hash;
        self.transport.set_identity_blackholed(identity, true).await;
    }

    /// An unstamped propagation transient addressed to the local destination.
    pub(crate) async fn propagation_transient(&self, title: &str) -> Vec<u8> {
        let destination = self.delivery_destination.lock().await;
        let message = WireMessage::unpack(&self.wire(title)).expect("wire unpack");
        message
            .pack_propagation_transient_with_rng(
                &to_core_identity(destination.identity.as_identity()),
                OsRng,
            )
            .expect("propagation transient")
            .0
    }

    fn wire(&self, title: &str) -> Vec<u8> {
        build_wire_message_with_options(
            self.source_hash,
            self.destination_hash,
            title,
            "source blackhole content",
            None,
            &to_core_private_identity(&self.source_private),
            None,
            None,
            None,
        )
        .expect("wire")
    }
}

async fn remember_source_destination(
    transport: &Transport,
    source_destination: &mut SingleInputDestination,
) {
    let iface_channel = transport.iface_manager().lock().await.new_channel(16);
    let iface = *iface_channel.address();
    let source_address = source_destination.desc.address_hash;
    let announce = source_destination.announce(OsRng, None).expect("source announce");
    iface_channel
        .rx_channel
        .send(rns_transport::iface::RxMessage {
            address: iface,
            packet: announce,
            source: rns_transport::iface::IfaceSource::None,
        })
        .await
        .expect("send source announce");
    for _ in 0..80 {
        if transport.destination_identity(&source_address).await.is_some() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("transport should learn source destination identity from announce");
}

fn stored_message_count(daemon: &RpcDaemon) -> usize {
    let messages = daemon
        .handle_rpc(RpcRequest { id: 648, method: "list_messages".to_string(), params: None })
        .expect("list messages")
        .result
        .expect("list messages result");
    messages["messages"].as_array().expect("message items").len()
}

fn drained_event_types(daemon: &RpcDaemon) -> Vec<(String, serde_json::Value)> {
    std::iter::from_fn(|| daemon.take_event())
        .map(|event| (event.event_type, event.payload))
        .collect()
}

pub(crate) fn assert_source_blackholed_drop(daemon: &RpcDaemon, context: &Context, kind: &str) {
    assert_eq!(stored_message_count(daemon), 0, "blackholed source must not be stored");
    let events = drained_event_types(daemon);
    assert!(
        !events.iter().any(|(event_type, _)| event_type == "inbound"),
        "blackholed source must not emit an inbound event: {events:?}"
    );
    let (_, drop) = events
        .iter()
        .find(|(event_type, _)| event_type == "inbound_dropped")
        .expect("source blackhole drop event");
    assert_eq!(drop["reason"], json!("source_blackholed"));
    assert_eq!(drop["delivery_kind"], json!(kind));
    assert_eq!(drop["detail"], json!("source identity is blackholed"));
    // The source hash is a structured, redacted key; default redaction hashes it.
    let digest = hex::encode(Sha256::digest(hex::encode(context.source_hash).as_bytes()));
    assert_eq!(drop["source_hash"], json!(format!("sha256:{}", &digest[..16])));
}

#[tokio::test]
async fn direct_packet_from_blackholed_source_is_dropped_before_storage() {
    let daemon = RpcDaemon::test_instance();
    let context = Context::new().await;
    let wire = context.wire("direct blackholed");
    context.blackhole_source().await;
    while daemon.take_event().is_some() {}

    let admitted = accept_delivery_packet(
        &daemon,
        &context.transport,
        hex::encode(context.destination_hash).as_str(),
        context.destination_hash,
        &wire,
        ReceivedPayloadMode::FullWire,
    )
    .await;

    assert!(!admitted, "blackholed direct packet must not be admitted");
    assert_source_blackholed_drop(&daemon, &context, "packet");
}

#[tokio::test]
async fn opportunistic_packet_from_blackholed_source_is_dropped_before_storage() {
    let daemon = RpcDaemon::test_instance();
    let context = Context::new().await;
    let wire = context.wire("opportunistic blackholed");
    context.blackhole_source().await;
    while daemon.take_event().is_some() {}

    let admitted = accept_delivery_packet(
        &daemon,
        &context.transport,
        hex::encode(context.destination_hash).as_str(),
        context.destination_hash,
        &wire[16..],
        ReceivedPayloadMode::DestinationStripped,
    )
    .await;

    assert!(!admitted, "blackholed opportunistic packet must not be admitted");
    assert_source_blackholed_drop(&daemon, &context, "packet");
}

#[tokio::test]
async fn direct_resource_from_blackholed_source_is_dropped_before_storage() {
    let daemon = RpcDaemon::test_instance();
    let context = Context::new().await;
    let wire = context.wire("resource blackholed");
    context.blackhole_source().await;
    while daemon.take_event().is_some() {}

    accept_delivery_resource(&daemon, &context.transport, context.destination_hash, &wire).await;

    assert_source_blackholed_drop(&daemon, &context, "resource");
}

#[tokio::test]
async fn direct_packet_from_unblackholed_source_is_still_delivered() {
    let daemon = RpcDaemon::test_instance();
    let context = Context::new().await;
    let wire = context.wire("direct cleared");
    context.blackhole_source().await;
    let identity = context.source_private.as_identity().address_hash;
    context.transport.set_identity_blackholed(identity, false).await;
    while daemon.take_event().is_some() {}

    let admitted = accept_delivery_packet(
        &daemon,
        &context.transport,
        hex::encode(context.destination_hash).as_str(),
        context.destination_hash,
        &wire,
        ReceivedPayloadMode::FullWire,
    )
    .await;

    assert!(admitted, "a source that is not blackholed must still be delivered");
    assert_eq!(stored_message_count(&daemon), 1);
    assert!(drained_event_types(&daemon).iter().any(|(event_type, _)| event_type == "inbound"));
}

#[tokio::test]
async fn locally_decrypted_propagated_message_from_blackholed_source_is_dropped() {
    let daemon = RpcDaemon::test_instance();
    daemon
        .handle_rpc(RpcRequest {
            id: 649,
            method: "propagation_enable".to_string(),
            params: Some(json!({ "enabled": true, "target_cost": 1 })),
        })
        .expect("enable propagation");
    let context = Context::new().await;
    let wire = context.wire("propagated blackholed");
    let envelope = {
        let destination = context.delivery_destination.lock().await;
        let message = WireMessage::unpack(&wire).expect("wire unpack");
        let (transient, transient_id) = message
            .pack_propagation_transient_with_rng(
                &to_core_identity(destination.identity.as_identity()),
                OsRng,
            )
            .expect("propagation transient");
        let stamp = generate_propagation_stamp(&transient_id, 1).expect("propagation stamp");
        WireMessage::pack_propagation_envelope(1.0, &transient, Some(&stamp))
            .expect("propagation envelope")
    };
    context.blackhole_source().await;
    while daemon.take_event().is_some() {}

    let ingested = ingest_propagation_envelope_with_transport(
        &daemon,
        &envelope,
        Some(&context.delivery_destination),
        Some(&context.transport),
    )
    .await
    .expect("ingest propagation envelope");

    assert_eq!(ingested, 1, "the transient is consumed as locally processed");
    assert_source_blackholed_drop(&daemon, &context, "propagation");
}
