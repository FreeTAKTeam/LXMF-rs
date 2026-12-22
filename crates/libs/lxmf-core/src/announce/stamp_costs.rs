//! Stamp costs in delivery and propagation node announces, as LXMF 1.3.1
//! and 1.3.2 send and read them.
//!
//! LXMF 1.3.1 (`6e898e6`) moved to fractional stamp costs and, until RNS
//! 1.6.2, announces them twice: the delivery announce carries `ceil(cost)` in
//! slot 1 and the exact cost in slot 3, and the propagation node announce
//! carries the ceiled costs in slot 5 and the exact ones in slot 7. Readers
//! prefer the exact slot when it holds a number. After the transition the
//! exact costs are planned to move into slots 1 and 5, so a float is
//! accepted there too.
//!
//! The whole-number helpers return a cost a stamp can be mined to: the
//! announced value rounded up. A stamp that meets `ceil(cost)` meets `cost`.

use rns_core::stamp::{StampCost, COST_FP};

use super::{
    app_data_uses_current_format, decode_msgpack, non_empty_app_data, value_to_i64,
    PnAnnounceParseError,
};

/// The delivery announce slot holding the exact (fractional) stamp cost.
const DELIVERY_EXACT_COST_SLOT: usize = 3;
/// The propagation announce slot holding the ceiled costs.
const PN_COSTS_SLOT: usize = 5;
/// The propagation announce slot holding the exact costs (LXMF 1.3.1).
const PN_EXACT_COSTS_SLOT: usize = 7;

/// The three costs a propagation node announces: its target stamp cost, the
/// flexibility below it that it still accepts, and its peering cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PnStampCosts {
    pub stamp_cost: StampCost,
    pub flexibility: StampCost,
    pub peering_cost: StampCost,
}

/// The delivery stamp cost a destination announces, rounded up to a whole
/// number (Python `LXMF.stamp_cost_from_app_data`, then `ceil`). An integer
/// in slot 1 with no exact slot is returned as announced.
pub fn stamp_cost_from_app_data(app_data: Option<&[u8]>) -> Option<i64> {
    let values = delivery_values(app_data)?;
    if let Some(exact) = values.get(DELIVERY_EXACT_COST_SLOT).filter(|value| is_number(value)) {
        return number_ceil(exact);
    }
    values.get(1).and_then(number_ceil)
}

/// The exact delivery stamp cost a destination announces: slot 3 when it
/// holds a number, else slot 1. Clamped to `STAMP_COST_CAP` like
/// `cost_to_fp`. `None` without a cost.
pub fn stamp_cost_value_from_app_data(app_data: Option<&[u8]>) -> Option<StampCost> {
    let values = delivery_values(app_data)?;
    if let Some(exact) = values.get(DELIVERY_EXACT_COST_SLOT).filter(|value| is_number(value)) {
        return number_cost(exact);
    }
    values.get(1).and_then(number_cost)
}

/// The target propagation stamp cost a node announces, rounded up to a whole
/// number: slot 7 when present (LXMF 1.3.1), else slot 5.
pub fn pn_stamp_cost_from_app_data(app_data: Option<&[u8]>) -> Option<i64> {
    let costs = pn_cost_values(app_data?)?;
    costs.first().and_then(number_ceil)
}

/// The exact costs a propagation node announces: slot 7 when present (LXMF
/// 1.3.1), else slot 5.
pub fn pn_stamp_costs_value_from_app_data(app_data: Option<&[u8]>) -> Option<PnStampCosts> {
    let costs = pn_cost_values(app_data?)?;
    Some(PnStampCosts {
        stamp_cost: number_cost(costs.first()?)?,
        flexibility: number_cost(costs.get(1)?)?,
        peering_cost: number_cost(costs.get(2)?)?,
    })
}

pub fn pn_announce_data_is_valid(data: &[u8]) -> bool {
    validate_pn_announce_data(data).is_ok()
}

