use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use lxmf_core::{MessageMethod, TransportMethod};
use lxmf_sdk::{
    Client, DeliveryState, LxmfSdk, MessageId, RouterStoragePolicyPatch, SdkBackend, SdkConfig,
    SendRequest, Severity, StartRequest,
};
use rand_core::OsRng;
use rns_transport::destination::{DestinationName, SingleInputDestination};
use rns_transport::hash::{AddressHash, Hash};
use rns_transport::resource::{ResourceEvent, ResourceEventKind};
use rns_transport::transport::{Transport, TransportConfig};
use serde_json::json;
use tokio::sync::broadcast;

use crate::delivery::{
    forced_representation, request_link_attempts, request_link_timeout, request_resource_timeout,
    requested_method, resolve_destination,
};
use crate::link_delivery::{await_resource_completion, await_resource_completion_with_cancel};
use crate::{
    InProcessBackend, InProcessBackendConfig, EXT_ACCEPTED_RESULT_ACK,
    EXT_DIRECT_PACKET_MAX_WIRE_BYTES, EXT_LINK_CONNECT_TIMEOUT_MS,
};

#[test]
fn lagging_cursor_reports_eviction_before_resuming_at_first_retained_event() {
    let limits = crate::InProcessBackendLimits { event_retention: 1, ..Default::default() };
    let mut state = crate::state::BackendState::new("test".into(), limits);
    for _ in 0..3 {
        state.record_event("sample", Severity::Info, json!({})).expect("record event");
    }
    let gap = state.poll(Some(&lxmf_sdk::EventCursor("0".into())), 1).expect("poll gap");
    assert_eq!(gap.dropped_count, 2);
    assert_eq!(gap.events.len(), 1);
    assert_eq!(gap.events[0].event_type, "StreamGap");
    assert_eq!(gap.events[0].payload["observed_seq_no"], 3);
    let next = state.poll(Some(&gap.next_cursor), 1).expect("resume from gap");
    assert_eq!(next.dropped_count, 0);
    assert_eq!(next.events[0].seq_no, 3);
}

fn request() -> SendRequest {
    SendRequest::new(
        "00112233445566778899aabbccddeeff",
        "ffeeddccbbaa99887766554433221100",
        json!({"content_base64": "aGVsbG8="}),
    )
}

#[test]
fn rnode_wire_budget_forces_direct_resource_representation() {
    let mut request = request();
    request.extensions =
        BTreeMap::from([(EXT_DIRECT_PACKET_MAX_WIRE_BYTES.to_owned(), json!(145))]);

    assert_eq!(
        forced_representation(&request, TransportMethod::Direct, MessageMethod::Packet, 146,),
        MessageMethod::Resource
    );
    assert_eq!(
        forced_representation(&request, TransportMethod::Direct, MessageMethod::Packet, 145,),
        MessageMethod::Packet
    );
}

#[test]
fn explicit_unknown_delivery_method_is_rejected() {
    let mut request = request();
    request.delivery_method = Some("teleport".to_owned());

    let error = requested_method(&request).expect_err("unknown mode must fail");
    assert_eq!(error.category, lxmf_sdk::ErrorCategory::Validation);
}

#[test]
fn accepted_result_uses_short_link_timeout_and_normal_resource_timeout() {
    let mut request = request();
    request.extensions.insert(EXT_ACCEPTED_RESULT_ACK.to_owned(), json!(true));
    assert_eq!(request_link_timeout(&request, Duration::from_secs(20)), Duration::from_secs(5));
    assert_eq!(request_link_attempts(&request, 3), 1);
    assert_eq!(
        request_resource_timeout(&request, Duration::from_secs(120)),
        Duration::from_secs(120)
    );

    request.extensions.insert(EXT_LINK_CONNECT_TIMEOUT_MS.to_owned(), json!(75_000));
    assert_eq!(request_link_timeout(&request, Duration::from_secs(20)), Duration::from_secs(75));
}

