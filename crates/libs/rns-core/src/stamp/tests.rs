use alloc::string::String;
use alloc::vec::Vec;

use sha2::{Digest, Sha256};

use super::search::{generate_stamp, generate_stamped_key, StampSearch};
use super::table::TAB;
use super::{
    stamp_valid, stamp_value, value_from_digest, StampCost, StampCostError, COST_FP, MANTISSA_BITS,
    STAMP_COST_CAP, TAB_DIGEST_HEX,
};

#[test]
fn table_matches_upstream_digest_and_invariants() {
    let joined =
        TAB.iter().map(|value| alloc::format!("{value}")).collect::<Vec<String>>().join(",");
    assert_eq!(hex::encode(Sha256::digest(joined.as_bytes())), TAB_DIGEST_HEX);
    assert_eq!(TAB.len(), COST_FP as usize);
    assert_eq!(TAB[0], 1 << MANTISSA_BITS);
    assert!(TAB.windows(2).all(|pair| pair[1] > pair[0]));
}

#[test]
fn default_costs_match_python_transport_defaults() {
    for (constant, cost) in [
        (StampCost::DESTINATION_COST, 23.5),
        (StampCost::DESTINATION_VALUE, 25.0),
        (StampCost::PATH_REQUEST_COST, 15.8),
        (StampCost::PATH_REQUEST_VALUE, 15.8),
        (StampCost::LINK_REQUEST_COST, 12.5),
    ] {
        assert_eq!(StampCost::from_cost(cost), Ok(constant), "{cost}");
    }
    assert_eq!(StampCost::MAX.fp() as u32, STAMP_COST_CAP * COST_FP);
}

#[test]
fn costs_reject_non_finite_input_and_clamp_like_python() {
    assert_eq!(StampCost::from_cost(f64::NAN), Err(StampCostError::NotFinite));
    assert_eq!(StampCost::from_cost(f64::INFINITY), Err(StampCostError::NotFinite));
    assert_eq!(StampCost::from_cost(-3.0), Ok(StampCost::ZERO));
    assert_eq!(StampCost::from_cost(1e300), Ok(StampCost::MAX));
    assert!(StampCost::from_fp(25_601).is_err());
    assert_eq!(StampCost::from_fp_saturating(u32::MAX), StampCost::MAX);
    assert_eq!(StampCost::from_fp(4045).map(StampCost::to_bytes), Ok([15, 205]));
}

#[test]
fn integer_cost_targets_match_the_legacy_power_of_two_scheme() {
    for cost in 0..=STAMP_COST_CAP {
        let target = StampCost::from_fp_saturating(cost * COST_FP).target().to_bytes();
        let bit = 256 - cost as usize; // set bit index from the least significant end
        let mut expected = [0u8; 33];
        expected[32 - bit / 8] = 1 << (bit % 8);
        assert_eq!(target, expected, "cost {cost}");
    }
}

#[test]
fn zero_cost_accepts_every_digest_and_zero_digest_is_worth_256() {
    assert!(StampCost::ZERO.target().is_met_by(&[0xFF; 32]));
    assert_eq!(value_from_digest(&[0; 32]).fp(), 256 * COST_FP);
    assert_eq!(value_from_digest(&[0xFF; 32]).fp(), 0);
}

#[cfg(feature = "std")]
#[test]
fn generated_stamps_validate_and_reach_their_cost() {
    let material = b"destination||public key||name hash";
    let cost = StampCost::from_cost(9.75).expect("cost");
    let StampSearch::Found { result, value, .. } =
        generate_stamp(material, cost, &mut rand_core::OsRng, None, || false)
    else {
        panic!("search should finish");
    };
    assert!(stamp_valid(&result, cost, material));
    assert_eq!(stamp_value(material, &result), value);
    assert!(value.fp() >= u32::from(cost.fp()));
}

