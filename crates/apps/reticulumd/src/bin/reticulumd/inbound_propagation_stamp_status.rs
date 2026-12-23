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
    let stamp_value = if validation_cost.is_whole() {
        JsonValue::Number(serde_json::Number::from(validated.integer_value()))
    } else {
        serde_json::Number::from_f64(validated.value.as_f64())
            .map(JsonValue::Number)
            .unwrap_or_else(|| {
                JsonValue::Number(serde_json::Number::from(validated.integer_value()))
            })
    };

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
    lxmf.insert("propagation_stamp_value".into(), stamp_value);
    root.insert("_lxmf".into(), JsonValue::Object(lxmf));
    record.fields = Some(JsonValue::Object(root));
}

#[cfg(test)]
mod tests {
    use super::annotate_inbound_record_propagation_stamp_status;
    use rns_rpc::{MessageRecord, PropagationCost};

    #[test]
    fn fractional_validation_cost_records_fractional_stamp_value() {
        let mut transient_payload = vec![0x42u8; 128];
        let transient_id: [u8; 32] = {
            use sha2::Digest;
            sha2::Sha256::digest(&transient_payload).into()
        };
        let target = PropagationCost::from_f64(6.5).expect("cost");
        let (stamp, _value) = lxmf::stamp::generate_propagation_stamp_for_cost(
            &transient_id,
            target.stamp_cost(),
            || false,
        )
        .expect("mined stamp");
        transient_payload.extend_from_slice(&stamp);

        let mut record = MessageRecord {
            id: "msg-1".into(),
            source: "src".into(),
            destination: "dst".into(),
            title: String::new(),
            content: String::new(),
            timestamp: 1,
            direction: "in".into(),
            fields: None,
            receipt_status: None,
        };
        annotate_inbound_record_propagation_stamp_status(
            &mut record,
            &transient_payload,
            target,
            target,
        );
        let lxmf = &record.fields.as_ref().expect("fields")["_lxmf"];
        assert_eq!(lxmf["propagation_stamp_valid"], serde_json::json!(true));
        let recorded_target = lxmf["propagation_stamp_target_cost"].as_f64().expect("target");
        let recorded_value = lxmf["propagation_stamp_value"].as_f64().expect("value");
        assert!(
            recorded_value >= recorded_target,
            "expected recorded value {recorded_value} >= target {recorded_target}"
        );
    }
}
