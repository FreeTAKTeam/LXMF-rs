#[test]
fn daemon_toml_parses_propagation_node_startup_config() {
    let config = reticulum_daemon::config::DaemonConfig::from_toml(
        r#"
display_name = "Field Hub"

[propagation_node]
enabled = true
control_allowed = ["00112233445566778899aabbccddeeff"]
peer_announce_at_start = true
peer_announce_interval_secs = 120
node_announce_at_start = true
node_announce_interval_secs = 300
transfer_limit_kb = 512
sync_limit_kb = 20480
stamp_cost = 21
stamp_cost_flexibility = 4
peering_cost = 23
message_storage_limit_mb = 256
peer_entry_limit = 1000000
peer_entry_limit_per_peer = 1024
peer_entry_ttl_secs = 604800
completed_peer_entry_ttl_secs = 2592000
max_propagation_peers = 512
storage_maintenance_interval_secs = 300
"#,
    )
    .expect("parse propagation node config");

    let propagation = config.propagation_node.expect("propagation node config");
    assert_eq!(propagation.enabled, Some(true));
    assert_eq!(
        propagation.control_allowed,
        vec!["00112233445566778899aabbccddeeff".to_string()]
    );
    assert_eq!(propagation.peer_announce_at_start, Some(true));
    assert_eq!(propagation.peer_announce_interval_secs, Some(120));
    assert_eq!(propagation.node_announce_at_start, Some(true));
    assert_eq!(propagation.node_announce_interval_secs, Some(300));
    assert_eq!(propagation.transfer_limit_kb, Some(512));
    assert_eq!(propagation.sync_limit_kb, Some(20480));
    assert_eq!(propagation.stamp_cost, Some(rns_rpc::PropagationCost::from_integer(21)));
    assert_eq!(propagation.stamp_cost_flexibility, Some(rns_rpc::PropagationCost::from_integer(4)));
    assert_eq!(propagation.peering_cost, Some(rns_rpc::PropagationCost::from_integer(23)));
    assert_eq!(propagation.message_storage_limit_mb, Some(256));
    assert_eq!(propagation.peer_entry_limit, Some(1_000_000));
    assert_eq!(propagation.peer_entry_limit_per_peer, Some(1_024));
    assert_eq!(propagation.peer_entry_ttl_secs, Some(604_800));
    assert_eq!(propagation.completed_peer_entry_ttl_secs, Some(2_592_000));
    assert_eq!(propagation.max_propagation_peers, Some(512));
    assert_eq!(propagation.storage_maintenance_interval_secs, Some(300));
}

#[test]
fn propagation_stamp_cost_is_zero_by_default_and_as_configured_otherwise() {
    let cost = |toml: &str| {
        let config = reticulum_daemon::config::DaemonConfig::from_toml(toml).expect("parse");
        crate::bootstrap::resolve_propagation_node_config(Some(&config)).announce_config.stamp_cost
    };
    let zero = rns_rpc::PropagationCost::ZERO;
    assert_eq!(cost("[propagation_node]\nenabled = true"), zero);
    assert_eq!(cost("[propagation_node]\nstamp_cost = 0"), zero);
    assert_eq!(
        cost("[propagation_node]\nstamp_cost = 8"),
        rns_rpc::PropagationCost::from_integer(8)
    );
}
