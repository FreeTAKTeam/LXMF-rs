//! The propagation stamp status recorded on a locally delivered propagated
//! message.

use reticulum_daemon::lxmf_stamps::validate_propagation_stamp_value;
use serde_json::{Map as JsonMap, Value as JsonValue};

pub(super) fn annotate_inbound_record_propagation_stamp_status(
    record: &mut rns_rpc::MessageRecord,
    transient_payload: &[u8],
    target_cost: rns_rpc::PropagationCost,
    accepted_cost: rns_rpc::PropagationCost,
) {
    if target_cost.is_zero() {
        return;
    }
    let validation_cost = if accepted_cost.is_zero() { target_cost } else { accepted_cost };
    let Some(validated) =
        validate_propagation_stamp_value(transient_payload, validation_cost.stamp_cost())
    else {
        return;
    };
    let value = validated.integer_value();

    let mut root = match record.fields.take() {
        Some(JsonValue::Object(map)) => map,
        Some(other) => {
            let mut map = JsonMap::new();
            map.insert("_fields_raw".into(), other);
            map
        }
        None => JsonMap::new(),
    };
    let mut lxmf = match root.remove("_lxmf") {
        Some(JsonValue::Object(map)) => map,
        _ => JsonMap::new(),
    };
    lxmf.insert("propagation_stamp_checked".into(), JsonValue::Bool(true));
    lxmf.insert("propagation_stamp_valid".into(), JsonValue::Bool(true));
    lxmf.insert(
        "propagation_stamp_target_cost".into(),
        serde_json::to_value(validation_cost).unwrap_or(JsonValue::Null),
    );
    lxmf.insert(
        "propagation_stamp_value".into(),
        JsonValue::Number(serde_json::Number::from(value)),
    );
    root.insert("_lxmf".into(), JsonValue::Object(lxmf));
    record.fields = Some(JsonValue::Object(root));
}
