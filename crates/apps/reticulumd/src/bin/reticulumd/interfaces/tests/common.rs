use super::*;
use rns_transport::iface::{encode_packet_ifac, InterfaceSharedConfig};
use rns_transport::packet::{Packet, PacketDataBuffer};
use std::time::Duration;

struct ConfiguredCarrier(u8);
impl Interface for ConfiguredCarrier {
    fn mtu() -> usize {
        96
    }
    fn ifac_default_size_bytes() -> usize {
        8
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn configured_root_publishes_typed_policy_before_constructor_and_retains_control_handle() {
    let mut manager = InterfaceManager::new(8);
    let iface = InterfaceConfig {
        kind: "serial".to_string(),
        mode: Some("ap".to_string()),
        outgoing: Some(false),
        gravity: Some(7),
        bitrate: Some(1200),
        announce_cap: Some(5),
        network_name: Some("".to_string()),
        networkname: Some("configured-network".to_string()),
        pass_phrase: Some("preferred-key".to_string()),
        passphrase: Some("ignored-key".to_string()),
        ..Default::default()
    };
    let (started, first_poll) = tokio::sync::oneshot::channel();
    let (address, control) = spawn_configured_with_handle(
        &mut manager,
        ConfiguredCarrier(42),
        |context| {
            assert_eq!(
                context
                    .channel
                    .ifac_state
                    .read()
                    .expect("prepared IFAC")
                    .as_ref()
                    .expect("authenticated constructor")
                    .ifac_size(),
                8
            );
            async move {
                let packet = Packet {
                    data: PacketDataBuffer::new_from_slice(b"configured first poll"),
                    ..Default::default()
                };
                let frame =
                    encode_packet_ifac(&context.channel.ifac_state, &packet).expect("first frame");
                started.send(frame).expect("native first-poll observer");
                context.cancel.cancelled().await;
            }
        },
        IfaceRole::Multicast,
        &iface,
    )
    .expect("configured root");
    assert_eq!(control.lock().expect("existing carrier control").0, 42);
    assert_eq!(manager.role(&address), Some(IfaceRole::Multicast));
    assert_eq!(manager.mode(&address), Some(InterfaceMode::AccessPoint));
    assert_eq!(manager.gravity(&address), Some(7));
    assert_eq!(manager.outgoing(&address), Some(false));
    assert_eq!(manager.announce_pacing(&address), Some((1200, 5)));
    assert_eq!(manager.mtu(&address), Some(96));
    assert_eq!(
        manager.shared_config(&address).expect("typed shared policy").passphrase.as_deref(),
        Some("preferred-key")
    );
    let frame = tokio::time::timeout(Duration::from_secs(2), first_poll)
        .await
        .expect("poll")
        .expect("frame");
    let expected = InterfaceSharedConfig {
        network_name: Some("configured-network".to_string()),
        passphrase: Some("preferred-key".to_string()),
        ..Default::default()
    }
    .ifac_context_with_default_size(8)
    .expect("expected carrier default")
    .expect("IFAC");
    assert_eq!(
        expected
            .decode(&frame)
            .expect("valid first wire frame")
            .expect("typed credentials authenticate"),
        Packet {
            data: PacketDataBuffer::new_from_slice(b"configured first poll"),
            ..Default::default()
        }
        .to_bytes()
        .expect("exact plain bytes")
    );
    let workers = manager.take_worker_tree(address);
    assert_eq!(workers.len(), 1);
    assert!(manager.stop_interface(address));
    for worker in workers {
        worker.await.expect("owned carrier joins");
    }
}

#[tokio::test]
async fn configured_root_failure_does_not_construct_worker_or_leave_registration() {
    let mut manager = InterfaceManager::new(8);
    let iface = InterfaceConfig { ifac_size: Some(128), ..Default::default() };
    let result = spawn_configured(
        &mut manager,
        ConfiguredCarrier(0),
        |_| -> std::future::Ready<()> { panic!("invalid policy cannot construct worker") },
        IfaceRole::Unicast,
        &iface,
    );
    assert!(matches!(result, Err(rns_transport::error::RnsError::InvalidArgument)));
    assert!(manager.interface_hashes().is_empty());
}

#[test]
fn failed_typed_policy_publication_keeps_all_old_routing_fields() {
    let mut manager = InterfaceManager::new(8);
    let channel = manager.new_channel(8);
    let address = *channel.address();
    let old = InterfaceConfig {
        networkname: Some("old".to_string()),
        gravity: Some(7),
        ..Default::default()
    };
    apply_runtime_config(&mut manager, address, &old).expect("old policy");
    let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = channel.ifac_state.write().expect("healthy IFAC");
        panic!("poison typed policy publication");
    }));
    assert!(poisoned.is_err());
    let new = InterfaceConfig {
        networkname: Some("new".to_string()),
        gravity: Some(99),
        mode: Some("ap".to_string()),
        outgoing: Some(false),
        bitrate: Some(1200),
        announce_cap: Some(1),
        ..Default::default()
    };
    assert!(apply_runtime_config(&mut manager, address, &new).is_err());
    assert_eq!(manager.mode(&address), Some(InterfaceMode::Full));
    assert_eq!(manager.gravity(&address), Some(7));
    assert_eq!(manager.outgoing(&address), Some(true));
    assert_eq!(manager.announce_pacing(&address), Some((62_500, 2)));
    assert_eq!(
        manager.shared_config(&address).expect("old shared policy").network_name.as_deref(),
        Some("old")
    );
}