#[cfg(feature = "std")]
#[test]
fn searches_stop_on_cancellation_and_round_limits() {
    let rng = &mut rand_core::OsRng;
    assert_eq!(
        generate_stamp(b"m", StampCost::MAX, rng, None, || true),
        StampSearch::Cancelled { rounds: 0 }
    );
    assert_eq!(
        generate_stamp(b"m", StampCost::MAX, rng, Some(100), || false),
        StampSearch::RoundLimit { rounds: 100 }
    );
    assert!(matches!(
        generate_stamped_key(b"m", StampCost::MAX, rng, Some(3), || false),
        StampSearch::RoundLimit { rounds: 3 }
    ));
    let mut polls = 0;
    let outcome = generate_stamped_key(b"m", StampCost::MAX, rng, None, || {
        polls += 1;
        polls > 2
    });
    assert_eq!(outcome, StampSearch::Cancelled { rounds: 2 });
}

#[cfg(feature = "std")]
#[test]
fn stamped_keys_are_consistent_x25519_pairs_that_validate() {
    let material = b"destination hash||requester verifying key";
    let cost = StampCost::from_cost(4.5).expect("cost");
    let (key, value) = generate_stamped_key(material, cost, &mut rand_core::OsRng, None, || false)
        .found()
        .expect("stamped key");
    assert_eq!(x25519_dalek::PublicKey::from(&key.secret).to_bytes(), key.public_key);
    assert!(stamp_valid(&key.public_key, cost, material));
    assert_eq!(stamp_value(material, &key.public_key), value);
    assert!(!alloc::format!("{key:?}").contains("secret"));
}

#[test]
fn announce_extension_round_trips_with_link_cost_bytes_swapped() {
    use super::{AnnounceStampExtension, ANNOUNCE_EXTENSION_LENGTH, ANNOUNCE_EXTENSION_MARKER};
    let extension = AnnounceStampExtension {
        flags: 0,
        stamp: [7; 14],
        link_cost: StampCost::from_cost(7.75).expect("cost"),
    };
    let bytes = extension.to_bytes();
    assert_eq!(bytes.len(), ANNOUNCE_EXTENSION_LENGTH);
    assert_eq!((bytes[0], bytes[16], bytes[17]), (ANNOUNCE_EXTENSION_MARKER, 0xC0, 7));
    let mut app_data = alloc::vec![0x91, 0xA1, 0x78];
    app_data.extend_from_slice(&bytes);
    assert_eq!(AnnounceStampExtension::from_app_data(&app_data), Some(extension));
    assert_eq!(AnnounceStampExtension::from_app_data(&bytes[1..]), None);
}

#[test]
fn announce_extension_rejects_reserved_bit_and_costs_above_cap() {
    use super::AnnounceStampExtension;
    let mut bytes =
        AnnounceStampExtension { flags: 0x55, stamp: [1; 14], link_cost: StampCost::MAX }
            .to_bytes();
    assert!(AnnounceStampExtension::from_app_data(&bytes).is_some());
    bytes[16] = 1; // 100 + 1/256
    assert_eq!(AnnounceStampExtension::from_app_data(&bytes), None);
    bytes[16] = 0;
    bytes[17] |= 0x80;
    assert_eq!(AnnounceStampExtension::from_app_data(&bytes), None);
}

#[test]
fn announce_policy_only_filters_when_enforced() {
    use super::{AnnounceStamp, AnnounceStampPolicy};
    let unstamped = AnnounceStamp::Unstamped;
    let default = AnnounceStampPolicy::default();
    assert_eq!(default.required, StampCost::DESTINATION_COST);
    assert!(default.admits(&unstamped));
    let enforced = AnnounceStampPolicy { enforced: true, ..default };
    assert!(!enforced.admits(&unstamped));
    let valid = AnnounceStamp::Valid {
        stamp: [0; 14],
        value: value_from_digest(&[0; 32]),
        link_cost: StampCost::LINK_REQUEST_COST,
    };
    assert!(enforced.admits(&valid));
}
