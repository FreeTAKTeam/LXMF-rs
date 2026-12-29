//! The propagation node announce, as LXMF 1.3.2
//! `LXMRouter.get_propagation_node_app_data` builds it.

use super::{encode_msgpack, normalize_display_name, PropagationCost};

#[derive(Debug, Clone, Copy)]
pub struct PropagationNodeAnnounceConfig {
    pub enabled: bool,
    pub timebase: i64,
    pub transfer_limit_kb: u32,
    pub sync_limit_kb: u32,
    pub stamp_cost: PropagationCost,
    pub stamp_cost_flexibility: PropagationCost,
    pub peering_cost: PropagationCost,
}

impl Default for PropagationNodeAnnounceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            timebase: 0,
            transfer_limit_kb: 256,
            sync_limit_kb: 10240,
            // No proof of work unless the operator configures one; LXMF asks for 22.5.
            stamp_cost: PropagationCost::ZERO,
            stamp_cost_flexibility: PropagationCost::DEFAULT_FLEXIBILITY,
            peering_cost: PropagationCost::DEFAULT_PEERING,
        }
    }
}

pub fn encode_propagation_node_app_data(
    display_name: Option<&str>,
    config: PropagationNodeAnnounceConfig,
) -> Result<Vec<u8>, rmp_serde::encode::Error> {
    use lxmf::constants::{PN_META_IMPL_NAME, PN_META_NAME, PN_META_VERSION};
    let mut metadata = vec![
        (rmpv::Value::from(PN_META_IMPL_NAME), rmpv::Value::from("reticulumd")),
        (rmpv::Value::from(PN_META_VERSION), rmpv::Value::from(env!("CARGO_PKG_VERSION"))),
    ];
    if let Some(name) = display_name.and_then(normalize_display_name) {
        metadata.push((rmpv::Value::from(PN_META_NAME), rmpv::Value::Binary(name.into_bytes())));
    }
    let announce_data = rmpv::Value::Array(vec![
        rmpv::Value::Boolean(false),
        rmpv::Value::from(config.timebase),
        rmpv::Value::Boolean(config.enabled),
        rmpv::Value::from(config.transfer_limit_kb),
        rmpv::Value::from(config.sync_limit_kb),
        rmpv::Value::Array(vec![
            rmpv::Value::from(config.stamp_cost.ceil()),
            rmpv::Value::from(config.stamp_cost_flexibility.ceil()),
            rmpv::Value::from(config.peering_cost.ceil()),
        ]),
        rmpv::Value::Map(metadata),
        // LXMF 1.3.2 `get_propagation_node_app_data`: the ceiled costs in
        // slot 5 for older readers, the exact ones in slot 7.
        rmpv::Value::Array(vec![
            exact_cost(config.stamp_cost),
            exact_cost(config.stamp_cost_flexibility),
            exact_cost(config.peering_cost),
        ]),
    ]);
    encode_msgpack(&announce_data, "propagation announce")
}

/// Python packs the configured floats, so slot 7 always holds a float, even
/// for a whole cost.
fn exact_cost(cost: PropagationCost) -> rmpv::Value {
    rmpv::Value::F64(cost.as_f64())
}