#[tokio::test]
async fn synthetic_shared_origin_does_not_disable_explicit_local_authentication() {
    for synthetic in [false, true] {
        let mut manager = InterfaceManager::new(8);
        let iface = InterfaceConfig {
            kind: "local".to_string(),
            synthetic_shared_instance: synthetic,
            networkname: Some("explicit-local-network".to_string()),
            ..Default::default()
        };
        let address = spawn_configured(
            &mut manager,
            ConfiguredCarrier(0),
            move |context| {
                assert_eq!(
                    context.channel.ifac_state.read().expect("prepared local IFAC").is_some(),
                    !synthetic
                );
                async move {
                    context.cancel.cancelled().await;
                }
            },
            IfaceRole::Unicast,
            &iface,
        )
        .expect("local configured root");
        assert!(manager.is_shared_instance(&address), "routing classification precedes activation");
        let workers = manager.take_worker_tree(address);
        manager.stop_interface(address);
        for worker in workers {
            worker.await.expect("local worker joins");
        }
    }
    let from_json: InterfaceConfig = serde_json::from_value(serde_json::json!({
        "type": "local", "synthetic_shared_instance": true,
    }))
    .expect("interface config");
    assert!(!from_json.synthetic_shared_instance, "caller cannot opt into the native exception");
}

#[tokio::test]
async fn unconfigured_bitrate_uses_python_bitrate_guess_and_children_inherit_it() {
    for (kind, expected) in [
        ("tcp_server", 10_000_000),
        ("tcp_client", 10_000_000),
        ("backbone", 100_000_000),
        ("backbone_client", 100_000_000),
        ("kiss", 1_200),
        ("serial", 62_500),
    ] {
        let mut manager = InterfaceManager::new(8);
        let iface = InterfaceConfig { kind: kind.to_string(), ..Default::default() };
        let address = spawn_configured(
            &mut manager,
            ConfiguredCarrier(0),
            |_| async {},
            IfaceRole::Unicast,
            &iface,
        )
        .expect("configured root");
        assert_eq!(manager.announce_pacing(&address), Some((expected, 2)), "{kind}");
        let child = manager
            .spawn_inheriting(address, ConfiguredCarrier(1), |_| async {})
            .expect("spawned child");
        assert_eq!(manager.announce_pacing(&child), Some((expected, 2)), "{kind} child");
    }
}

#[tokio::test]
async fn configured_bitrate_and_cap_override_the_kind_default() {
    let mut manager = InterfaceManager::new(8);
    let iface = InterfaceConfig {
        kind: "tcp_server".to_string(),
        bitrate: Some(1_200),
        ..Default::default()
    };
    let address = spawn_configured(
        &mut manager,
        ConfiguredCarrier(0),
        |_| async {},
        IfaceRole::Unicast,
        &iface,
    )
    .expect("configured root");
    assert_eq!(manager.announce_pacing(&address), Some((1_200, 2)));

    let iface = InterfaceConfig {
        kind: "backbone".to_string(),
        announce_cap: Some(7),
        ..Default::default()
    };
    let address = spawn_configured(
        &mut manager,
        ConfiguredCarrier(1),
        |_| async {},
        IfaceRole::Unicast,
        &iface,
    )
    .expect("configured root");
    assert_eq!(manager.announce_pacing(&address), Some((100_000_000, 7)));
}

