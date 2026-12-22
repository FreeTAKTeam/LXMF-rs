use alloc::vec;
use alloc::vec::Vec;

use rmpv::Value;
use rns_core::stamp::StampCost;

use super::*;

fn encode(value: &Value) -> Vec<u8> {
    rmp_serde::to_vec(value).expect("encode")
}

fn cost(value: f64) -> StampCost {
    StampCost::from_cost(value).expect("cost")
}

fn pn_announce(costs: Value, exact: Option<Value>) -> Vec<u8> {
    let mut values = vec![
        Value::Boolean(false),
        Value::from(1_766_000_000_i64),
        Value::Boolean(true),
        Value::from(256_i64),
        Value::from(10_240_i64),
        costs,
        Value::Map(Vec::new()),
    ];
    values.extend(exact);
    encode(&Value::Array(values))
}

fn triple(a: Value, b: Value, c: Value) -> Value {
    Value::Array(vec![a, b, c])
}

/// `LXMRouter.get_announce_app_data` in LXMF 1.3.1 for `stamp_cost=16.5`,
/// byte for byte as `RNS.vendor.umsgpack` packs it: `[b"Alice", 17,
/// [SF_COMPRESSION], 16.5]` with the float as a big-endian double.
const LXMF_1_3_1_DELIVERY_APP_DATA: &str = "94c405416c696365119101cb4030800000000000";

#[test]
fn delivery_announce_from_lxmf_1_3_1_reads_the_exact_slot() {
    let data = hex::decode(LXMF_1_3_1_DELIVERY_APP_DATA).expect("hex");
    assert_eq!(stamp_cost_from_app_data(Some(&data)), Some(17));
    assert_eq!(stamp_cost_value_from_app_data(Some(&data)), Some(cost(16.5)));
}

#[test]
fn delivery_announce_without_a_cost_stays_without_one() {
    let data = encode(&Value::Array(vec![
        Value::Binary(b"Alice".to_vec()),
        Value::Nil,
        Value::Array(vec![Value::from(1)]),
        Value::Nil,
    ]));
    assert_eq!(stamp_cost_from_app_data(Some(&data)), None);
    assert_eq!(stamp_cost_value_from_app_data(Some(&data)), None);
}

#[test]
fn delivery_announce_from_older_peers_keeps_its_integer_cost() {
    let data = encode(&Value::Array(vec![
        Value::Binary(b"Alice".to_vec()),
        Value::from(8),
        Value::Array(vec![Value::from(1)]),
    ]));
    assert_eq!(stamp_cost_from_app_data(Some(&data)), Some(8));
    assert_eq!(stamp_cost_value_from_app_data(Some(&data)), Some(cost(8.0)));

    let above_cap = encode(&Value::Array(vec![Value::Binary(b"Alice".to_vec()), Value::from(200)]));
    assert_eq!(stamp_cost_from_app_data(Some(&above_cap)), Some(200));
    assert_eq!(stamp_cost_value_from_app_data(Some(&above_cap)), Some(StampCost::MAX));
}

#[test]
fn delivery_announce_with_a_float_in_slot_one_rounds_up() {
    // The planned post-1.6.2 form puts the exact cost in slot 1.
    let data = encode(&Value::Array(vec![Value::Binary(b"Alice".to_vec()), Value::F64(16.25)]));
    assert_eq!(stamp_cost_from_app_data(Some(&data)), Some(17));
    assert_eq!(stamp_cost_value_from_app_data(Some(&data)), Some(cost(16.25)));

    let negative = encode(&Value::Array(vec![Value::Binary(b"Alice".to_vec()), Value::F64(-1.0)]));
    assert_eq!(stamp_cost_from_app_data(Some(&negative)), None);
}

#[test]
fn delivery_capability_metadata_in_slot_two_does_not_hide_the_cost() {
    // Rust announces RCH capabilities as binary metadata in slot 2.
    let data = encode(&Value::Array(vec![
        Value::Binary(b"Alice".to_vec()),
        Value::from(9),
        Value::Binary(vec![0x80]),
    ]));
    assert_eq!(stamp_cost_from_app_data(Some(&data)), Some(9));
}

#[test]
fn propagation_announce_from_lxmf_1_3_1_reads_slot_seven() {
    let data = pn_announce(
        triple(Value::from(17), Value::from(4), Value::from(26)),
        Some(triple(Value::F64(16.5), Value::F64(3.5), Value::F64(25.75))),
    );
    assert_eq!(validate_pn_announce_data(&data), Ok(()));
    assert_eq!(pn_stamp_cost_from_app_data(Some(&data)), Some(17));
    assert_eq!(
        pn_stamp_costs_value_from_app_data(Some(&data)),
        Some(PnStampCosts {
            stamp_cost: cost(16.5),
            flexibility: cost(3.5),
            peering_cost: cost(25.75),
        })
    );
}

