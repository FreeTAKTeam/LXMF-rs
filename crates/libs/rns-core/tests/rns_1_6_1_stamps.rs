//! Network stamp vectors from the pinned Python RNS 1.6.1 reference,
//! produced by `tools/scripts/generate_rns_1_6_1_stamp_vectors.py`.

use rns_core::stamp::{
    announce_stamp_material, fp_from_bytes, identity_value, stamp_valid, stamp_value,
    stamp_value_legacy, value_from_digest, StampCost, StampTarget, COST_FP_BITS, LINK_COST_CAP,
    MANTISSA_BITS, STAMP_COST_CAP, STAMP_LENGTH, TAB_DIGEST_HEX,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn fixture() -> Value {
    let fixture: Value =
        serde_json::from_str(include_str!("../../test-support/fixtures/rns_1_6_1_stamps.json"))
            .expect("reference fixture");
    assert_eq!(fixture["reference"], "cff4d03fdbd6bfb63b765280cd944756ac5cce8d");
    fixture
}

fn bytes(value: &Value) -> Vec<u8> {
    hex::decode(value.as_str().expect("hex string")).expect("hex")
}

fn number(value: &Value) -> u64 {
    value.as_u64().expect("unsigned number")
}

fn cost(fp: &Value) -> StampCost {
    StampCost::from_fp(u16::try_from(number(fp)).expect("16-bit cost")).expect("capped cost")
}

#[test]
fn constants_match_reference() {
    let constants = &fixture()["constants"];
    assert_eq!(number(&constants["stamp_length"]), STAMP_LENGTH as u64);
    assert_eq!(number(&constants["cost_fp_bits"]), u64::from(COST_FP_BITS));
    assert_eq!(number(&constants["mantissa_bits"]), u64::from(MANTISSA_BITS));
    assert_eq!(number(&constants["stamp_cost_cap"]), u64::from(STAMP_COST_CAP));
    assert_eq!(number(&constants["link_cost_cap"]), u64::from(LINK_COST_CAP));
    assert_eq!(constants["tab_digest"], TAB_DIGEST_HEX);
    for (key, expected) in [
        ("destination_cost_fp", StampCost::DESTINATION_COST),
        ("destination_value_fp", StampCost::DESTINATION_VALUE),
        ("pr_cost_fp", StampCost::PATH_REQUEST_COST),
        ("pr_value_fp", StampCost::PATH_REQUEST_VALUE),
        ("lr_cost_fp", StampCost::LINK_REQUEST_COST),
    ] {
        assert_eq!(cost(&constants[key]), expected, "{key}");
    }
}

#[test]
fn cost_rounding_byte_encoding_and_targets_match_reference() {
    for case in fixture()["costs"].as_array().expect("costs") {
        let input: f64 = case["cost"].as_str().expect("cost").parse().expect("float");
        let parsed = StampCost::from_cost(input).expect("finite cost");
        assert_eq!(u64::from(parsed.fp()), number(&case["fp"]), "cost {input}");
        let encoded = parsed.to_bytes();
        assert_eq!(encoded.to_vec(), bytes(&case["bytes"]), "cost {input}");
        assert_eq!(fp_from_bytes(encoded), parsed.fp());
        assert_eq!(parsed.target().to_bytes().to_vec(), bytes(&case["target"]), "cost {input}");
    }
}

#[test]
fn every_capped_target_matches_reference() {
    let fixture = fixture();
    let mut all = Sha256::new();
    for fp in 0..=STAMP_COST_CAP << COST_FP_BITS {
        let target: StampTarget = StampCost::from_fp_saturating(fp).target();
        all.update(target.to_bytes());
    }
    assert_eq!(
        hex::encode(all.finalize()),
        fixture["all_targets_sha256"].as_str().expect("digest")
    );
}

#[test]
fn digest_values_and_validity_match_reference() {
    let fixture = fixture();
    let cases = fixture["digests"].as_array().expect("digests");
    assert!(cases.len() > 256);
    for case in cases {
        let digest: [u8; 32] = bytes(&case["digest"]).try_into().expect("32-byte digest");
        let name = case["digest"].as_str().expect("digest");
        assert_eq!(u64::from(value_from_digest(&digest).fp()), number(&case["value_fp"]), "{name}");
        let leading = digest
            .iter()
            .position(|byte| *byte != 0)
            .map_or(256, |index| index as u64 * 8 + u64::from(digest[index].leading_zeros()));
        assert_eq!(leading, number(&case["legacy_value"]), "{name}");
        for probe in case["valid"].as_array().expect("validity probes") {
            let expected = probe[1].as_bool().expect("validity");
            assert_eq!(
                cost(&probe[0]).target().is_met_by(&digest),
                expected,
                "{name} at {}",
                probe[0]
            );
        }
    }
}

#[test]
fn reference_mined_stamps_validate_with_reference_values() {
    for case in fixture()["stamps"].as_array().expect("stamps") {
        let material = bytes(&case["material"]);
        let stamp = bytes(&case["stamp"]);
        assert_eq!(stamp.len(), STAMP_LENGTH);
        let required = cost(&case["cost_fp"]);
        assert!(stamp_valid(&stamp, required, &material), "{}", case["name"]);
        assert_eq!(u64::from(stamp_value(&material, &stamp).fp()), number(&case["value_fp"]));
        assert!(stamp_value_legacy(&material, &stamp) <= stamp_value(&material, &stamp).integer());
        let mut tampered = stamp.clone();
        tampered[0] ^= 0x01;
        assert_ne!(stamp_value(&material, &tampered), stamp_value(&material, &stamp));
    }
}

#[test]
fn reference_stamped_link_key_and_identity_validate() {
    let fixture = fixture();
    for case in fixture["keystamps"].as_array().expect("keystamps") {
        let material = bytes(&case["material"]);
        let private: [u8; 32] = bytes(&case["private"]).try_into().expect("private key");
        let public = bytes(&case["public"]);
        let derived = x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(private));
        assert_eq!(derived.to_bytes().to_vec(), public, "reference key pair is consistent");
        assert!(stamp_valid(&public, cost(&case["cost_fp"]), &material));
        assert_eq!(u64::from(stamp_value(&material, &public).fp()), number(&case["value_fp"]));
    }
    for case in fixture["identities"].as_array().expect("identities") {
        let public = bytes(&case["public_key"]);
        let encryption: [u8; 32] = public[..32].try_into().expect("x25519 key");
        let signing: [u8; 32] = public[32..].try_into().expect("ed25519 key");
        assert_eq!(
            u64::from(identity_value(&encryption, &signing).fp()),
            number(&case["value_fp"])
        );
    }
}

#[test]
fn announce_material_is_hash_key_name_hash() {
    let material = announce_stamp_material(&[1; 16], &[2; 64], &[3; 10]);
    assert_eq!(material.len(), 90);
    assert_eq!((material[0], material[16], material[80]), (1, 2, 3));
}
