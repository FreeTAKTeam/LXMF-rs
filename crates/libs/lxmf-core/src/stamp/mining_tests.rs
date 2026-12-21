//! Stamp mining at exact fractional costs over the expanded workblocks every
//! LXMF validator accepts, and stamps mined by the Python 1.3.2 reference
//! (non-expanded workblock).
//!
//! Vectors from `tools/scripts/generate_lxmf_1_3_2_stamp_vectors.py`
//! (RNS 1.6.2 `88bbf939`, LXMF 1.3.2 `15ca16f`).

use alloc::vec::Vec;

use rns_core::stamp::{stamp_digest, StampCost};
use sha2::{Digest, Sha256};

use super::{
    generate_peering_key, generate_peering_key_for_cost, generate_propagation_stamp,
    generate_propagation_stamp_for_cost, generate_stamp, generate_stamp_for_cost, stamp_workblock,
    validate_peering_key_value, validate_propagation_stamp, validate_propagation_stamp_value,
    validate_stamp_value, StampWorkblock, PEERING_WORKBLOCK_EXPAND_ROUNDS,
    PROPAGATION_WORKBLOCK_EXPAND_ROUNDS, WORKBLOCK_EXPAND_ROUNDS,
};

// DELIVERY: cost 8.5, value 15.56640625
const DELIVERY_STAMP_HEX: &str = "226839f590c016fc9174d24f711469757976f38e130d1e8c84454aa9a2ac8952";
// PROPAGATION: cost 9.25, value 9.4296875
const PROPAGATION_STAMP_HEX: &str =
    "00f5a6b8d7e137032dc443272f5e467af2601f76fadebceefdfcccc61894e766";
// PEERING: cost 7.75, value 8.59375
const PEERING_STAMP_HEX: &str = "642f2ff7620834779f609e1787af9a25a8f6eb16734fd5b6a60c671967119648";
const PROPAGATION_LXM_DATA_HEX: &str = "fc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58edfc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58edfc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58edfc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58edfc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58ed";

fn cost(value: f64) -> StampCost {
    StampCost::from_cost(value).expect("finite cost")
}

fn message_id() -> [u8; 32] {
    Sha256::digest(b"lxmf 1.3.2 delivery vector").into()
}

fn peering_id() -> Vec<u8> {
    let half = &Sha256::digest(b"lxmf 1.3.2 peering vector")[..16];
    [half, half].concat()
}

#[test]
fn python_1_3_2_delivery_stamp_is_accepted_over_the_non_expanded_workblock() {
    let stamp = hex::decode(DELIVERY_STAMP_HEX).expect("hex");
    let value = validate_stamp_value(Some(&stamp), &message_id(), cost(8.5), &[])
        .expect("Python 1.3.2 delivery stamp validates");
    assert!(value.as_f64() >= 8.5);
}

#[test]
fn python_1_3_2_propagation_stamp_is_accepted_at_its_fractional_cost() {
    let mut transient_data = hex::decode(PROPAGATION_LXM_DATA_HEX).expect("hex");
    transient_data.extend(hex::decode(PROPAGATION_STAMP_HEX).expect("hex"));

    let validated = validate_propagation_stamp_value(&transient_data, cost(9.25))
        .expect("Python 1.3.2 propagation stamp validates");
    assert_eq!(validated.workblock, StampWorkblock::NonExpanded);
    assert_eq!(validate_propagation_stamp(&transient_data, 9), Some(9));
}

#[test]
fn python_1_3_2_peering_key_is_accepted_over_the_non_expanded_workblock() {
    let key = hex::decode(PEERING_STAMP_HEX).expect("hex");
    let validated =
        validate_peering_key_value(&peering_id(), &key, cost(7.75)).expect("peering key validates");
    assert_eq!(validated.workblock, StampWorkblock::NonExpanded);
}

#[test]
fn mined_stamps_meet_the_cost_over_the_expanded_workblock() {
    // LXMF 1.2.x and 0.9.x validate only the expanded workblock.
    let message_id = message_id();
    let stamp = generate_stamp(&message_id, 9).expect("delivery stamp");
    let workblock = stamp_workblock(&message_id, WORKBLOCK_EXPAND_ROUNDS);
    assert!(cost(9.0).target().is_met_by(&stamp_digest(&workblock, &stamp)));

    let transient_id: [u8; 32] = Sha256::digest(b"mined propagation").into();
    let stamp = generate_propagation_stamp(&transient_id, 9).expect("propagation stamp");
    assert_eq!(stamp.len(), super::PROPAGATION_STAMP_SIZE);
    let workblock = stamp_workblock(&transient_id, PROPAGATION_WORKBLOCK_EXPAND_ROUNDS);
    assert!(cost(9.0).target().is_met_by(&stamp_digest(&workblock, &stamp)));

    let peering_id = peering_id();
    let key = generate_peering_key(&peering_id, 9).expect("peering key");
    let workblock = stamp_workblock(&peering_id, PEERING_WORKBLOCK_EXPAND_ROUNDS);
    assert!(cost(9.0).target().is_met_by(&stamp_digest(&workblock, &key)));
}

#[test]
fn fractional_costs_are_mined_exactly_not_rounded() {
    // Python 1.3.2 propagation nodes announce 22.5; a miner for 9.5 must meet
    // 9.5 itself, and the returned value is the stamp's real fractional value.
    let target = cost(9.5);
    let transient_id: [u8; 32] = Sha256::digest(b"fractional propagation").into();
    let (stamp, value) =
        generate_propagation_stamp_for_cost(&transient_id, target, || false).expect("stamp");
    let workblock = stamp_workblock(&transient_id, PROPAGATION_WORKBLOCK_EXPAND_ROUNDS);
    assert!(target.target().is_met_by(&stamp_digest(&workblock, &stamp)));
    assert!(value.as_f64() >= 9.5);

    let message_id = message_id();
    let (stamp, _value) = generate_stamp_for_cost(&message_id, target, || false).expect("stamp");
    validate_stamp_value(Some(&stamp), &message_id, target, &[]).expect("valid");

    let peering_id = peering_id();
    let (key, _value) = generate_peering_key_for_cost(&peering_id, target).expect("key");
    validate_peering_key_value(&peering_id, &key, target).expect("valid");
}

#[test]
fn mining_can_be_cancelled() {
    let transient_id: [u8; 32] = Sha256::digest(b"cancelled").into();
    assert!(generate_propagation_stamp_for_cost(&transient_id, cost(60.0), || true).is_none());
}

#[test]
fn unmineable_costs_are_refused_before_searching() {
    let transient_id: [u8; 32] = Sha256::digest(b"unmineable").into();
    assert!(generate_propagation_stamp(&transient_id, super::MAX_STAMP_COST).is_none());
    assert!(generate_stamp(&message_id(), u32::MAX).is_none());
}