/// Python `pn_announce_data_is_valid` as of LXMF 1.3.2: costs may be
/// integers or floats, and an eighth element, when present, must hold the
/// three exact costs. The timebase and the transfer and sync limits only
/// have to survive Python `int()`, so a float limit such as the `256.0`
/// `lxmd` announces after reading `propagation_transfer_max_accepted_size`
/// with `as_float` is valid.
pub fn validate_pn_announce_data(data: &[u8]) -> Result<(), PnAnnounceParseError> {
    let decoded = rmp_serde::from_slice::<rmpv::Value>(data)
        .map_err(|_| PnAnnounceParseError::InvalidMsgpack)?;
    let rmpv::Value::Array(values) = decoded else {
        return Err(PnAnnounceParseError::NotArray);
    };
    if values.len() < 7 {
        return Err(PnAnnounceParseError::InsufficientPeerData);
    }
    if !python_int_accepts(&values[1]) {
        return Err(PnAnnounceParseError::InvalidTimebase);
    }
    if !matches!(values[2], rmpv::Value::Boolean(_)) {
        return Err(PnAnnounceParseError::IndeterminatePropagationNodeStatus);
    }
    if !python_int_accepts(&values[3]) || !python_int_accepts(&values[4]) {
        return Err(PnAnnounceParseError::InvalidTransferOrSyncLimit);
    }
    check_cost_triple(&values[PN_COSTS_SLOT])?;
    if !matches!(values[6], rmpv::Value::Map(_)) {
        return Err(PnAnnounceParseError::InvalidMetadata);
    }
    if let Some(exact) = values.get(PN_EXACT_COSTS_SLOT) {
        check_cost_triple(exact)?;
    }
    Ok(())
}

fn check_cost_triple(value: &rmpv::Value) -> Result<(), PnAnnounceParseError> {
    let rmpv::Value::Array(costs) = value else {
        return Err(PnAnnounceParseError::InvalidStampCosts);
    };
    if costs.len() < 3 || costs.iter().take(3).any(|cost| !is_number(cost)) {
        return Err(PnAnnounceParseError::InvalidStampCostValues);
    }
    Ok(())
}

fn delivery_values(app_data: Option<&[u8]>) -> Option<alloc::vec::Vec<rmpv::Value>> {
    let data = non_empty_app_data(app_data)?;
    if !app_data_uses_current_format(data) {
        return None;
    }
    match decode_msgpack::<rmpv::Value>(data).ok()? {
        rmpv::Value::Array(values) => Some(values),
        _ => None,
    }
}

fn pn_cost_values(data: &[u8]) -> Option<alloc::vec::Vec<rmpv::Value>> {
    if !pn_announce_data_is_valid(data) {
        return None;
    }
    let rmpv::Value::Array(mut values) = decode_msgpack::<rmpv::Value>(data).ok()? else {
        return None;
    };
    let slot = if values.len() > PN_EXACT_COSTS_SLOT { PN_EXACT_COSTS_SLOT } else { PN_COSTS_SLOT };
    match values.swap_remove(slot) {
        rmpv::Value::Array(costs) => Some(costs),
        _ => None,
    }
}

/// Whether Python's `int(value)` accepts a msgpack value: integers, booleans,
/// finite floats (truncated) and strings holding an integer.
fn python_int_accepts(value: &rmpv::Value) -> bool {
    match value {
        rmpv::Value::Boolean(_) => true,
        rmpv::Value::String(text) => {
            text.as_str().is_some_and(|text| text.trim().parse::<i128>().is_ok())
        }
        other => value_to_i64(other).is_some() || number_as_f64(other).is_some(),
    }
}

/// Whether Python's `float(value)` would read the value as a cost.
fn is_number(value: &rmpv::Value) -> bool {
    value_to_i64(value).is_some() || number_as_f64(value).is_some()
}

fn number_as_f64(value: &rmpv::Value) -> Option<f64> {
    match value {
        rmpv::Value::F64(number) => Some(*number),
        rmpv::Value::F32(number) => Some(f64::from(*number)),
        _ => None,
    }
    .filter(|number| number.is_finite())
}

/// An integer as announced, or a float rounded up. Negative and
/// non-finite values carry no cost.
fn number_ceil(value: &rmpv::Value) -> Option<i64> {
    if let Some(integer) = value_to_i64(value) {
        return Some(integer);
    }
    let number = number_as_f64(value)?;
    if number < 0.0 || number > i64::MAX as f64 {
        return None;
    }
    // In range and finite, so the cast cannot saturate.
    Some(number.ceil() as i64)
}

/// A number on the fixed-point grid, clamped like `cost_to_fp`.
fn number_cost(value: &rmpv::Value) -> Option<StampCost> {
    if let Some(integer) = value_to_i64(value) {
        let fp = u32::try_from(integer.max(0)).unwrap_or(u32::MAX).saturating_mul(COST_FP);
        return Some(StampCost::from_fp_saturating(fp));
    }
    StampCost::from_cost(number_as_f64(value)?).ok()
}

#[cfg(test)]
mod tests;
