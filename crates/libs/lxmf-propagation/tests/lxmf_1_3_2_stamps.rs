//! #818: a propagation node accepts the stamps LXMF 1.3.2 clients and peers
//! mine (non-expanded workblock) and the legacy 1000-round ones.
//!
//! Vector from `tools/scripts/generate_lxmf_1_3_2_stamp_vectors.py`
//! (RNS 1.6.2 `88bbf939`, LXMF 1.3.2 `15ca16f`), mined at cost 9.25.

use lxmf_propagation::validation::{
    canonical_propagation_transient_bytes, normalize_propagation_payload_bytes,
    propagation_stamp_valid, propagation_stamp_workblock,
};
use lxmf_propagation::PropagationCost;
use sha2::{Digest, Sha256};

const PYTHON_1_3_2_STAMP_HEX: &str =
    "00f5a6b8d7e137032dc443272f5e467af2601f76fadebceefdfcccc61894e766";
const LXM_DATA_HEX: &str = "fc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58edfc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58edfc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58edfc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58edfc8c9ad4c77733bf6bf1cc915866041bbc7a0c89a82b8515e2b1b4ce614a58ed";

#[test]
fn python_1_3_2_propagation_stamp_is_accepted_on_ingest() {
    let lxm_data = hex::decode(LXM_DATA_HEX).expect("hex");
    let mut transient_data = lxm_data.clone();
    transient_data.extend(hex::decode(PYTHON_1_3_2_STAMP_HEX).expect("hex"));
    let transient_id: [u8; 32] = Sha256::digest(&lxm_data).into();

    assert_eq!(
        canonical_propagation_transient_bytes(&transient_data, PropagationCost::from_integer(9))
            .expect("accepted"),
        transient_id
    );
    let (normalized_id, payload) =
        normalize_propagation_payload_bytes(&transient_data, PropagationCost::from_integer(9))
            .expect("accepted");
    assert_eq!(normalized_id, transient_id);
    assert_eq!(payload, lxm_data.as_slice());

    // Mined at the fractional 9.25 the node asked for, so a 9.25 target
    // accepts it without rounding the target up to 10.
    let mined_cost = PropagationCost::from_f64(9.25).expect("cost");
    canonical_propagation_transient_bytes(&transient_data, mined_cost).expect("accepted at 9.25");

    let error =
        canonical_propagation_transient_bytes(&transient_data, PropagationCost::from_integer(30))
            .expect_err("too cheap");
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
}

#[test]
fn legacy_expanded_propagation_stamp_is_still_accepted() {
    let lxm_data = hex::decode(LXM_DATA_HEX).expect("hex");
    let transient_id = Sha256::digest(&lxm_data);
    let workblock = propagation_stamp_workblock(transient_id.as_slice());
    let stamp = (0u64..)
        .map(|nonce| {
            let mut stamp = vec![0u8; 32];
            stamp[..8].copy_from_slice(&nonce.to_le_bytes());
            stamp
        })
        .find(|stamp| propagation_stamp_valid(stamp, 6, &workblock))
        .expect("a legacy stamp exists at a low cost");

    let mut transient_data = lxm_data;
    transient_data.extend(stamp);
    canonical_propagation_transient_bytes(&transient_data, PropagationCost::from_integer(6))
        .expect("legacy stamp accepted");
}
