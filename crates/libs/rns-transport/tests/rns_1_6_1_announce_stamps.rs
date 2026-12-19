//! The transport's own announce validator against stamped announces from the
//! pinned Python RNS 1.6.1 reference (see the rns-core test of the same name).

use rns_core::stamp::StampCost;
use rns_transport::destination::DestinationAnnounce;
use rns_transport::packet::Packet;
use serde_json::Value;

#[test]
fn transport_judges_reference_announces_like_python() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../test-support/fixtures/rns_1_6_1_announce_stamps.json"
    ))
    .expect("reference fixture");
    for case in fixture["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("name");
        let raw = hex::decode(case["packet"].as_str().expect("packet")).expect("hex");
        let packet = Packet::from_bytes(&raw).expect("reference packet decodes");
        for expected in case["outcomes"].as_array().expect("outcomes") {
            let fp = u16::try_from(expected["required_fp"].as_u64().expect("fp")).expect("u16");
            let required = StampCost::from_fp(fp).expect("cost");
            let info = DestinationAnnounce::validate_with_stamp_cost(&packet, required)
                .unwrap_or_else(|err| panic!("{name}: {err:?}"));
            let label = format!("{name} at {fp}");
            assert_eq!(hex::encode(info.app_data), expected["app_data"], "{label}");
            assert_eq!(
                info.stamp.value().map(|value| u64::from(value.fp())),
                expected["value_fp"].as_u64(),
                "{label}"
            );
            assert_eq!(
                info.stamp.link_cost().map(|cost| u64::from(cost.fp())),
                expected["link_cost_fp"].as_u64(),
                "{label}"
            );
        }
    }
}
