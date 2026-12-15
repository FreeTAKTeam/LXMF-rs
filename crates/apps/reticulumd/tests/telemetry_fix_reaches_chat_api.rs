//! A Sideband telemetry frame arrives in a signed LXMF message, the daemon
//! decodes and stores it, and the MeshChat API serves it.
use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use base64::Engine;
use lxmf::inbound_decode::InboundPayloadMode;
use rand_core::OsRng;
use reticulum_daemon::inbound_delivery::decode_inbound_payload;
use reticulum_daemon::lxmf_bridge::build_wire_message;
use rns_core::identity::PrivateIdentity;
use rns_rpc::RpcDaemon;
use serde_json::{json, Value};
use tower::ServiceExt;

const SENT_AT: i64 = 1_790_522_229;

/// Time, battery, and either no position (nil, as Sideband packs it with no
/// fix) or the synthesized fix `meshchat-api`'s own test uses.
fn telemetry_frame(with_fix: bool) -> Vec<u8> {
    let bin = |bytes: &[u8]| rmpv::Value::Binary(bytes.to_vec());
    let position = if with_fix {
        rmpv::Value::Array(vec![
            bin(&45_123_456_i32.to_be_bytes()),
            bin(&(-63_123_456_i32).to_be_bytes()),
            bin(&0_i32.to_be_bytes()),
            bin(&0_u32.to_be_bytes()),
            bin(&0_i32.to_be_bytes()),
            bin(&250_u16.to_be_bytes()),
            rmpv::Value::from(SENT_AT),
        ])
    } else {
        rmpv::Value::Nil
    };
    let battery = rmpv::Value::Array(vec![
        rmpv::Value::F64(98.0),
        rmpv::Value::Boolean(false),
        rmpv::Value::Nil,
    ]);
    let frame = rmpv::Value::Map(vec![
        (rmpv::Value::from(1), rmpv::Value::from(SENT_AT)),
        (rmpv::Value::from(2), position),
        (rmpv::Value::from(4), battery),
    ]);
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &frame).expect("encode telemetry");
    bytes
}

/// The message as `GET /api/v1/lxmf-messages/conversation/<peer>` returns it,
/// after the daemon's own inbound decode and store.
async fn served_by_the_chat_api(frame: Vec<u8>) -> Value {
    let signer = PrivateIdentity::new_from_rand(OsRng);
    let mut source = [0u8; 16];
    source.copy_from_slice(signer.address_hash().as_slice());
    let destination = source;

    let fields = rmpv::Value::Map(vec![(rmpv::Value::from(2), rmpv::Value::Binary(frame))]);
    let mut packed = Vec::new();
    rmpv::encode::write_value(&mut packed, &fields).expect("encode fields");
    let wire = build_wire_message(
        source,
        destination,
        "",
        "where I am",
        Some(json!({
            "_lxmf_fields_msgpack_b64": base64::engine::general_purpose::STANDARD.encode(packed)
        })),
        &signer,
    )
    .expect("wire message");

    let record = decode_inbound_payload(destination, &wire, InboundPayloadMode::FullWire)
        .expect("decoded record");
    println!("FIELDS-AS-STORED {}", serde_json::to_string(&record.fields).expect("json"));
    let peer = record.source.clone();

    let daemon = Arc::new(RpcDaemon::test_instance());
    daemon.accept_inbound(record).expect("store inbound message");
    let app = meshchat_api::router(daemon, None);
    let request = Request::builder()
        .method("GET")
        .uri(format!("/api/v1/lxmf-messages/conversation/{peer}?count=1&order=desc"))
        .header("host", "127.0.0.1:8000")
        .body(Body::empty())
        .expect("request");
    let response = app.oneshot(request).await.expect("router response");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.expect("response bytes");
    let body: Value = serde_json::from_slice(&bytes).expect("json response");
    let message = body["lxmf_messages"][0].clone();
    println!("FIELDS-AS-SERVED {}", message["fields"]);
    message
}

#[tokio::test]
async fn a_frame_without_a_fix_is_served_with_its_time_and_battery() {
    let message = served_by_the_chat_api(telemetry_frame(false)).await;
    let telemetry = &message["fields"]["telemetry"];
    assert_eq!(telemetry["utc"], SENT_AT);
    assert_eq!(telemetry["battery"]["charge_percent"], 98.0);
    assert_eq!(telemetry["position"], Value::Null);
}

#[tokio::test]
async fn a_frame_with_a_fix_is_served_with_its_time_battery_and_position() {
    let message = served_by_the_chat_api(telemetry_frame(true)).await;
    let telemetry = &message["fields"]["telemetry"];
    assert_eq!(telemetry["utc"], SENT_AT, "the time the sender packed");
    assert_eq!(telemetry["battery"]["charge_percent"], 98.0, "the battery");
    assert_eq!(telemetry["position"]["latitude"], 45.123456, "the position");
}
