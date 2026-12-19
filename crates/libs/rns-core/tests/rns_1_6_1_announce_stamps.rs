//! Stamped announces built and judged by the pinned Python RNS 1.6.1
//! reference (`tools/scripts/generate_rns_1_6_1_announce_stamp_vectors.py`).

use rns_core::destination::DestinationAnnounce;
use rns_core::packet::{Packet, PACKET_MDU};
use rns_core::stamp::{AnnounceStamp, StampCost};
use serde_json::Value;

fn cases() -> Vec<Value> {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../test-support/fixtures/rns_1_6_1_announce_stamps.json"
    ))
    .expect("reference fixture");
    assert_eq!(fixture["reference"], "cff4d03fdbd6bfb63b765280cd944756ac5cce8d");
    fixture["cases"].as_array().expect("cases").clone()
}

fn optional(value: &Value) -> Option<u64> {
    value.as_u64()
}

#[test]
fn rust_judges_reference_announces_like_python() {
    let cases = cases();
    assert!(cases.len() >= 9);
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let raw = hex::decode(case["packet"].as_str().expect("packet")).expect("hex");
        let packet = Packet::from_bytes(&raw).expect("reference packet decodes");
        for expected in case["outcomes"].as_array().expect("outcomes") {
            let fp = u16::try_from(expected["required_fp"].as_u64().expect("fp")).expect("u16");
            let required = StampCost::from_fp(fp).expect("cost");
            let mut buffer = [0u8; PACKET_MDU];
            let info = DestinationAnnounce::validate_with_buffer_and_stamp_cost(
                &packet,
                &mut buffer,
                required,
            )
            .unwrap_or_else(|err| panic!("{name}: {err:?}"));
            let label = format!("{name} at {fp}");
            assert_eq!(hex::encode(info.app_data), expected["app_data"], "{label}");
            assert_eq!(
                !matches!(info.stamp, AnnounceStamp::Unstamped),
                expected["stamped"].as_bool().expect("stamped"),
                "{label}"
            );
            assert_eq!(
                info.stamp.value().map(|value| u64::from(value.fp())),
                optional(&expected["value_fp"]),
                "{label}"
            );
            assert_eq!(
                info.stamp.link_cost().map(|cost| u64::from(cost.fp())),
                optional(&expected["link_cost_fp"]),
                "{label}"
            );
        }
    }
}

#[test]
fn default_validation_requires_destination_cost() {
    for case in cases() {
        let raw = hex::decode(case["packet"].as_str().expect("packet")).expect("hex");
        let packet = Packet::from_bytes(&raw).expect("decodes");
        let mut buffer = [0u8; PACKET_MDU];
        let explicit = DestinationAnnounce::validate_with_buffer_and_stamp_cost(
            &packet,
            &mut buffer,
            StampCost::DESTINATION_COST,
        )
        .expect("valid")
        .stamp;
        assert_eq!(DestinationAnnounce::validate(&packet).expect("valid").stamp, explicit);
    }
}
