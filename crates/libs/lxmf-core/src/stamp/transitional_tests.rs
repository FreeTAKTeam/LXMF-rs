//! LXMF 1.3.1 stamp rules: fractional costs and the transitional
//! non-expanded workblock (LXMF `fbcb642`, `6e898e6`).

use alloc::vec::Vec;

use rns_core::stamp::{stamp_digest, stamp_valid, StampCost, COST_FP};
use sha2::{Digest, Sha256};

use super::{
    cost_from_integer, generate_peering_key, generate_stamp, stamp_workblock,
    validate_against_workblocks, validate_peering_key, validate_peering_key_value,
    validate_propagation_stamp, validate_propagation_stamp_value, validate_stamp,
    validate_stamp_value, StampWorkblock, PEERING_WORKBLOCK_EXPAND_ROUNDS, PROPAGATION_STAMP_SIZE,
    PROPAGATION_WORKBLOCK_EXPAND_ROUNDS, WORKBLOCK_EXPAND_ROUNDS,
};

/// A stamp that meets `cost` over the non-expanded workblock (the material
/// itself) but not over the expanded one: what a peer that has moved to the
/// non-expanded workblock sends.
fn non_expanded_only_stamp(material: &[u8], expand_rounds: usize, cost: StampCost) -> Vec<u8> {
    let expanded = stamp_workblock(material, expand_rounds);
    (0u64..)
        .map(|nonce| {
            let mut stamp = alloc::vec![0u8; PROPAGATION_STAMP_SIZE];
            stamp[..8].copy_from_slice(&nonce.to_le_bytes());
            stamp
        })
        .find(|stamp| stamp_valid(stamp, cost, material) && !stamp_valid(stamp, cost, &expanded))
        .expect("a non-expanded stamp exists at a low cost")
}

#[test]
fn whole_costs_keep_the_leading_zero_target() {
    // target_from_fp(c * 256) is 2^(256 - c): byte 32 - (256 - c) / 8 of the
    // 33-byte big-endian target holds the single set bit.
    for cost in [1u32, 8, 13, 16, 23, 100] {
        let target = cost_from_integer(cost).target().to_bytes();
        let bit = 256 - cost;
        let mut expected = [0u8; 33];
        expected[32 - (bit / 8) as usize] = 1 << (bit % 8);
        assert_eq!(target, expected, "cost {cost}");
    }
}

#[test]
fn whole_costs_above_the_cap_clamp_like_cost_to_fp() {
    assert_eq!(cost_from_integer(100), StampCost::MAX);
    assert_eq!(cost_from_integer(101), StampCost::MAX);
    assert_eq!(cost_from_integer(256), StampCost::MAX);
    assert_eq!(cost_from_integer(u32::MAX), StampCost::MAX);
    assert_eq!(cost_from_integer(0), StampCost::ZERO);
}

#[test]
#[cfg_attr(miri, ignore = "proof-of-work expansion is prohibitively slow under Miri")]
fn delivery_stamp_over_the_non_expanded_workblock_is_accepted_first() {
    let message_id: [u8; 32] = Sha256::digest(b"non-expanded delivery").into();
    let cost = cost_from_integer(6);
    let stamp = non_expanded_only_stamp(&message_id, WORKBLOCK_EXPAND_ROUNDS, cost);

    let validated = validate_against_workblocks(&message_id, WORKBLOCK_EXPAND_ROUNDS, &stamp, cost)
        .expect("non-expanded stamp accepted");
    assert_eq!(validated.workblock, StampWorkblock::NonExpanded);
    assert_eq!(validated.value, rns_core::stamp::stamp_value(&message_id, &stamp));

    assert_eq!(validate_stamp(Some(&stamp), &message_id, 6, &[]), Some(validated.integer_value()));
    assert_eq!(validate_stamp_value(Some(&stamp), &message_id, cost, &[]), Some(validated.value));
}

#[test]
#[cfg_attr(miri, ignore = "proof-of-work expansion is prohibitively slow under Miri")]
fn propagation_stamp_over_the_non_expanded_workblock_is_accepted_first() {
    let lxm_data = alloc::vec![0x5au8; 160];
    let transient_id: [u8; 32] = Sha256::digest(&lxm_data).into();
    let cost = cost_from_integer(6);
    let stamp = non_expanded_only_stamp(&transient_id, PROPAGATION_WORKBLOCK_EXPAND_ROUNDS, cost);
    let mut transient = lxm_data;
    transient.extend_from_slice(&stamp);

    let validated = validate_propagation_stamp_value(&transient, cost).expect("accepted");
    assert_eq!(validated.workblock, StampWorkblock::NonExpanded);
    assert_eq!(validate_propagation_stamp(&transient, 6), Some(validated.integer_value()));
}