#[tokio::test]
async fn resource_wait_failure_runs_cancellation_before_returning() {
    let (_sender, mut receiver) = broadcast::channel(2);
    let expected_hash = Hash::new_from_slice(b"expected");
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancellation_observer = cancelled.clone();

    let error = await_resource_completion_with_cancel(
        &mut receiver,
        expected_hash,
        Duration::from_millis(10),
        async move {
            cancellation_observer.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .await
    .expect_err("timed-out resource must fail");

    assert_eq!(error.category, lxmf_sdk::ErrorCategory::Transport);
    assert_eq!(error.message, "resource transfer timed out");
    assert!(cancelled.load(Ordering::SeqCst));
}

#[tokio::test]
async fn resource_wait_success_does_not_cancel_completed_transfer() {
    let (sender, mut receiver) = broadcast::channel(2);
    let expected_hash = Hash::new_from_slice(b"expected");
    sender
        .send(ResourceEvent {
            hash: expected_hash,
            link_id: AddressHash::new_from_slice(b"link"),
            kind: ResourceEventKind::OutboundComplete,
        })
        .expect("queue completion");
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancellation_observer = cancelled.clone();

    await_resource_completion_with_cancel(
        &mut receiver,
        expected_hash,
        Duration::from_secs(1),
        async move {
            cancellation_observer.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .await
    .expect("matching completion succeeds");

    assert!(!cancelled.load(Ordering::SeqCst));
}

#[tokio::test]
async fn resource_wait_surfaces_cancellation_failure_with_transfer_error() {
    let (_sender, mut receiver) = broadcast::channel(2);
    let expected_hash = Hash::new_from_slice(b"expected");

    let error = await_resource_completion_with_cancel(
        &mut receiver,
        expected_hash,
        Duration::from_millis(10),
        async { Err(crate::delivery::transport_error("cancel dispatch failed")) },
    )
    .await
    .expect_err("failed cleanup must remain visible");

    assert_eq!(error.category, lxmf_sdk::ErrorCategory::Transport);
    assert!(error.message.contains("resource transfer timed out"));
    assert!(error.message.contains("cleanup failed: cancel dispatch failed"));
}

#[tokio::test]
async fn missing_destination_identity_requests_path_before_failing() {
    let identity = rns_transport::identity::PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new(
        "lxmf-runtime-identity-resolution-test",
        &identity,
        true,
    ));
    let mut iface = transport.iface_manager().lock().await.new_channel(4);
    let unknown = AddressHash::new([0x44; rns_transport::hash::ADDRESS_HASH_SIZE]);

    let error =
        match resolve_destination(&transport, unknown, "delivery", Duration::from_millis(55)).await
        {
            Ok(_) => panic!("unknown destination must remain unavailable"),
            Err(error) => error,
        };

    assert_eq!(error.category, lxmf_sdk::ErrorCategory::Transport);
    assert!(error.message.contains("after path resolution"));
    let path_request = iface.tx_channel.try_recv().expect("path request must be broadcast");
    assert_eq!(
        &path_request.packet.data.as_slice()[..rns_transport::hash::ADDRESS_HASH_SIZE],
        unknown.as_slice()
    );
}

#[tokio::test]
async fn resource_send_only_succeeds_after_matching_outbound_completion() {
    let (sender, mut receiver) = broadcast::channel(4);
    let expected_hash = Hash::new_from_slice(b"expected");
    sender
        .send(ResourceEvent {
            hash: Hash::new_from_slice(b"other"),
            link_id: AddressHash::new_from_slice(b"link"),
            kind: ResourceEventKind::OutboundComplete,
        })
        .expect("queue unrelated completion");
    sender
        .send(ResourceEvent {
            hash: expected_hash,
            link_id: AddressHash::new_from_slice(b"link"),
            kind: ResourceEventKind::OutboundComplete,
        })
        .expect("queue matching completion");

    await_resource_completion(&mut receiver, expected_hash, Duration::from_secs(1))
        .await
        .expect("matching completion acknowledges resource send");
}

#[tokio::test]
async fn failed_resource_is_reported_and_cleanup_is_attempted() {
    let (sender, mut receiver) = broadcast::channel(2);
    let expected_hash = Hash::new_from_slice(b"expected");
    sender
        .send(ResourceEvent {
            hash: expected_hash,
            link_id: AddressHash::new_from_slice(b"link"),
            kind: ResourceEventKind::OutboundFailed,
        })
        .expect("queue failure");
    let cleanup_attempted = Arc::new(AtomicBool::new(false));
    let cleanup_observer = cleanup_attempted.clone();

    let error = await_resource_completion_with_cancel(
        &mut receiver,
        expected_hash,
        Duration::from_secs(1),
        async move {
            cleanup_observer.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .await
    .expect_err("failed resource must fail send and attempt cleanup");

    assert_eq!(error.category, lxmf_sdk::ErrorCategory::Transport);
    assert_eq!(error.message, "resource transfer failed");
    assert!(cleanup_attempted.load(Ordering::SeqCst));
}

#[tokio::test]
async fn cancelled_resource_is_reported_and_cleanup_is_attempted() {
    let (sender, mut receiver) = broadcast::channel(2);
    let expected_hash = Hash::new_from_slice(b"expected");
    sender
        .send(ResourceEvent {
            hash: expected_hash,
            link_id: AddressHash::new_from_slice(b"link"),
            kind: ResourceEventKind::OutboundCancelled,
        })
        .expect("queue cancellation");
    let cleanup_attempted = Arc::new(AtomicBool::new(false));
    let cleanup_observer = cleanup_attempted.clone();

    let error = await_resource_completion_with_cancel(
        &mut receiver,
        expected_hash,
        Duration::from_secs(1),
        async move {
            cleanup_observer.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .await
    .expect_err("cancelled resource must not appear successful");

    assert_eq!(error.category, lxmf_sdk::ErrorCategory::Transport);
    assert_eq!(error.message, "resource transfer cancelled");
    assert!(cleanup_attempted.load(Ordering::SeqCst));
}

#[tokio::test]
async fn rejected_resource_is_reported_and_cleanup_is_attempted() {
    let (sender, mut receiver) = broadcast::channel(2);
    let expected_hash = Hash::new_from_slice(b"expected");
    sender
        .send(ResourceEvent {
            hash: expected_hash,
            link_id: AddressHash::new_from_slice(b"link"),
            kind: ResourceEventKind::OutboundRejected,
        })
        .expect("queue rejection");
    let cleanup_attempted = Arc::new(AtomicBool::new(false));
    let cleanup_observer = cleanup_attempted.clone();

    let error = await_resource_completion_with_cancel(
        &mut receiver,
        expected_hash,
        Duration::from_secs(1),
        async move {
            cleanup_observer.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .await
    .expect_err("rejected resource must not appear successful");

    assert_eq!(error.category, lxmf_sdk::ErrorCategory::Transport);
    assert_eq!(error.message, "resource transfer rejected");
    assert!(cleanup_attempted.load(Ordering::SeqCst));
}

#[tokio::test]
async fn delivery_updates_drive_status_snapshot_and_events() {
    let identity = rns_transport::identity::PrivateIdentity::new_from_rand(OsRng);
    let transport = std::sync::Arc::new(Transport::new(TransportConfig::new(
        "lxmf-runtime-state-test",
        &identity,
        true,
    )));
    let source =
        SingleInputDestination::new(identity.clone(), DestinationName::new("lxmf", "delivery"))
            .desc
            .address_hash;
    let backend = InProcessBackend::new(InProcessBackendConfig::new(
        "runtime-test",
        tokio::runtime::Handle::current(),
        transport,
        identity,
        source,
    ));
    let message_id = MessageId("message-1".to_owned());

    backend
        .record_delivery(&message_id, DeliveryState::InFlight, None)
        .expect("record in-flight delivery");
    assert_eq!(backend.snapshot().expect("snapshot").in_flight_messages, 1);

    #[cfg(feature = "async-events")]
    let tail = {
        use lxmf_sdk::{SdkBackendAsyncEvents, SubscriptionStart};
        backend.subscribe_events(SubscriptionStart::Tail).expect("subscribe at high watermark")
    };
    backend
        .record_delivery(&message_id, DeliveryState::Delivered, None)
        .expect("record delivered state");
    #[cfg(feature = "async-events")]
    {
        let batch = backend.poll_events(tail.cursor, 16).expect("read from subscription");
        assert_eq!(batch.events.len(), 1);
        assert_eq!(batch.events[0].payload["state"], "delivered");
    }
    let status = backend.status(message_id).expect("status query").expect("delivery status");
    assert!(status.terminal);
    assert_eq!(status.state, DeliveryState::Delivered);
    assert_eq!(backend.snapshot().expect("snapshot").in_flight_messages, 0);
    backend
        .record_event("reticulum.packet_received", Severity::Info, json!({"bytes": 3}))
        .expect("record transport event");
    let events = backend.poll_events(None, 16).expect("events").events;
    assert_eq!(events.len(), 3);
    assert_eq!(events[2].event_type, "reticulum.packet_received");
}

#[tokio::test]
async fn sdk_client_starts_with_in_process_backend_capability_contract() {
    let identity = rns_transport::identity::PrivateIdentity::new_from_rand(OsRng);
    let transport = std::sync::Arc::new(Transport::new(TransportConfig::new(
        "lxmf-runtime-lifecycle-test",
        &identity,
        true,
    )));
    let source =
        SingleInputDestination::new(identity.clone(), DestinationName::new("lxmf", "delivery"))
            .desc
            .address_hash;
    let backend = InProcessBackend::new(InProcessBackendConfig::new(
        "runtime-lifecycle-test",
        tokio::runtime::Handle::current(),
        transport,
        identity,
        source,
    ));
    let client = Client::new(backend);
    let mut config = SdkConfig::desktop_local_default();
    config.rpc_backend = None;

    let handle = client
        .start(StartRequest::new(config))
        .expect("in-process backend must satisfy the desktop local runtime contract");

    assert!(handle
        .effective_capabilities
        .iter()
        .any(|capability| capability == "sdk.capability.idempotency_ttl"));
}

#[tokio::test]
async fn in_process_backend_implements_typed_router_management_contract() {
    let identity = rns_transport::identity::PrivateIdentity::new_from_rand(OsRng);
    let transport = std::sync::Arc::new(Transport::new(TransportConfig::new(
        "router-management-test",
        &identity,
        true,
    )));
    let source =
        SingleInputDestination::new(identity.clone(), DestinationName::new("lxmf", "delivery"))
            .desc
            .address_hash;
    let backend = InProcessBackend::new(InProcessBackendConfig::new(
        "router-management-test",
        tokio::runtime::Handle::current(),
        transport,
        identity,
        source,
    ));
    let policy = backend
        .set_router_storage_policy(RouterStoragePolicyPatch {
            message_limit_bytes: Some(2_000_000),
            information_limit_bytes: Some(500_000),
            retain_node_lxms: Some(true),
        })
        .expect("set router policy");
    assert_eq!(policy.message_limit_bytes, Some(2_000_000));
    assert!(policy.retain_node_lxms);
    assert_eq!(backend.router_stats().expect("stats").storage_policy, policy);
}

/// `LXMessage.send` packs `self.packed[DESTINATION_LENGTH:]` into an
/// opportunistic packet: the destination rides in the packet header, and a
/// receiver prepends its own hash before unpacking. Sending the whole wire
/// gave the receiver the hash twice, and nothing it could verify.
#[test]
fn an_opportunistic_packet_carries_the_wire_without_its_destination_prefix() {
    let destination = rns_transport::hash::AddressHash::new([0x11; 16]);
    let mut wire = destination.as_slice().to_vec();
    wire.extend_from_slice(&[0x22; 16]);
    wire.extend_from_slice(b"signature and payload");

    assert_eq!(super::delivery::opportunistic_packet_data(&wire, &destination), &wire[16..]);

    let other = rns_transport::hash::AddressHash::new([0x33; 16]);
    assert_eq!(
        super::delivery::opportunistic_packet_data(&wire, &other),
        &wire[..],
        "a wire that does not start with the destination is left alone"
    );
}

#[tokio::test]
async fn serialized_opportunistic_boundary_uses_packets_before_link_fallback() {
    use base64::Engine as _;
    use rns_transport::iface::{IfaceSource, RxMessage};
    use rns_transport::packet::PacketType;

    let identity = rns_transport::identity::PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("size-boundary", &identity, true));
    let source =
        SingleInputDestination::new(identity.clone(), DestinationName::new("lxmf", "delivery"))
            .desc
            .address_hash;
    let mut remote = SingleInputDestination::new(
        rns_transport::identity::PrivateIdentity::new_from_rand(OsRng),
        DestinationName::new("lxmf", "delivery"),
    );
    let mut channel = transport.iface_manager().lock().await.new_channel(16);
    let mut announces = transport.recv_announces().await;
    channel
        .rx_channel
        .send(RxMessage {
            address: channel.address,
            packet: remote.announce(OsRng, None).expect("announce"),
            source: IfaceSource::None,
        })
        .await
        .expect("inject peer announce");
    tokio::time::timeout(Duration::from_secs(1), announces.recv())
        .await
        .expect("learn identity")
        .expect("announce event");

    for content_size in [286, 287, 288] {
        while channel.tx_channel.try_recv().is_ok() {}
        let mut request = SendRequest::new(
            source.to_hex_string(),
            remote.desc.address_hash.to_hex_string(),
            json!({"content_base64": base64::engine::general_purpose::STANDARD.encode(vec![b'x'; content_size])}),
        );
        request.delivery_method = Some("opportunistic".into());
        let result = crate::delivery::send(
            crate::delivery::SendContext {
                transport: &transport,
                identity: &identity,
                source_destination: source,
                propagation_relay: None,
                link_connect_timeout: Duration::from_millis(25),
                link_connect_attempts: 1,
                resource_transfer_timeout: Duration::from_secs(1),
            },
            &request,
        )
        .await;
        let transmitted = tokio::time::timeout(Duration::from_secs(1), channel.tx_channel.recv())
            .await
            .expect("wire output")
            .expect("packet")
            .packet;
        if content_size <= 287 {
            let report = result.expect("a fitting message must not wait for a Link");
            assert_eq!(report.method, crate::delivery::DeliveryMethod::Opportunistic);
            assert_eq!(transmitted.header.packet_type, PacketType::Data);
            let (plaintext, _) = remote
                .decrypt_with_ratchets(transmitted.data.as_slice())
                .expect("recipient decrypts opportunistic packet");
            let mut wire = remote.desc.address_hash.as_slice().to_vec();
            wire.extend_from_slice(&plaintext);
            assert_eq!(wire.len(), content_size + 112);
            let message = lxmf_core::WireMessage::unpack(&wire).expect("received LXMF");
            assert_eq!(
                message.payload.content.expect("content").as_ref(),
                vec![b'x'; content_size]
            );
            assert!(channel.tx_channel.try_recv().is_err(), "no extra Link fallback");
        } else {
            assert!(result.is_err(), "unanswered Link must not report delivery");
            assert_eq!(transmitted.header.packet_type, PacketType::LinkRequest);
        }
    }
}
