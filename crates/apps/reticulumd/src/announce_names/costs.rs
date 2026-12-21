//! LXMF 1.3.1 announce stamp costs (`LXMF.stamp_cost_from_app_data`,
//! `pn_stamp_cost_from_app_data`): until RNS 1.6.2 the exact, possibly
//! fractional costs ride in delivery slot 3 and propagation slot 7 next to
//! the ceiled ones in slots 1 and 5. The daemon keeps whole-number costs, so
//! an exact fractional cost is rounded up: a stamp that meets `ceil(cost)`
//! meets `cost`.

use super::{rmp_value_to_u32, AnnounceNamesDecodeError};

/// Delivery slot 3 when it holds a number, else slot 1.
pub(super) fn delivery_cost_slot(entries: &[rmpv::Value]) -> Option<&rmpv::Value> {
    entries.get(3).filter(|value| is_number(value)).or_else(|| entries.get(1))
}

/// Propagation slot 7 when present (validated as a list by the LXMF parser),
/// else slot 5.
pub(super) fn pn_costs_slot(entries: &[rmpv::Value]) -> Option<&rmpv::Value> {
    entries.get(7).or_else(|| entries.get(5))
}

/// [`rmp_value_to_u32`] that rounds a fractional cost up instead of refusing
/// it.
pub(super) fn rmp_cost_to_u32(value: &rmpv::Value) -> Result<u32, AnnounceNamesDecodeError> {
    let fractional = match value {
        rmpv::Value::F64(number) => Some(*number),
        rmpv::Value::F32(number) => Some(f64::from(*number)),
        _ => None,
    };
    match fractional {
        Some(number) if number.is_finite() && number >= 0.0 && number <= f64::from(u32::MAX) => {
            // Finite and in range, so the cast cannot saturate.
            Ok(number.ceil() as u32)
        }
        _ => rmp_value_to_u32(value),
    }
}

fn is_number(value: &rmpv::Value) -> bool {
    matches!(value, rmpv::Value::Integer(_) | rmpv::Value::F32(_) | rmpv::Value::F64(_))
}

#[cfg(test)]
mod tests {
    use super::super::{delivery_stamp_cost_from_app_data, pn_stamp_cost_from_app_data};
    use rmpv::Value;

    fn encode(value: &Value) -> Vec<u8> {
        rmp_serde::to_vec(value).expect("encode")
    }

    #[test]
    fn delivery_cost_from_lxmf_1_3_1_prefers_the_exact_slot() {
        // LXMF 1.3.1 `get_announce_app_data` for stamp_cost=16.5.
        let data = hex::decode("94c405416c696365119101cb4030800000000000").expect("hex");
        assert_eq!(delivery_stamp_cost_from_app_data(&data).expect("decoded"), Some(17));

        let no_cost = encode(&Value::Array(vec![
            Value::Binary(b"Alice".to_vec()),
            Value::Nil,
            Value::Array(vec![Value::from(1)]),
            Value::Nil,
        ]));
        assert_eq!(delivery_stamp_cost_from_app_data(&no_cost).expect("decoded"), None);

        let float_slot_one =
            encode(&Value::Array(vec![Value::Binary(b"Alice".to_vec()), Value::F64(12.25)]));
        assert_eq!(delivery_stamp_cost_from_app_data(&float_slot_one).expect("decoded"), Some(13));
    }

    #[test]
    fn propagation_cost_from_lxmf_1_3_1_reads_slot_seven() {
        let data = encode(&Value::Array(vec![
            Value::Boolean(false),
            Value::from(1_766_000_000_i64),
            Value::Boolean(true),
            Value::from(256),
            Value::from(10_240),
            Value::Array(vec![Value::from(17), Value::from(4), Value::from(26)]),
            Value::Map(Vec::new()),
            Value::Array(vec![Value::F64(16.5), Value::F64(3.5), Value::F64(25.75)]),
        ]));
        assert_eq!(pn_stamp_cost_from_app_data(&data).expect("cost"), 17);
        assert_eq!(super::super::pn_peering_cost_from_app_data(&data).expect("peering"), 26);
        assert_eq!(super::super::pn_stamp_cost_flexibility_from_app_data(&data).expect("flex"), 4);
    }
}
