//! A propagation node's own stamp costs, as LXMF 1.3.2 configures them.
//!
//! `lxmd` reads `propagation_stamp_cost_target`, `..._flexibility`,
//! `peering_cost` and `remote_peering_cost_max` with `as_float`, and
//! `LXMRouter` keeps them as floats: the 1.3.2 defaults are 22.5, 3.0, 23.2
//! and 31.5. [`PropagationCost`] holds one of them on the RNS fixed-point
//! grid, so a configured `22.5` survives into the announce, stamp validation
//! and peering key checks instead of being rounded to a whole number.

use core::fmt;

use rns_core::stamp::{StampCost, COST_FP};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// One of a propagation node's costs, fractional and clamped to
/// `RNS.Transport.STAMP_COST_CAP` like Python `cost_to_fp`.
///
/// Serializes as an integer when the cost is whole, so status JSON readers
/// that expect integers keep working for whole costs, and as a float
/// otherwise. Deserializes from either.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PropagationCost(StampCost);

impl PropagationCost {
    pub const ZERO: Self = Self(StampCost::ZERO);
    /// `LXMRouter.PROPAGATION_COST` (22.5).
    pub const DEFAULT_TARGET: Self = Self::from_fp_const(22 * COST_FP + COST_FP / 2);
    /// `LXMRouter.PROPAGATION_COST_MIN` (13.0): the lowest target `LXMRouter`
    /// and `lxmd` accept; lower configured targets are raised to it.
    pub const MIN_TARGET: Self = Self::from_fp_const(13 * COST_FP);
    /// `LXMRouter.PROPAGATION_COST_FLEX` (3.0).
    pub const DEFAULT_FLEXIBILITY: Self = Self::from_fp_const(3 * COST_FP);
    /// `LXMRouter.PEERING_COST` (23.2), as `cost_to_fp(23.2)` rounds it.
    pub const DEFAULT_PEERING: Self = Self::from_fp_const(5939);
    /// `LXMRouter.MAX_PEERING_COST` (31.5).
    pub const DEFAULT_MAX_PEERING: Self = Self::from_fp_const(31 * COST_FP + COST_FP / 2);

    const fn from_fp_const(fp: u32) -> Self {
        Self(StampCost::from_fp_saturating(fp))
    }

    /// Python `cost_to_fp` of a configured value: rounded onto the `1/256`
    /// grid, negatives raised to zero, values above the cap lowered to it.
    pub fn from_f64(cost: f64) -> Result<Self, PropagationCostError> {
        StampCost::from_cost(cost).map(Self).map_err(|_| PropagationCostError::NotFinite)
    }

    /// A whole-number cost, clamped to the cap.
    pub const fn from_integer(cost: u32) -> Self {
        Self(StampCost::from_fp_saturating(cost.saturating_mul(COST_FP)))
    }

    pub const fn from_stamp_cost(cost: StampCost) -> Self {
        Self(cost)
    }

    pub const fn stamp_cost(self) -> StampCost {
        self.0
    }

    /// The shortest decimal (at most three places) that `cost_to_fp` maps
    /// back to this cost, so a configured `23.2` is announced and reported as
    /// `23.2` rather than its grid point `23.19921875`.
    pub fn as_f64(self) -> f64 {
        let exact = self.0.as_f64();
        let mut scale = 1.0;
        for _ in 0..=3 {
            let decimal = libm_round(exact * scale) / scale;
            if StampCost::from_cost(decimal).is_ok_and(|cost| cost == self.0) {
                return decimal;
            }
            scale *= 10.0;
        }
        exact
    }

    pub const fn is_zero(self) -> bool {
        self.0.fp() == 0
    }

    pub const fn is_whole(self) -> bool {
        (self.0.fp() as u32).is_multiple_of(COST_FP)
    }

    /// `ceil(cost)`, what LXMF 1.3.2 puts in the propagation announce's
    /// integer cost slot and what a whole-number consumer can mine to.
    pub const fn ceil(self) -> u32 {
        (self.0.fp() as u32).div_ceil(COST_FP)
    }

    /// `max(0, self - other)`, as `LXMRouter` derives the lowest accepted
    /// propagation stamp cost from the target and its flexibility.
    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(StampCost::from_fp_saturating(
            (self.0.fp() as u32).saturating_sub(other.0.fp() as u32),
        ))
    }

    /// `max(self, floor)`.
    pub fn at_least(self, floor: Self) -> Self {
        if self < floor {
            floor
        } else {
            self
        }
    }

    /// The JSON number Python would print for this cost: an integer when
    /// whole, else a float.
    pub fn to_json_number(self) -> JsonNumber {
        if self.is_whole() {
            JsonNumber::Integer(u64::from(self.ceil()))
        } else {
            JsonNumber::Float(self.as_f64())
        }
    }
}

/// A cost as an integer or a float, for encoders that keep whole costs
/// integral (msgpack announces, JSON status).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JsonNumber {
    Integer(u64),
    Float(f64),
}

impl From<PropagationCost> for rmpv::Value {
    fn from(cost: PropagationCost) -> Self {
        match cost.to_json_number() {
            JsonNumber::Integer(value) => rmpv::Value::from(value),
            JsonNumber::Float(value) => rmpv::Value::F64(value),
        }
    }
}