/// Issue #649: RNS 1.5.5 copies `recursive_prs`, both internal-announce
/// flags and the announce cap onto spawned children. The whole operator path
/// (TOML, settings map, configured root, spawned child) carries them.
#[tokio::test]
async fn rns_1_5_5_configured_child_properties_reach_spawned_children() {
    let config = reticulum_daemon::config::DaemonConfig::from_toml(
        r#"
interfaces = [
  { type = "tcp_server", enabled = true, name = "spawner", host = "127.0.0.1", port = 4242, recursive_prs = true, announces_from_internal = false, announces_to_internal = true, announce_cap = 7 },
  { type = "tcp_server", enabled = true, name = "default", host = "127.0.0.1", port = 4243 }
]
"#,
    )
    .expect("parse inherited child properties");
    let spawner = &config.interfaces[0];
    assert_eq!(spawner.recursive_prs, Some(true));
    let settings = spawner.settings_json().expect("settings");
    assert_eq!(settings["recursive_prs"], true);
    assert_eq!(config.interfaces[1].recursive_prs, None, "unset means the reference default");
    assert!(config.interfaces[1].settings_json().expect("settings").get("recursive_prs").is_none());

    let mut manager = InterfaceManager::new(8);
    let root = spawn_configured(
        &mut manager,
        ConfiguredCarrier(0),
        |_| async {},
        IfaceRole::Unicast,
        spawner,
    )
    .expect("configured root");
    let child =
        manager.spawn_inheriting(root, ConfiguredCarrier(1), |_| async {}).expect("spawned child");
    for address in [root, child] {
        let shared = manager.shared_config(&address).expect("registered");
        assert_eq!(shared.recursive_prs, Some(true));
        assert_eq!(shared.announces_from_internal, Some(false));
        assert_eq!(shared.announces_to_internal, Some(true));
        assert_eq!(manager.announce_pacing(&address), Some((10_000_000, 7)));
        assert_eq!(
            manager.unknown_path_search(&address),
            Some(rns_transport::iface::UnknownPathSearch::AllInterfaces)
        );
    }
}

/// #821: RNS 1.6.2 per-interface `destination_cost` and `pr_cost` reach the
/// interface's shared config, clamped to `0..=100`, and its spawned children.
#[tokio::test]
async fn rns_1_6_2_interface_stamp_costs_reach_the_interface_and_its_children() {
    use rns_core::stamp::StampCost;
    let config = reticulum_daemon::config::DaemonConfig::from_toml(
        r#"
interfaces = [
  { type = "tcp_server", enabled = true, name = "relaxed", host = "127.0.0.1", port = 4242, destination_cost = 8.5, pr_cost = 140.0 },
  { type = "tcp_server", enabled = true, name = "default", host = "127.0.0.1", port = 4243 }
]
"#,
    )
    .expect("parse interface stamp costs");
    let relaxed = &config.interfaces[0];
    let settings = relaxed.settings_json().expect("settings");
    assert_eq!(settings["destination_cost"], 8.5);
    assert_eq!(settings["pr_cost"], 140.0);
    assert!(config.interfaces[1].settings_json().expect("settings").get("pr_cost").is_none());

    let mut manager = InterfaceManager::new(8);
    let root = spawn_configured(
        &mut manager,
        ConfiguredCarrier(0),
        |_| async {},
        IfaceRole::Unicast,
        relaxed,
    )
    .expect("configured root");
    let child =
        manager.spawn_inheriting(root, ConfiguredCarrier(1), |_| async {}).expect("spawned child");
    for address in [root, child] {
        let shared = manager.shared_config(&address).expect("registered");
        assert_eq!(shared.destination_cost, StampCost::from_cost(8.5).ok());
        assert_eq!(shared.pr_cost, Some(StampCost::MAX), "clamped to 100 as upstream does");
    }

    let invalid = reticulum_daemon::config::DaemonConfig::from_toml(
        r#"
interfaces = [{ type = "tcp_server", enabled = true, name = "bad", host = "127.0.0.1", port = 4244, pr_cost = nan }]
"#,
    );
    assert!(invalid.is_err(), "a cost that is not finite is refused");
}