#[test]
#[cfg_attr(miri, ignore = "proof-of-work expansion is prohibitively slow under Miri")]
fn peering_key_over_the_non_expanded_workblock_is_accepted_first() {
    let peering_id = [0x21u8; 32];
    let cost = cost_from_integer(6);
    let key = non_expanded_only_stamp(&peering_id, PEERING_WORKBLOCK_EXPAND_ROUNDS, cost);

    let validated = validate_peering_key_value(&peering_id, &key, cost).expect("accepted");
    assert_eq!(validated.workblock, StampWorkblock::NonExpanded);
    assert_eq!(validate_peering_key(&peering_id, &key, 6), Some(validated.integer_value()));
}

#[test]
#[cfg_attr(miri, ignore = "proof-of-work expansion is prohibitively slow under Miri")]
fn expanded_stamps_are_accepted_and_mined() {
    // LXMF 1.3.1 and earlier mined over the expanded workblock; 1.3.2 still
    // accepts those stamps after the non-expanded check fails.
    let message_id: [u8; 32] = Sha256::digest(b"expanded delivery").into();
    let cost = cost_from_integer(8);
    let expanded = stamp_workblock(&message_id, WORKBLOCK_EXPAND_ROUNDS);
    let stamp = (0u64..)
        .map(|nonce| nonce.to_le_bytes().to_vec())
        .find(|stamp| stamp_valid(stamp, cost, &expanded) && !stamp_valid(stamp, cost, &message_id))
        .expect("an expanded-only stamp exists at a low cost");

    let validated = validate_against_workblocks(&message_id, WORKBLOCK_EXPAND_ROUNDS, &stamp, cost)
        .expect("expanded stamp accepted");
    assert_eq!(validated.workblock, StampWorkblock::Expanded);
    assert!(validated.integer_value() >= 8);
    assert!(validate_stamp(Some(&stamp), &message_id, 8, &[]).is_some());

    // Rust mines over the expanded workblock, which LXMF 1.2.x and 0.9.x
    // validators require and LXMF 1.3.x still accepts.
    let mined = generate_stamp(&message_id, 8).expect("stamp");
    assert!(stamp_valid(&mined, cost, &expanded));
    validate_against_workblocks(&message_id, WORKBLOCK_EXPAND_ROUNDS, &mined, cost)
        .expect("mined stamp accepted");

    let peering_id = [0x31u8; 32];
    let key = generate_peering_key(&peering_id, 8).expect("key");
    assert!(validate_peering_key(&peering_id, &key, 8).is_some());
}

#[test]
#[cfg_attr(miri, ignore = "proof-of-work expansion is prohibitively slow under Miri")]
fn fractional_costs_split_at_the_stamp_value() {
    let message_id: [u8; 32] = Sha256::digest(b"fractional delivery").into();
    let stamp = generate_stamp(&message_id, 10).expect("stamp");
    let expanded = stamp_workblock(&message_id, WORKBLOCK_EXPAND_ROUNDS);
    let value = rns_core::stamp::value_from_digest(&stamp_digest(&expanded, &stamp));
    let ne_value = rns_core::stamp::stamp_value(&message_id, &stamp);
    // The higher of the two workblock values decides.
    let best = value.max(ne_value).fp();
    let at = StampCost::from_fp(u16::try_from(best).expect("fp")).expect("under cap");
    let above = StampCost::from_fp(u16::try_from(best + 1).expect("fp")).expect("under cap");

    assert!(validate_stamp_value(Some(&stamp), &message_id, at, &[]).is_some());
    assert!(validate_stamp_value(Some(&stamp), &message_id, above, &[]).is_none());
    // A whole cost below the value is met, as before.
    assert!(best >= 10 * COST_FP);
}

#[test]
fn lxmf_link_costs_match_the_router_constants() {
    let expected = StampCost::from_cost(3.25).expect("cost");
    assert_eq!(crate::constants::DELIVERY_LINK_COST, expected);
    assert_eq!(crate::constants::PROPAGATION_LINK_COST, expected);
}

#[test]
fn invalid_stamp_value_reads_non_expanded_workblock() {
    let message_id: [u8; 32] = Sha256::digest(b"non-expanded invalid stamp").into();
    let cost = cost_from_integer(8);
    let stamp = (0u64..)
        .map(|nonce| nonce.to_le_bytes().to_vec())
        .find(|stamp| stamp_valid(stamp, cost, &message_id))
        .expect("a non-expanded stamp exists at cost 8");
    let reported = crate::stamp::invalid_stamp_value(Some(&stamp), &message_id).expect("value");
    assert!(reported >= 8, "expected non-expanded value >= 8, got {reported}");
}