impl fmt::Display for PropagationCost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.to_json_number() {
            JsonNumber::Integer(value) => write!(formatter, "{value}"),
            JsonNumber::Float(value) => write!(formatter, "{value}"),
        }
    }
}

/// `f64::round` for non-negative values without relying on `std`.
fn libm_round(value: f64) -> f64 {
    let truncated = value as u64 as f64;
    if value - truncated >= 0.5 {
        truncated + 1.0
    } else {
        truncated
    }
}

/// Why a configured cost cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropagationCostError {
    NotFinite,
}

impl fmt::Display for PropagationCostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFinite => formatter.write_str("propagation cost is not a finite number"),
        }
    }
}

impl core::error::Error for PropagationCostError {}

impl Serialize for PropagationCost {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.to_json_number() {
            JsonNumber::Integer(value) => serializer.serialize_u64(value),
            JsonNumber::Float(value) => serializer.serialize_f64(value),
        }
    }
}

impl<'de> Deserialize<'de> for PropagationCost {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(PropagationCostVisitor)
    }
}

struct PropagationCostVisitor;

impl Visitor<'_> for PropagationCostVisitor {
    type Value = PropagationCost;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a finite stamp cost")
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(PropagationCost::from_integer(u32::try_from(value).unwrap_or(u32::MAX)))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(PropagationCost::from_integer(u32::try_from(value.max(0)).unwrap_or(u32::MAX)))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        PropagationCost::from_f64(value).map_err(E::custom)
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        let parsed = value.trim().parse::<f64>().map_err(E::custom)?;
        self.visit_f64(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_lxmf_1_3_2() {
        assert_eq!(PropagationCost::DEFAULT_TARGET, PropagationCost::from_f64(22.5).unwrap());
        assert_eq!(PropagationCost::MIN_TARGET, PropagationCost::from_f64(13.0).unwrap());
        assert_eq!(PropagationCost::DEFAULT_FLEXIBILITY, PropagationCost::from_f64(3.0).unwrap());
        assert_eq!(PropagationCost::DEFAULT_PEERING, PropagationCost::from_f64(23.2).unwrap());
        assert_eq!(PropagationCost::DEFAULT_MAX_PEERING, PropagationCost::from_f64(31.5).unwrap());
    }

    #[test]
    fn as_f64_is_the_configured_decimal() {
        assert_eq!(PropagationCost::DEFAULT_PEERING.as_f64(), 23.2);
        assert_eq!(PropagationCost::DEFAULT_TARGET.as_f64(), 22.5);
        assert_eq!(PropagationCost::from_f64(9.25).unwrap().as_f64(), 9.25);
        assert_eq!(PropagationCost::from_f64(16.0).unwrap().as_f64(), 16.0);
        // Every grid point has a short decimal that maps back onto it.
        for fp in 0..=(100 * COST_FP) {
            let cost = PropagationCost::from_fp_const(fp);
            assert_eq!(PropagationCost::from_f64(cost.as_f64()).unwrap(), cost, "fp {fp}");
        }
    }

    #[test]
    fn ceil_matches_the_integer_announce_slot() {
        assert_eq!(PropagationCost::DEFAULT_TARGET.ceil(), 23);
        assert_eq!(PropagationCost::DEFAULT_FLEXIBILITY.ceil(), 3);
        assert_eq!(PropagationCost::DEFAULT_PEERING.ceil(), 24);
        assert_eq!(PropagationCost::ZERO.ceil(), 0);
    }

    #[test]
    fn min_accepted_is_target_minus_flexibility_floored_at_zero() {
        let min =
            PropagationCost::DEFAULT_TARGET.saturating_sub(PropagationCost::DEFAULT_FLEXIBILITY);
        assert_eq!(min, PropagationCost::from_f64(19.5).unwrap());
        assert_eq!(
            PropagationCost::from_integer(2).saturating_sub(PropagationCost::from_integer(3)),
            PropagationCost::ZERO
        );
    }

    #[cfg(feature = "std")]
    #[test]
    fn json_keeps_whole_costs_integral() {
        assert_eq!(serde_json::to_string(&PropagationCost::from_integer(16)).unwrap(), "16");
        assert_eq!(serde_json::to_string(&PropagationCost::DEFAULT_TARGET).unwrap(), "22.5");
        let read: PropagationCost = serde_json::from_str("22.5").unwrap();
        assert_eq!(read, PropagationCost::DEFAULT_TARGET);
        let read: PropagationCost = serde_json::from_str("18").unwrap();
        assert_eq!(read, PropagationCost::from_integer(18));
        let read: PropagationCost = serde_json::from_str("\"23.2\"").unwrap();
        assert_eq!(read, PropagationCost::DEFAULT_PEERING);
    }

    #[test]
    fn negative_and_oversized_costs_clamp_like_cost_to_fp() {
        assert_eq!(PropagationCost::from_f64(-4.0).unwrap(), PropagationCost::ZERO);
        assert_eq!(PropagationCost::from_f64(1e9).unwrap(), PropagationCost::from_integer(100));
        assert!(PropagationCost::from_f64(f64::NAN).is_err());
    }
}
