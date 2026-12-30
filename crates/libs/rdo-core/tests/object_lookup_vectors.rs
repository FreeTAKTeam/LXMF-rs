//! Raw signed RNS announces under owner binding v2 (feature `rns`).

mod common;

use common::*;
use rdo_core::object::verify_announce;
use serde_json::Value as Json;

fn case(case: &Json) -> (Vec<u8>, [u8; 16]) {
    (hex(&case["announce_packet_hex"]), fixed(hex(&case["wanted_destination_hex"])))
}

#[test]
fn every_binding_announce_resolves_to_its_object() {
    let fixtures = fixtures_v2();
    for binding in fixtures["bindings"].as_array().expect("bindings") {
        let label = binding["label"].as_str().expect("label");
        let wanted: [u8; 16] = fixed(hex(&binding["destination_hex"]));
        let raw = hex(&binding["announce_packet_hex"]);
        let object = verify_announce(&raw, &wanted).expect(label);
        assert_eq!(object.destination(), wanted, "{label}");
        assert_eq!(object.key().0.to_vec(), hex(&binding["public_hex"]), "{label}");
        #[cfg(feature = "binding-v1")]
        assert!(
            rdo_core::lookup::verify_announce(&raw, &wanted).is_err(),
            "{label}: v1 must not accept v2"
        );
    }
}

#[test]
fn application_data_is_ignored() {
    let fixtures = fixtures_v2();
    let announce = &fixtures["announce_with_app_data"];
    assert_eq!(announce["expected"], "accept");
    let (raw, wanted) = case(announce);
    assert_eq!(verify_announce(&raw, &wanted).expect("valid announce").destination(), wanted);
}

#[test]
fn negative_lookups_are_rejected() {
    let fixtures = fixtures_v2();
    let cases = fixtures["negative_lookup"].as_array().expect("negative lookups");
    assert_eq!(cases.len(), 6);
    for negative in cases {
        assert_eq!(negative["expected"], "reject");
        let (raw, wanted) = case(negative);
        assert!(verify_announce(&raw, &wanted).is_err(), "{} must be rejected", negative["case"]);
    }
}
