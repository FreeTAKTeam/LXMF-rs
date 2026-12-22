#[path = "config_parts/connector_config.rs"]
mod connector_config;
pub use connector_config::ConnectorConfig;
#[path = "config_parts/stamp_policy.rs"]
mod stamp_policy;
pub use stamp_policy::{StampPolicyConfig, IGNORED_STAMP_KEYS};

include!("config_parts/module_prelude.rs");

include!("config_parts/reticulum_runtime_policy.rs");

include!("config_parts/daemonconfig_impl.rs");

include!("config_parts/interfaceconfig.rs");

include!("config_parts/non_empty_string.rs");

#[cfg(test)]
mod tests {
    use super::*;
    use lxmf_propagation::PropagationCost;

    #[test]
    fn connectors_are_opt_in_in_a_config_file() {
        let dir = tempfile::tempdir().expect("config directory");
        let path = dir.path().join("daemon.toml");
        std::fs::write(&path, "display_name = 'node'").expect("write config");
        let config = DaemonConfig::from_path(&path).expect("parse config");
        assert!(config.connectors.is_empty());

        std::fs::write(
            &path,
            "connectors = [{ type = 'gotenna', name = 'radio-1', command = 'gotenna-connector' }]",
        )
        .expect("write config with connector");
        let config = DaemonConfig::from_path(&path).expect("parse connector config");
        assert_eq!(config.connectors.len(), 1);
        assert!(!config.connectors[0].enabled);
    }

    #[test]
    fn parses_direct_propagation_node_config_for_sideband_parity() {
        let config = DaemonConfig::from_toml(
            r#"
display_name = "Rust node"

[propagation_node]
enabled = true
node_announce_at_start = true
node_announce_interval_secs = 2
peer_announce_at_start = true
peer_announce_interval_secs = 3
transfer_limit_kb = 512
sync_limit_kb = 4096
stamp_cost = 19
stamp_cost_flexibility = 4
peering_cost = 21
"#,
        )
        .expect("parse config");

        let propagation_node = config.propagation_node.expect("propagation node config");
        assert_eq!(propagation_node.enabled, Some(true));
        assert_eq!(propagation_node.node_announce_at_start, Some(true));
        assert_eq!(propagation_node.node_announce_interval_secs, Some(2));
        assert_eq!(propagation_node.peer_announce_at_start, Some(true));
        assert_eq!(propagation_node.peer_announce_interval_secs, Some(3));
        assert_eq!(propagation_node.transfer_limit_kb, Some(512));
        assert_eq!(propagation_node.sync_limit_kb, Some(4096));
        assert_eq!(propagation_node.stamp_cost, Some(PropagationCost::from_integer(19)));
        assert_eq!(propagation_node.stamp_cost_flexibility, Some(PropagationCost::from_integer(4)));
        assert_eq!(propagation_node.peering_cost, Some(PropagationCost::from_integer(21)));
    }

    #[test]
    fn propagation_node_costs_accept_lxmf_1_3_2_fractions() {
        let config = DaemonConfig::from_toml(
            r#"
[propagation_node]
stamp_cost = 22.5
stamp_cost_flexibility = 3.0
peering_cost = 23.2
remote_peering_cost_max = 31.5
"#,
        )
        .expect("parse config");

        let propagation_node = config.propagation_node.expect("propagation node config");
        assert_eq!(propagation_node.stamp_cost, Some(PropagationCost::DEFAULT_TARGET));
        assert_eq!(
            propagation_node.stamp_cost_flexibility,
            Some(PropagationCost::DEFAULT_FLEXIBILITY)
        );
        assert_eq!(propagation_node.peering_cost, Some(PropagationCost::DEFAULT_PEERING));
        assert_eq!(
            propagation_node.remote_peering_cost_max,
            Some(PropagationCost::DEFAULT_MAX_PEERING)
        );
    }

    #[test]
    fn propagation_node_cost_rejects_non_numbers() {
        let error = DaemonConfig::from_toml("[propagation_node]\nstamp_cost = \"cheap\"\n")
            .expect_err("a word is not a cost");
        assert!(error.to_string().contains("stamp_cost"), "{error}");
    }

    #[test]
    fn i2p_sam_address_env_default_parser_matches_python_shape() {
        assert_eq!(parse_i2p_sam_address("127.0.0.2:8765"), Some(("127.0.0.2".to_string(), 8765)));
        assert_eq!(
            parse_i2p_sam_address(" sam.example:7656 "),
            Some(("sam.example".to_string(), 7656))
        );
        assert_eq!(parse_i2p_sam_address("127.0.0.1"), None);
        assert_eq!(parse_i2p_sam_address(":7656"), None);
        assert_eq!(parse_i2p_sam_address("127.0.0.1:not-a-port"), None);
    }

    #[test]
    fn rns_1_5_queue_lengths_parse_with_python_defaults_and_positive_overrides() {
        let defaults =
            ReticulumRuntimePolicy::from_toml("[reticulum]").expect("parse default policy");
        assert_eq!(
            defaults.inbound_queue_limits(),
            rns_transport::transport::InboundQueueLimits::default()
        );

        let configured = ReticulumRuntimePolicy::from_toml(
            "[reticulum]\nqlen_in_data=10\nqlen_in_announce=11\nqlen_in_pr=12\nqlen_in_il=13",
        )
        .expect("parse configured policy");
        assert_eq!(configured.inbound_queue_limits().data, 10);
        assert_eq!(configured.inbound_queue_limits().announce, 11);
        assert_eq!(configured.inbound_queue_limits().path_request, 12);
        assert_eq!(configured.inbound_queue_limits().ingress_limited, 13);
    }

    #[test]
    fn announce_cache_capacity_defaults_to_transport_limit_and_rejects_zero() {
        let defaults =
            ReticulumRuntimePolicy::from_toml("[reticulum]").expect("parse default policy");
        assert_eq!(defaults.announce_cache_capacity(), None);

        let configured =
            ReticulumRuntimePolicy::from_toml("[reticulum]\nannounce_cache_capacity = 5000")
                .expect("parse configured policy");
        assert_eq!(configured.announce_cache_capacity(), Some(5000));

        let input = "[reticulum]\nannounce_cache_capacity = 0";
        let error = ReticulumRuntimePolicy::from_toml(input).expect_err("zero is rejected");
        assert!(error.to_string().contains("announce_cache_capacity must be at least 1"));
        assert!(DaemonConfig::from_toml(input).is_err());
    }

    #[test]
    fn rns_1_5_5_interface_management_defaults_on_and_can_be_disabled() {
        let defaults =
            ReticulumRuntimePolicy::from_toml("[reticulum]").expect("parse default policy");
        assert!(defaults.interface_management_enabled);

        let disabled =
            ReticulumRuntimePolicy::from_toml("[reticulum]\nenable_interface_management = false")
                .expect("parse disabled policy");
        assert!(!disabled.interface_management_enabled);
    }
}
