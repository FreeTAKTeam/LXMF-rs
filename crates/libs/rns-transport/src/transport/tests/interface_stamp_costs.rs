//! #821: RNS 1.6.2's per-interface `destination_cost` and `pr_cost` replace
//! the transport-wide requirement for announces and path requests that
//! arrive on that interface, reach spawned children by inheritance, and are
//! what this node reports for the interface in an extended tunnel synthesis.
use super::*;
use crate::iface::InterfaceSharedConfig;
use crate::transport::tunnel_synthesis::LocalSynthesisInfo;
use rns_core::stamp::StampCost;

fn reference_packet(name: &str) -> Packet {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../test-support/fixtures/rns_1_6_1_announce_stamps.json"
    ))
    .expect("reference fixture");
    let case = fixture["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == name)
        .expect("case");
    let raw = hex::decode(case["packet"].as_str().expect("packet")).expect("hex");
    Packet::from_bytes(&raw).expect("decodes")
}

fn cost(value: f64) -> StampCost {
    StampCost::from_cost(value).expect("cost")
}

#[tokio::test]
async fn interface_costs_replace_the_transport_requirement_on_that_interface() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("interface-costs", &identity, true);
    config.set_announce_stamp_policy(AnnounceStampPolicy {
        required: StampCost::DESTINATION_COST,
        enforced: true,
    });
    let transport = Transport::new(config);
    let handler = transport.get_handler();
    let (relaxed, plain, child) = {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        let relaxed = *manager.new_channel(16).address();
        let plain = *manager.new_channel(16).address();
        let child = *manager.new_channel(16).address();
        let own = InterfaceSharedConfig {
            destination_cost: Some(cost(6.0)),
            pr_cost: Some(cost(4.0)),
            ..Default::default()
        };
        assert!(manager.try_set_shared_config(relaxed, own).expect("plain config"));
        assert!(manager.inherit_runtime_config(relaxed, child));
        (relaxed, plain, child)
    };

    // Mined at 6.0: below the transport's 23.5, enough for the interface's 6.0.
    let stamped = reference_packet("stamped_with_app_data");
    let guard = handler.lock().await;
    assert!(guard.validate_announce(&stamped, &plain).await.expect("valid").is_none());
    assert!(guard.validate_announce(&stamped, &relaxed).await.expect("valid").is_some());
    assert!(guard.validate_announce(&stamped, &child).await.expect("valid").is_some());
    assert_eq!(guard.stamp_policy(&plain).await.required, StampCost::DESTINATION_COST);

    let reported = LocalSynthesisInfo::for_interface(&guard, &relaxed).await;
    assert_eq!(reported.destination_cost, cost(6.0));
    assert_eq!(reported.path_request_cost, cost(4.0));
    let default = LocalSynthesisInfo::for_interface(&guard, &plain).await;
    assert_eq!(default.destination_cost, StampCost::DESTINATION_COST);
    assert_eq!(default.path_request_cost, StampCost::PATH_REQUEST_COST);
}