#[test]
fn propagation_announce_from_older_peers_reads_slot_five() {
    let data = pn_announce(triple(Value::from(16), Value::from(3), Value::from(18)), None);
    assert_eq!(validate_pn_announce_data(&data), Ok(()));
    assert_eq!(pn_stamp_cost_from_app_data(Some(&data)), Some(16));
    assert_eq!(
        pn_stamp_costs_value_from_app_data(Some(&data)).map(|costs| costs.peering_cost),
        Some(cost(18.0))
    );
}

#[test]
fn propagation_announce_accepts_floats_in_slot_five() {
    // Python validates the costs with `float()`, so floats were never invalid
    // there; LXMF 1.3.1 plans to move the exact costs into slot 5.
    let data = pn_announce(triple(Value::F64(15.5), Value::F64(3.0), Value::from(18)), None);
    assert_eq!(validate_pn_announce_data(&data), Ok(()));
    assert_eq!(pn_stamp_cost_from_app_data(Some(&data)), Some(16));
}

#[test]
fn propagation_announce_with_a_malformed_slot_seven_is_invalid() {
    let costs = || triple(Value::from(16), Value::from(3), Value::from(18));
    let not_a_list = pn_announce(costs(), Some(Value::from("16.5")));
    assert_eq!(
        validate_pn_announce_data(&not_a_list),
        Err(PnAnnounceParseError::InvalidStampCosts)
    );
    let short = pn_announce(costs(), Some(Value::Array(vec![Value::F64(16.5)])));
    assert_eq!(
        validate_pn_announce_data(&short),
        Err(PnAnnounceParseError::InvalidStampCostValues)
    );
    let text =
        pn_announce(costs(), Some(triple(Value::F64(1.0), Value::from("x"), Value::F64(1.0))));
    assert_eq!(validate_pn_announce_data(&text), Err(PnAnnounceParseError::InvalidStampCostValues));
    assert_eq!(pn_stamp_cost_from_app_data(Some(&text)), None);
}

/// `LXMRouter.get_propagation_node_app_data` in LXMF 1.3.2 (`15ca16f`) with
/// the default costs and the limits `lxmd` reads with `as_float` (256.0 and
/// 10240.0), at timebase 1766000000: `[False, 1766000000, True, 256.0,
/// 10240.0, [23, 3, 24], {impl: "lxmd", version: "1.3.2"}, [22.5, 3.0,
/// 23.2]]`. Generated with the pinned reference; Python validates it.
const LXMF_1_3_2_PN_APP_DATA: &str = "98c2ce69430580c3cb4070000000000000cb40c40000000000009317031882ccfea46c786d6400a5312e332e3293cb4036800000000000cb4008000000000000cb4037333333333333";

#[test]
fn propagation_announce_from_lxmf_1_3_2_with_float_limits_is_valid() {
    let data = hex::decode(LXMF_1_3_2_PN_APP_DATA).expect("hex");
    assert_eq!(validate_pn_announce_data(&data), Ok(()));
    assert_eq!(pn_stamp_cost_from_app_data(Some(&data)), Some(23));
    assert_eq!(
        pn_stamp_costs_value_from_app_data(Some(&data)),
        Some(PnStampCosts {
            stamp_cost: cost(22.5),
            flexibility: cost(3.0),
            peering_cost: cost(23.2),
        })
    );
}

#[test]
fn propagation_announce_limits_follow_python_int() {
    let with_limits = |transfer: Value, sync: Value| {
        let values = vec![
            Value::Boolean(false),
            Value::from(1_766_000_000_i64),
            Value::Boolean(true),
            transfer,
            sync,
            triple(Value::from(16), Value::from(3), Value::from(18)),
            Value::Map(Vec::new()),
        ];
        encode(&Value::Array(values))
    };
    for (transfer, sync) in [
        (Value::F64(0.38), Value::F64(10240.5)),
        (Value::Boolean(true), Value::from(10240)),
        (Value::from("256"), Value::from(" 10240 ")),
    ] {
        assert_eq!(validate_pn_announce_data(&with_limits(transfer, sync)), Ok(()));
    }
    for (transfer, sync) in [
        (Value::F64(f64::NAN), Value::from(10240)),
        (Value::from(256), Value::F64(f64::INFINITY)),
        (Value::from("256.0"), Value::from(10240)),
        (Value::Nil, Value::from(10240)),
    ] {
        assert_eq!(
            validate_pn_announce_data(&with_limits(transfer, sync)),
            Err(PnAnnounceParseError::InvalidTransferOrSyncLimit)
        );
    }
}
