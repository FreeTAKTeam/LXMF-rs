#[test]
fn router_storage_policy_and_stats_are_typed_and_runtime_visible() {
    let daemon = RpcDaemon::test_instance();
    let policy = daemon
        .handle_rpc(rpc_request(
            80,
            "router_storage_policy_set",
            json!({
                "message_limit_bytes": 2_500_000,
                "information_limit_bytes": 750_000,
                "retain_node_lxms": true,
            }),
        ))
        .expect("set policy")
        .result
        .expect("policy");
    assert_eq!(policy["message_limit_bytes"].as_u64(), Some(3_000_000));
    assert_eq!(policy["information_limit_bytes"].as_u64(), Some(750_000));
    assert_eq!(policy["retain_node_lxms"].as_bool(), Some(true));

    let stats = daemon
        .handle_rpc(rpc_request(81, "router_stats", json!({})))
        .expect("router stats")
        .result
        .expect("stats");
    assert_eq!(stats["messages"].as_u64(), Some(0));
    assert_eq!(stats["message_bytes"].as_u64(), Some(0));
    assert_eq!(stats["storage_policy"], policy);
}

// Issue #709: an expired throttle was dropped only when the same peer was
// checked again, so peers that never returned stayed in memory for good.
// Python LXMF's `clean_throttled_peers` removes every expired entry.
#[test]
fn expired_propagation_throttles_are_released_without_a_repeat_check() {
    let daemon = RpcDaemon::test_instance();
    let expired = now_i64().saturating_sub(1);
    daemon
        .throttled_propagation_peers
        .lock()
        .expect("throttled propagation peers")
        .extend((0..64_u8).map(|seed| (hex::encode([seed; 16]), expired)));

    daemon.throttle_propagation_peer_for_invalid_stamp(&hex::encode([0xEE; 16]));

    let throttled = daemon.throttled_propagation_peers.lock().expect("throttled propagation peers");
    assert_eq!(throttled.len(), 1);
    drop(throttled);
    assert!(daemon.propagation_peer_is_throttled(&hex::encode([0xEE; 16])));
}
