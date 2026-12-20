//! Link request keys stamped and judged by the pinned Python RNS 1.6.1
//! reference (`tools/scripts/generate_rns_1_6_1_link_request_stamp_vectors.py`).

use rand_core::OsRng;
use rns_core::stamp::{
    check_link_request_stamp, generate_stamped_key, link_request_stamp_material, StampCost,
    StampSearch,
};
use serde_json::Value;

fn bytes<const N: usize>(value: &Value) -> [u8; N] {
    hex::decode(value.as_str().expect("hex field")).expect("hex").try_into().expect("length")
}

#[test]
fn rust_values_reference_link_request_keys_like_python() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../test-support/fixtures/rns_1_6_1_link_request_stamps.json"
    ))
    .expect("reference fixture");
    assert_eq!(fixture["reference"], "cff4d03fdbd6bfb63b765280cd944756ac5cce8d");
    let mut checked = 0;
    for case in fixture["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("name");
        let destination: [u8; 16] = bytes(&case["destination"]);
        let public_key: [u8; 32] = bytes(&case["public_key"]);
        let verifying_key: [u8; 32] = bytes(&case["verifying_key"]);
        for expected in case["outcomes"].as_array().expect("outcomes") {
            let fp = expected["required_fp"].as_u64().expect("fp") as u16;
            let required = StampCost::from_fp(fp).expect("cost");
            let stamp =
                check_link_request_stamp(&destination, &public_key, &verifying_key, required);
            assert_eq!(Some(u64::from(stamp.value.fp())), expected["value_fp"].as_u64(), "{name}");
            assert_eq!(stamp.valid, expected["valid"] == true, "{name} at {fp}");
            checked += 1;
        }
    }
    assert_eq!(checked, 6);
}

#[test]
fn a_mined_request_key_meets_its_cost() {
    let destination = [7u8; 16];
    let verifying_key = [9u8; 32];
    let cost = StampCost::from_cost(6.0).expect("cost");
    let material = link_request_stamp_material(&destination, &verifying_key);
    let StampSearch::Found { result, .. } =
        generate_stamped_key(&material, cost, &mut OsRng, None, || false)
    else {
        panic!("search without a limit finds a key");
    };
    let stamp = check_link_request_stamp(&destination, &result.public_key, &verifying_key, cost);
    assert!(stamp.valid && stamp.value.fp() >= cost.fp().into());
}
