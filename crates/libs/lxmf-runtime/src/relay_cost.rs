//! The propagation stamp cost to mine for a relay (#818).
//!
//! LXMF `LXMRouter.get_outbound_propagation_cost` mines to the cost the
//! propagation node announces: the exact costs in slot 7 when present (LXMF
//! 1.3.1+, such as 1.3.2's default 22.5), else slot 5. A default LXMF 1.3.2
//! node accepts nothing below 19.5, so a fixed cost of 16 is refused.

use lxmf_core::announce::pn_stamp_costs_value_from_app_data;
use lxmf_core::stamp::{cost_from_integer, StampCost, DEFAULT_PROPAGATION_STAMP_COST};
use rns_transport::destination::DestinationAnnounce;
use rns_transport::hash::AddressHash;
use rns_transport::transport::Transport;

/// The relay's announced propagation stamp cost, or
/// [`DEFAULT_PROPAGATION_STAMP_COST`] when no valid announce is cached. Python
/// fails the send in that case; the runtime keeps its earlier fallback.
pub(crate) async fn relay_propagation_cost(
    transport: &Transport,
    relay: &AddressHash,
) -> StampCost {
    let announced = match transport.cached_announce(relay).await {
        Some(packet) => DestinationAnnounce::validate(&packet)
            .ok()
            .and_then(|info| announced_propagation_cost(info.app_data)),
        None => None,
    };
    announced.unwrap_or_else(|| {
        log::debug!(
            "[lxmf-runtime] no announced propagation cost for {relay}; mining at {DEFAULT_PROPAGATION_STAMP_COST}"
        );
        cost_from_integer(DEFAULT_PROPAGATION_STAMP_COST)
    })
}

/// The target propagation stamp cost in a propagation node's announce data.
pub(crate) fn announced_propagation_cost(app_data: &[u8]) -> Option<StampCost> {
    pn_stamp_costs_value_from_app_data(Some(app_data)).map(|costs| costs.stamp_cost)
}

#[cfg(test)]
mod tests {
    use super::announced_propagation_cost;
    use lxmf_core::stamp::StampCost;

    fn pn_app_data(costs: rmpv::Value, exact: Option<rmpv::Value>) -> Vec<u8> {
        let mut values = vec![
            rmpv::Value::Boolean(false),
            rmpv::Value::from(1_700_000_000),
            rmpv::Value::Boolean(true),
            rmpv::Value::from(256),
            rmpv::Value::from(10240),
            costs,
            rmpv::Value::Map(vec![]),
        ];
        values.extend(exact);
        let mut bytes = Vec::new();
        rmpv::encode::write_value(&mut bytes, &rmpv::Value::Array(values)).expect("encode");
        bytes
    }

    fn triple(cost: rmpv::Value) -> rmpv::Value {
        rmpv::Value::Array(vec![cost, rmpv::Value::from(3), rmpv::Value::from(23)])
    }

    #[test]
    fn lxmf_1_3_2_exact_cost_is_mined_for() {
        let data = pn_app_data(triple(rmpv::Value::from(23)), Some(triple(rmpv::Value::F64(22.5))));
        let cost = announced_propagation_cost(&data).expect("cost");
        assert_eq!(cost, StampCost::from_cost(22.5).expect("finite"));
    }

    #[test]
    fn integer_cost_is_used_without_an_exact_slot() {
        let data = pn_app_data(triple(rmpv::Value::from(20)), None);
        assert_eq!(announced_propagation_cost(&data), StampCost::from_cost(20.0).ok());
    }
}
