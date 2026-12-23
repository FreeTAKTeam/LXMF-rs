#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::PacketType;
    use std::process::Command;

    include!("iface_tests_parts/closed_tx_queue_cleanup.rs");
    include!("iface_tests_parts/issue_609_announce_queue_limit.rs");
    include!("iface_tests_parts/inheritance_lock_poison.rs");
    include!("iface_tests_parts/issue_608_policy_publication.rs");
    include!("iface_tests_parts/issue_608_prepared_spawn.rs");

    #[test]
    fn new_channel_defaults_to_unicast_role() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel(16);
        assert_eq!(mgr.role(channel.address()), Some(IfaceRole::Unicast));
        assert_eq!(mgr.mode(channel.address()), Some(InterfaceMode::Full));
    }

    #[test]
    fn new_channel_with_role_records_multicast_tag() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel_with_role(16, IfaceRole::Multicast);
        assert_eq!(mgr.role(channel.address()), Some(IfaceRole::Multicast));
        assert!(mgr.has_role(IfaceRole::Multicast));
    }

    #[test]
    fn new_channel_with_mode_records_mode() {
        let mut mgr = InterfaceManager::new(16);
        let channel =
            mgr.new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Boundary);
        assert_eq!(mgr.mode(channel.address()), Some(InterfaceMode::Boundary));
    }

    #[test]
    fn interface_gravity_defaults_and_updates_with_policy() {
        let mut mgr = InterfaceManager::new(16);
        let channel =
            mgr.new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Gateway);

        assert_eq!(mgr.gravity(channel.address()), Some(0));
        assert_eq!(
            mgr.policy(channel.address()),
            Some(InterfacePolicy { mode: InterfaceMode::Gateway, gravity: 0 })
        );
        assert!(mgr.set_gravity(*channel.address(), 17));
        assert_eq!(mgr.gravity(channel.address()), Some(17));
        assert_eq!(
            mgr.policy(channel.address()),
            Some(InterfacePolicy { mode: InterfaceMode::Gateway, gravity: 17 })
        );
    }

    #[test]
    fn new_channel_defaults_to_outgoing_enabled() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel(16);
        assert_eq!(mgr.outgoing(channel.address()), Some(true));
    }

    #[test]
    fn set_outgoing_updates_registered_iface() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel(16);
        assert!(mgr.set_outgoing(*channel.address(), false));
        assert_eq!(mgr.outgoing(channel.address()), Some(false));
    }

    #[test]
    fn new_channel_defaults_to_python_style_announce_pacing() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel(16);
        assert_eq!(mgr.announce_pacing(channel.address()), Some((62_500, 2)));
    }

    #[test]
    fn new_context_records_configured_interface_mtu() {
        let mut mgr = InterfaceManager::new(16);
        let context = mgr.new_context(crate::iface::kiss::KissInterface::new("ttyUSB0", 57_600).with_mtu(220));

        assert_eq!(mgr.mtu(context.channel.address()), Some(220));
    }

    #[tokio::test]
    async fn stop_interface_cancels_spawned_worker_context() {
        struct TestInterface;

        impl Interface for TestInterface {
            fn mtu() -> usize {
                64
            }
        }

        let mut mgr = InterfaceManager::new(16);
        let (tx, rx) = tokio::sync::oneshot::channel();
        let address = mgr.spawn(TestInterface, |context| async move {
            context.cancel.cancelled().await;
            tx.send(()).expect("stop observer remains connected");
        });

        assert!(mgr.stop_interface(address));
        tokio::time::timeout(std::time::Duration::from_secs(1), rx)
            .await
            .expect("worker should observe interface stop")
            .expect("worker should report stop");
    }

    #[tokio::test]
    async fn stop_interface_cancels_inherited_children_and_waits_for_workers() {
        struct TestInterface;

        impl Interface for TestInterface {
            fn mtu() -> usize {
                64
            }
        }

        let mut manager = InterfaceManager::new(16);
        let parent = *manager.new_channel(8).address();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let child = manager
            .spawn_inheriting(parent, TestInterface, |context| async move {
                context.cancel.cancelled().await;
                tx.send(()).expect("child stop observer remains connected");
            })
            .expect("spawn inherited child");
        let workers = manager.take_worker_tree(parent);
        assert_eq!(workers.len(), 1);
        assert!(manager.stop_interface(parent));
        assert_eq!(manager.role(&child), None);
        assert!(manager.interface_hashes().is_empty());
        tokio::time::timeout(std::time::Duration::from_secs(1), rx)
            .await
            .expect("child cancellation")
            .expect("child worker result");
        for worker in workers {
            tokio::time::timeout(std::time::Duration::from_secs(1), worker)
                .await
                .expect("child worker completion")
                .expect("child worker join");
        }
    }

    #[tokio::test]
    async fn direct_packet_over_configured_mtu_is_not_queued() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr
            .new_channel_with_role_mode_mtu(16, IfaceRole::Unicast, InterfaceMode::Full, 20)
            .tx_channel;
        let iface = mgr.ifaces[0].address;
        let packet = packet_with_wire_len(21);

        let trace = mgr.send(TxMessage { tx_type: TxMessageType::Direct(iface), packet }).await;

        assert_eq!(trace.matched_ifaces, 1);
        assert_eq!(trace.sent_ifaces, 0);
        assert_eq!(trace.failed_ifaces, 1);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn direct_packet_at_configured_mtu_is_queued() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr
            .new_channel_with_role_mode_mtu(16, IfaceRole::Unicast, InterfaceMode::Full, 20)
            .tx_channel;
        let iface = mgr.ifaces[0].address;
        let packet = packet_with_wire_len(20);

        let trace =
            mgr.send(TxMessage { tx_type: TxMessageType::Direct(iface), packet: packet.clone() }).await;

        assert_eq!(trace.matched_ifaces, 1);
        assert_eq!(trace.sent_ifaces, 1);
        assert_eq!(trace.failed_ifaces, 0);
        let sent = rx.try_recv().expect("packet should fit configured mtu");
        assert_eq!(sent.packet, packet);
    }

    #[tokio::test]
    async fn broadcast_over_one_iface_mtu_still_uses_larger_iface() {
        let mut mgr = InterfaceManager::new(16);
        let mut small_rx = mgr
            .new_channel_with_role_mode_mtu(16, IfaceRole::Unicast, InterfaceMode::Full, 20)
            .tx_channel;
        let mut large_rx = mgr
            .new_channel_with_role_mode_mtu(16, IfaceRole::Unicast, InterfaceMode::Full, 24)
            .tx_channel;
        let packet = packet_with_wire_len(22);

        let trace =
            mgr.send(TxMessage { tx_type: TxMessageType::Broadcast(None), packet: packet.clone() }).await;

        assert_eq!(trace.matched_ifaces, 2);
        assert_eq!(trace.sent_ifaces, 1);
        assert_eq!(trace.failed_ifaces, 1);
        assert!(small_rx.try_recv().is_err());
        let sent = large_rx.try_recv().expect("larger iface should receive packet");
        assert_eq!(sent.packet, packet);
    }

    #[test]
    fn set_announce_pacing_updates_registered_iface() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel(16);
        assert!(mgr.set_announce_pacing(*channel.address(), 1200, 5));
        assert_eq!(mgr.announce_pacing(channel.address()), Some((1200, 5)));
    }

    #[test]
    fn set_shared_config_updates_registered_iface_and_virtual_copy() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel(16);
        let config = InterfaceSharedConfig {
            bootstrap_only: Some(true),
            ifac_size: Some(16),
            network_name: Some("field-net".to_string()),
            passphrase: Some("shared-secret".to_string()),
            ingress_control: Some(false),
            discoverable: Some(true),
            discovery_name: Some("field node".to_string()),
            latitude: Some(45.5),
            ..InterfaceSharedConfig::default()
        };

        assert!(mgr.set_shared_config(*channel.address(), config.clone()));
        assert_eq!(mgr.shared_config(channel.address()), Some(&config));
        assert!(channel
            .ifac_state
            .read()
            .expect("IFAC state lock")
            .is_some());

        let virtual_iface = mgr
            .register_virtual_iface(*channel.address(), IfaceRole::Unicast)
            .expect("virtual iface");
        assert_eq!(mgr.shared_config(&virtual_iface), Some(&config));
        let virtual_state = mgr
            .ifaces
            .iter()
            .find(|iface| iface.address == virtual_iface)
            .expect("virtual interface state")
            .ifac_state
            .read()
            .expect("virtual IFAC state lock");
        assert!(virtual_state.is_some());
    }

    #[tokio::test]
    async fn inherited_interface_worker_starts_with_parent_ifac_policy() {
        struct TestInterface;

        impl Interface for TestInterface {
            fn mtu() -> usize {
                64
            }
        }

        let mut manager = InterfaceManager::new(16);
        let parent = manager.new_channel(16);
        let parent_address = *parent.address();
        assert!(manager.set_shared_config(
            parent_address,
            InterfaceSharedConfig {
                network_name: Some("tcp-child-network".to_string()),
                passphrase: Some("tcp-child-secret".to_string()),
                ..Default::default()
            }
        ));

        let (tx, rx) = tokio::sync::oneshot::channel();
        let child = manager.spawn_inheriting(
            parent_address,
            TestInterface,
            move |context: InterfaceContext<TestInterface>| async move {
                let state = context.channel.ifac_state.clone();
                let result = state
                    .read()
                    .expect("IFAC state lock")
                    .as_ref()
                    .map(|_| decode_packet_ifac(&state, &[0, 1]).is_err())
                    .unwrap_or(false);
                assert!(tx.send(result).is_ok(), "child IFAC policy observer closed");
            },
        ).expect("parent policy inherited before worker spawn");

        assert!(rx.await.expect("child worker result"));
        assert_eq!(
            manager.shared_config(&child).and_then(|config| config.passphrase.as_deref()),
            Some("tcp-child-secret")
        );
        manager.stop_interface(parent_address);
        manager.stop_interface(child);
    }

    #[test]
    fn invalid_ifac_reconfiguration_preserves_the_previous_live_context() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel(16);
        let address = *channel.address();
        let valid = InterfaceSharedConfig {
            network_name: Some("field-net".to_string()),
            ..Default::default()
        };
        assert!(mgr.set_shared_config(address, valid.clone()));
        assert!(!mgr.set_shared_config(
            address,
            InterfaceSharedConfig { ifac_size: Some(16), ..Default::default() },
        ));
        assert_eq!(mgr.shared_config(&address), Some(&valid));
        assert!(channel
            .ifac_state
            .read()
            .expect("IFAC state lock")
            .is_some());
    }

    #[test]
    fn live_ifac_rotation_never_admits_plaintext_during_reconfiguration() {
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc, Barrier, Mutex,
        };

        let mut manager = InterfaceManager::new(16);
        let channel = manager.new_channel(16);
        let address = *channel.address();
        assert!(manager.set_shared_config(
            address,
            InterfaceSharedConfig {
                network_name: Some("rotation-net".to_string()),
                passphrase: Some("credential-a".to_string()),
                ..InterfaceSharedConfig::default()
            }
        ));
        let state = channel.ifac_state.clone();
        let manager = Arc::new(Mutex::new(manager));
        let start = Arc::new(Barrier::new(2));
        let writer_active = Arc::new(AtomicBool::new(false));
        let writer_done = Arc::new(AtomicBool::new(false));
        let plaintext_admitted = Arc::new(AtomicBool::new(false));
        let reads_during_rotation = Arc::new(AtomicUsize::new(0));
        let plaintext = vec![0x00, 0x01];

        let reader_state = state.clone();
        let reader_start = start.clone();
        let reader_writer_active = writer_active.clone();
        let reader_writer_done = writer_done.clone();
        let reader_plaintext_admitted = plaintext_admitted.clone();
        let reader_reads_during_rotation = reads_during_rotation.clone();
        let reader = std::thread::spawn(move || {
            reader_start.wait();
            let mut attempts = 0usize;
            while !reader_writer_done.load(Ordering::Acquire) {
                if decode_packet_ifac(&reader_state, &plaintext).is_ok() {
                    reader_plaintext_admitted.store(true, Ordering::Release);
                    break;
                }
                if reader_writer_active.load(Ordering::Acquire) {
                    reader_reads_during_rotation.fetch_add(1, Ordering::Relaxed);
                }
                attempts += 1;
                if attempts.is_multiple_of(64) {
                    std::thread::yield_now();
                }
            }
        });

        let writer_start = start;
        let writer_manager = manager.clone();
        let writer_active = writer_active.clone();
        let writer_plaintext_admitted = plaintext_admitted.clone();
        let writer_reads_during_rotation = reads_during_rotation.clone();
        let writer_done_for_join = writer_done.clone();
        let writer = std::thread::spawn(move || {
            writer_start.wait();
            for (index, passphrase) in ["credential-b", "credential-a"]
                .into_iter()
                .cycle()
                .take(2_000)
                .enumerate()
            {
                let config = InterfaceSharedConfig {
                    network_name: Some("rotation-net".to_string()),
                    passphrase: Some(passphrase.to_string()),
                    ..InterfaceSharedConfig::default()
                };
                assert!(writer_manager
                    .lock()
                    .expect("interface manager lock")
                    .set_shared_config(address, config));
                if index == 0 {
                    writer_active.store(true, Ordering::Release);
                    while writer_reads_during_rotation.load(Ordering::Acquire) == 0
                        && !writer_plaintext_admitted.load(Ordering::Acquire)
                    {
                        std::thread::yield_now();
                    }
                }
            }
            writer_active.store(false, Ordering::Release);
            writer_done.store(true, Ordering::Release);
        });

        let writer_result = writer.join();
        writer_done_for_join.store(true, Ordering::Release);
        reader.join().expect("plaintext admission monitor");
        writer_result.expect("live IFAC reconfiguration");
        assert!(
            reads_during_rotation.load(Ordering::Acquire) > 0,
            "plaintext ingress was checked after credential rotation began"
        );
        assert!(
            !plaintext_admitted.load(Ordering::Acquire),
            "plaintext ingress must stay rejected while IFAC credentials rotate"
        );
    }

    #[test]
    fn interface_context_uses_carrier_specific_ifac_default_size() {
        struct EightByteCarrier;

        impl Interface for EightByteCarrier {
            fn mtu() -> usize {
                508
            }

            fn ifac_default_size_bytes() -> usize {
                8
            }
        }

        let mut mgr = InterfaceManager::new(16);
        let context = mgr.new_context(EightByteCarrier);
        assert_eq!(context.channel.ifac_default_size_bytes, 8);
    }

    #[test]
    fn set_mode_updates_registered_iface() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel(16);
        assert!(mgr.set_mode(*channel.address(), InterfaceMode::Roaming));
        assert_eq!(mgr.mode(channel.address()), Some(InterfaceMode::Roaming));
    }

    #[test]
    fn full_hash_roundtrips_to_internal_address() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel(16);
        let full_hash = mgr.full_hash(channel.address()).expect("full hash");
        assert_eq!(full_hash.as_slice().len(), crate::hash::HASH_SIZE);
        assert_eq!(mgr.address_for_full_hash(&full_hash), Some(*channel.address()));
    }

    #[test]
    fn role_returns_none_for_unknown_address() {
        let mgr = InterfaceManager::new(16);
        let fake = AddressHash::new_from_hash(&Hash::new_from_slice(&[0u8; 32]));
        assert_eq!(mgr.role(&fake), None);
        assert_eq!(mgr.mode(&fake), None);
    }

    #[test]
    fn each_new_channel_gets_a_unique_address_hash() {
        let mut mgr = InterfaceManager::new(16);
        let a = *mgr.new_channel(16).address();
        let b = *mgr.new_channel(16).address();
        let c = *mgr.new_channel_with_role(16, IfaceRole::Multicast).address();
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(b, c);
    }

    #[test]
    fn stop_interface_marks_iface_stopped_and_cleanup_removes_it() {
        let mut mgr = InterfaceManager::new(16);
        let channel = mgr.new_channel_with_role(16, IfaceRole::Multicast);
        let addr = *channel.address();
        assert_eq!(mgr.iface_count(), 1);
        assert!(mgr.stop_interface(addr));
        assert_eq!(mgr.iface_count(), 0);
    }

    fn packet_with_wire_len(wire_len: usize) -> Packet {
        let mut packet = Packet::default();
        let base_len = packet.to_bytes().expect("default packet serializes").len();
        assert!(wire_len >= base_len, "test packet wire length must include header");
        packet.data.safe_write(&vec![0; wire_len - base_len]);
        assert_eq!(packet.to_bytes().expect("sized packet serializes").len(), wire_len);
        packet
    }

    #[test]
    fn iface_source_default_is_none() {
        let src = IfaceSource::default();
        assert_eq!(src, IfaceSource::None);
    }

    #[test]
    fn iface_role_default_is_unicast() {
        let role = IfaceRole::default();
        assert_eq!(role, IfaceRole::Unicast);
    }

    #[test]
    fn interface_mode_parse_matches_python_aliases() {
        assert_eq!(InterfaceMode::parse("full"), Ok(Some(InterfaceMode::Full)));
        assert_eq!(InterfaceMode::parse("accesspoint"), Ok(Some(InterfaceMode::AccessPoint)));
        assert_eq!(InterfaceMode::parse("ap"), Ok(Some(InterfaceMode::AccessPoint)));
        assert_eq!(InterfaceMode::parse("pointtopoint"), Ok(Some(InterfaceMode::PointToPoint)));
        assert_eq!(InterfaceMode::parse("ptp"), Ok(Some(InterfaceMode::PointToPoint)));
        assert_eq!(InterfaceMode::parse("roaming"), Ok(Some(InterfaceMode::Roaming)));
        assert_eq!(InterfaceMode::parse("boundary"), Ok(Some(InterfaceMode::Boundary)));
        assert_eq!(InterfaceMode::parse("gw"), Ok(Some(InterfaceMode::Gateway)));
        assert_eq!(InterfaceMode::parse("internal"), Ok(Some(InterfaceMode::Internal)));
        assert!(InterfaceMode::parse("unknown").is_err());
    }

    #[test]
    fn interface_mode_discovers_unknown_paths_matches_python_constant() {
        assert!(!InterfaceMode::Full.discovers_unknown_paths());
        assert!(InterfaceMode::AccessPoint.discovers_unknown_paths());
        assert!(!InterfaceMode::PointToPoint.discovers_unknown_paths());
        assert!(InterfaceMode::Roaming.discovers_unknown_paths());
        assert!(!InterfaceMode::Boundary.discovers_unknown_paths());
        assert!(InterfaceMode::Gateway.discovers_unknown_paths());
        assert!(InterfaceMode::Internal.discovers_unknown_paths());
    }

    #[test]
    fn virtual_iface_inherits_host_mode() {
        let mut mgr = InterfaceManager::new(16);
        let host = *mgr
            .new_channel_with_role_and_mode(16, IfaceRole::Multicast, InterfaceMode::Gateway)
            .address();
        let virtual_iface =
            mgr.register_virtual_iface(host, IfaceRole::VirtualUnicast).expect("virtual iface");
        assert_eq!(mgr.mode(&virtual_iface), Some(InterfaceMode::Gateway));
    }

    #[test]
    fn virtual_iface_inherits_host_announce_pacing() {
        let mut mgr = InterfaceManager::new(16);
        let host = *mgr
            .new_channel_with_role_and_mode(16, IfaceRole::Multicast, InterfaceMode::Gateway)
            .address();
        assert!(mgr.set_announce_pacing(host, 1200, 5));
        let virtual_iface =
            mgr.register_virtual_iface(host, IfaceRole::VirtualUnicast).expect("virtual iface");
        assert_eq!(mgr.announce_pacing(&virtual_iface), Some((1200, 5)));
    }

    #[test]
    fn virtual_iface_inherits_host_gravity() {
        let mut mgr = InterfaceManager::new(16);
        let host = *mgr
            .new_channel_with_role_and_mode(16, IfaceRole::Multicast, InterfaceMode::Gateway)
            .address();
        assert!(mgr.set_gravity(host, -4));

        let virtual_iface =
            mgr.register_virtual_iface(host, IfaceRole::VirtualUnicast).expect("virtual iface");

        assert_eq!(mgr.gravity(&virtual_iface), Some(-4));
    }

    #[test]
    fn accepted_child_can_inherit_parent_runtime_config() {
        let mut mgr = InterfaceManager::new(16);
        let parent = *mgr
            .new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Gateway)
            .address();
        let child = *mgr.new_channel(16).address();
        let shared_config = InterfaceSharedConfig {
            announce_rate_target: Some(120),
            announce_rate_grace: Some(2),
            announce_rate_penalty: Some(30),
            ingress_control: Some(false),
            egress_control: Some(true),
            ..Default::default()
        };

        assert!(mgr.set_outgoing(parent, false));
        assert!(mgr.set_gravity(parent, 9));
        assert!(mgr.set_announce_pacing(parent, 1200, 5));
        assert!(mgr.set_shared_config(parent, shared_config.clone()));

        assert!(mgr.inherit_runtime_config(parent, child));

        assert_eq!(mgr.mode(&child), Some(InterfaceMode::Gateway));
        assert_eq!(mgr.gravity(&child), Some(9));
        assert_eq!(mgr.outgoing(&child), Some(false));
        assert_eq!(mgr.announce_pacing(&child), Some((1200, 5)));
        assert_eq!(mgr.shared_config(&child), Some(&shared_config));
    }

    #[test]
    fn local_client_classification_uses_the_shared_parent() {
        let mut mgr = InterfaceManager::new(16);
        let parent = *mgr.new_channel(16).address();
        let child = *mgr.new_channel(16).address();
        let ordinary = *mgr.new_channel(16).address();

        assert!(!mgr.is_local_client_interface(&parent));
        assert!(!mgr.is_local_client_interface(&child));
        assert!(mgr.local_client_interfaces().is_empty());

        assert!(mgr.set_shared_instance(parent, true));
        assert!(mgr.inherit_runtime_config(parent, child));

        assert!(!mgr.is_local_client_interface(&parent));
        assert!(mgr.is_local_client_interface(&child));
        assert!(!mgr.is_local_client_interface(&ordinary));
        assert_eq!(mgr.local_client_interfaces(), vec![child]);

        assert!(mgr.set_shared_instance(parent, false));
        assert!(!mgr.is_local_client_interface(&child));
        assert!(mgr.local_client_interfaces().is_empty());
    }

    #[test]
    #[ignore = "requires pinned Python Reticulum checkout at RETICULUM_PY_REPO"]
    fn pinned_python_local_client_classification_matches_parent_relationship() {
        const PINNED_RETICULUM: &str = "99de23c040d507e3fefca19e87b182302902725d";
        let python_repo = std::env::var("RETICULUM_PY_REPO")
            .expect("set RETICULUM_PY_REPO to the pinned Python Reticulum checkout");
        let revision = Command::new("git")
            .args(["-C", &python_repo, "rev-parse", "HEAD"])
            .output()
            .expect("read pinned Python Reticulum revision");
        assert!(revision.status.success(), "git rev-parse failed for {python_repo}");
        assert_eq!(
            String::from_utf8_lossy(&revision.stdout).trim(),
            PINNED_RETICULUM,
            "classification differential must use the issue's pinned Python reference"
        );

        let python = std::env::var("LXMF_PYTHON_BIN").unwrap_or_else(|_| "python3".to_string());
        let script = r#"
from types import SimpleNamespace
from RNS.Transport import Transport
shared_parent = SimpleNamespace(is_local_shared_instance=True)
ordinary_parent = SimpleNamespace()
attached_child = SimpleNamespace(parent_interface=shared_parent)
ordinary_child = SimpleNamespace(parent_interface=ordinary_parent)
print(",".join(str(Transport.is_local_client_interface(iface)).lower() for iface in (
    shared_parent, attached_child, ordinary_parent, ordinary_child
)))
"#;
        let reference = Command::new(python)
            .args(["-c", script])
            .env("PYTHONPATH", format!("{python_repo}:{}", std::env::var("PYTHONPATH").unwrap_or_default()))
            .output()
            .expect("run pinned Python local-client classification");
        assert!(
            reference.status.success(),
            "pinned Python classification failed: {}",
            String::from_utf8_lossy(&reference.stderr)
        );
        let expected = String::from_utf8_lossy(&reference.stdout).trim().to_string();

        let mut manager = InterfaceManager::new(16);
        let shared_parent = *manager.new_channel(16).address();
        let attached_child = *manager.new_channel(16).address();
        let ordinary_parent = *manager.new_channel(16).address();
        let ordinary_child = *manager.new_channel(16).address();
        assert!(manager.set_shared_instance(shared_parent, true));
        assert!(manager.inherit_runtime_config(shared_parent, attached_child));
        assert!(manager.inherit_runtime_config(ordinary_parent, ordinary_child));
        let actual = [shared_parent, attached_child, ordinary_parent, ordinary_child]
            .map(|address| manager.is_local_client_interface(&address))
            .map(|is_client| is_client.to_string())
            .join(",");

        assert_eq!(actual, expected, "Rust and pinned Python classification differ");
    }

    #[test]
    fn virtual_iface_inherits_host_mtu() {
        let mut mgr = InterfaceManager::new(16);
        let host = *mgr.new_channel_with_role_mode_mtu(
            16,
            IfaceRole::Multicast,
            InterfaceMode::Gateway,
            220,
        )
        .address();

        let virtual_iface =
            mgr.register_virtual_iface(host, IfaceRole::VirtualUnicast).expect("virtual iface");

        assert_eq!(mgr.mtu(&virtual_iface), Some(220));
    }

    #[tokio::test]
    async fn access_point_blocks_remote_announce_broadcasts() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr
            .new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::AccessPoint)
            .tx_channel;
        let packet = announce_packet();
        let trace = mgr
            .send_with_announce_policy(
                TxMessage { tx_type: TxMessageType::Broadcast(None), packet: packet.clone() },
                Some(AnnounceBroadcastPolicy {
                    local_destination: false,
                    next_hop_iface_mode: Some(InterfaceMode::Full),
                    next_hop_announces_to_internal: None,
                }),
            )
            .await;
        assert_eq!(trace.sent_ifaces, 0);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn outgoing_disabled_iface_drops_broadcast_tx() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr.new_channel(16).tx_channel;
        let iface = mgr.ifaces[0].address;
        assert!(mgr.set_outgoing(iface, false));
        let packet = Packet::default();

        let trace =
            mgr.send(TxMessage { tx_type: TxMessageType::Broadcast(None), packet }).await;

        assert_eq!(trace.sent_ifaces, 0);
        assert_eq!(trace.matched_ifaces, 0);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn outgoing_disabled_iface_drops_direct_tx() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr.new_channel(16).tx_channel;
        let iface = mgr.ifaces[0].address;
        assert!(mgr.set_outgoing(iface, false));
        let packet = Packet::default();

        let trace = mgr.send(TxMessage { tx_type: TxMessageType::Direct(iface), packet }).await;

        assert_eq!(trace.sent_ifaces, 0);
        assert_eq!(trace.matched_ifaces, 0);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn scoped_broadcast_targets_only_selected_iface_but_keeps_broadcast_tx_type() {
        let mut mgr = InterfaceManager::new(16);
        let mut first_rx = mgr.new_channel(16).tx_channel;
        let mut second_rx = mgr.new_channel(16).tx_channel;
        let first_iface = mgr.ifaces[0].address;
        let second_iface = mgr.ifaces[1].address;

        let trace = mgr
            .send_broadcast_on_iface(second_iface, path_request_packet())
            .await;

        assert_eq!(trace.matched_ifaces, 1);
        assert_eq!(trace.sent_ifaces, 1);
        assert!(first_rx.try_recv().is_err());
        let sent = second_rx.try_recv().expect("selected iface should receive scoped broadcast");
        assert_eq!(sent.tx_type, TxMessageType::Broadcast(None));

        let second_trace = mgr
            .send_broadcast_on_iface(first_iface, path_request_packet())
            .await;
        assert_eq!(second_trace.matched_ifaces, 1);
        assert_eq!(second_trace.sent_ifaces, 1);
        assert!(first_rx.try_recv().is_ok());
    }

    #[tokio::test]
    async fn egress_control_limits_rapid_path_request_broadcasts() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr.new_channel(16).tx_channel;
        let iface = mgr.ifaces[0].address;
        assert!(mgr.set_shared_config(
            iface,
            InterfaceSharedConfig {
                egress_control: Some(true),
                ec_pr_freq: Some(0.1),
                ..Default::default()
            },
        ));

        for _ in 0..OUTGOING_PR_MIN_LIMIT_SAMPLES {
            let trace = mgr
                .send_recursive_path_request(TxMessage {
                    tx_type: TxMessageType::Broadcast(None),
                    packet: path_request_packet(),
                })
                .await;
            assert_eq!(trace.sent_ifaces, 1);
            assert!(rx.try_recv().is_ok());
        }

        let limited = mgr
            .send_recursive_path_request(TxMessage {
                tx_type: TxMessageType::Broadcast(None),
                packet: path_request_packet(),
            })
            .await;
        assert_eq!(limited.matched_ifaces, 1);
        assert_eq!(limited.sent_ifaces, 0);
        assert_eq!(limited.failed_ifaces, 1);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn rns_1_5_2_shared_instance_interfaces_bypass_dataplane_control() {
        let mut manager = InterfaceManager::new(16);
        let channel = manager.new_channel(16);
        let address = *channel.address();
        assert!(manager.set_shared_instance(address, true));
        assert!(manager.set_shared_config(
            address,
            crate::iface::InterfaceSharedConfig {
                ingress_control: Some(true),
                egress_control: Some(true),
                ic_pr_burst_freq_new: Some(0.0),
                ic_pr_burst_freq: Some(0.0),
                ec_pr_freq: Some(0.0),
                ..Default::default()
            },
        ));

        for _ in 0..8 {
            assert!(manager.record_inbound_traffic(address, PacketType::Data, true, 32));
            manager.ifaces[0].outgoing_pr_history.push_back(Instant::now());
        }
        assert!(!manager.should_ingress_limit_path_request(address));
        assert!(!InterfaceManager::should_egress_limit_pr(
            &mut manager.ifaces[0],
            Instant::now(),
        ));
    }

    #[tokio::test]
    async fn egress_control_false_does_not_limit_path_request_broadcasts() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr.new_channel(16).tx_channel;
        let iface = mgr.ifaces[0].address;
        assert!(mgr.set_shared_config(
            iface,
            InterfaceSharedConfig {
                egress_control: Some(false),
                ec_pr_freq: Some(0.1),
                ..Default::default()
            },
        ));

        for _ in 0..=OUTGOING_PR_MIN_LIMIT_SAMPLES {
            let trace = mgr
                .send_recursive_path_request(TxMessage {
                    tx_type: TxMessageType::Broadcast(None),
                    packet: path_request_packet(),
                })
                .await;
            assert_eq!(trace.sent_ifaces, 1);
            assert!(rx.try_recv().is_ok());
        }
    }

    #[tokio::test]
    async fn egress_control_does_not_limit_regular_path_request_broadcasts() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr.new_channel(16).tx_channel;
        let iface = mgr.ifaces[0].address;
        assert!(mgr.set_shared_config(
            iface,
            InterfaceSharedConfig {
                egress_control: Some(true),
                ec_pr_freq: Some(0.1),
                ..Default::default()
            },
        ));

        for _ in 0..=OUTGOING_PR_MIN_LIMIT_SAMPLES {
            let trace = mgr
                .send(TxMessage {
                    tx_type: TxMessageType::Broadcast(None),
                    packet: path_request_packet(),
                })
                .await;
            assert_eq!(trace.sent_ifaces, 1);
            assert!(rx.try_recv().is_ok());
        }
    }

    #[tokio::test]
    async fn recursive_path_request_waits_for_queued_announces_like_python() {
        let mut mgr = InterfaceManager::new(16);
        let mut source_rx = mgr.new_channel(16).tx_channel;
        let mut target_rx = mgr.new_channel(16).tx_channel;
        let source_iface = mgr.ifaces[0].address;
        let queued_announce = announce_packet_with(1, b"queued-paced-announce", 1);
        mgr.ifaces[1].announce_queue.push_back(QueuedAnnounce {
            message: Arc::new(TxMessage {
                tx_type: TxMessageType::Broadcast(None),
                packet: queued_announce,
            }),
            queued_at: Instant::now(),
            emitted: 0,
        });

        let blocked = mgr
            .send_recursive_path_request(TxMessage {
                tx_type: TxMessageType::Broadcast(Some(source_iface)),
                packet: path_request_packet_with_data(),
            })
            .await;
        assert_eq!(blocked.matched_ifaces, 1);
        assert_eq!(blocked.sent_ifaces, 0);
        assert_eq!(blocked.failed_ifaces, 1);
        assert!(source_rx.try_recv().is_err());
        assert!(target_rx.try_recv().is_err());
    }

    #[test]
    fn drop_announce_queues_clears_every_interface_and_reports_count() {
        let mut mgr = InterfaceManager::new(16);
        mgr.new_channel(16);
        mgr.new_channel(16);
        for (index, iface) in mgr.ifaces.iter_mut().enumerate() {
            for emitted in 0..=index {
                iface.announce_queue.push_back(QueuedAnnounce {
                    message: Arc::new(TxMessage {
                        tx_type: TxMessageType::Broadcast(None),
                        packet: announce_packet_with(
                            1,
                            format!("drop-{index}-{emitted}").as_bytes(),
                            emitted as u64,
                        ),
                    }),
                    queued_at: Instant::now(),
                    emitted: emitted as u64,
                });
            }
        }

        assert_eq!(mgr.drop_announce_queues(), 3);
        assert!(mgr.ifaces.iter().all(|iface| iface.announce_queue.is_empty()));
        assert_eq!(mgr.drop_announce_queues(), 0);
    }

    #[test]
    fn prioritize_interfaces_orders_highest_bitrate_first() {
        let mut manager = InterfaceManager::new(4);
        let slow = manager.new_channel(1).address;
        let fast = manager.new_channel(1).address;
        assert!(manager.set_announce_pacing(slow, 1_000, 2));
        assert!(manager.set_announce_pacing(fast, 10_000, 2));
        manager.prioritize_interfaces();
        assert_eq!(manager.ifaces[0].address, fast);
        assert_eq!(manager.ifaces[1].address, slow);
    }

    #[test]
    fn rns_1_5_lowest_interface_bitrate_ignores_stopped_interfaces() {
        let mut manager = InterfaceManager::new(4);
        let slow = manager.new_channel(1);
        let fast = manager.new_channel(1);
        assert!(manager.set_announce_pacing(slow.address, 1_000, 2));
        assert!(manager.set_announce_pacing(fast.address, 10_000, 2));
        slow.stop.cancel();
        assert_eq!(manager.lowest_interface_bitrate(), Some(10_000));
    }

    #[test]
    fn rns_1_5_lowest_interface_bitrate_ignores_offline_interfaces() {
        let mut manager = InterfaceManager::new(4);
        let slow = manager.new_channel(1);
        let fast = manager.new_channel(1);
        assert!(manager.set_announce_pacing(slow.address, 1_000, 2));
        assert!(manager.set_announce_pacing(fast.address, 10_000, 2));
        slow.set_online(false);
        assert_eq!(manager.lowest_interface_bitrate(), Some(10_000));
        fast.set_online(false);
        assert_eq!(manager.lowest_interface_bitrate(), None);
    }

    #[tokio::test]
    async fn rns_1_5_unavailable_weave_carrier_is_not_counted_as_online() {
        let manager = Arc::new(tokio::sync::Mutex::new(InterfaceManager::new(4)));
        let missing_device = std::env::temp_dir().join(format!(
            "lxmf-rs-rns-1-5-missing-weave-{}",
            std::process::id()
        ));
        let weave = crate::iface::weave::WeaveInterface::new(
            missing_device.to_string_lossy(),
            manager.clone(),
        );
        let address = manager.lock().await.spawn(weave, crate::iface::weave::WeaveInterface::spawn);
        assert!(manager.lock().await.set_announce_pacing(address, 1_000, 2));

        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if manager.lock().await.lowest_interface_bitrate().is_none() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("unavailable Weave carrier should transition offline");
        assert!(manager.lock().await.stop_interface(address));
    }

    #[tokio::test]
    async fn recursive_path_request_waits_for_active_announce_cap_like_python() {
        let mut mgr = InterfaceManager::new(16);
        let mut source_rx = mgr.new_channel(16).tx_channel;
        let mut target_rx = mgr.new_channel(16).tx_channel;
        let source_iface = mgr.ifaces[0].address;
        mgr.ifaces[1].announce_allowed_at = Instant::now() + Duration::from_secs(30);

        let blocked = mgr
            .send_recursive_path_request(TxMessage {
                tx_type: TxMessageType::Broadcast(Some(source_iface)),
                packet: path_request_packet_with_data(),
            })
            .await;
        assert_eq!(blocked.matched_ifaces, 1);
        assert_eq!(blocked.sent_ifaces, 0);
        assert_eq!(blocked.failed_ifaces, 1);
        assert!(source_rx.try_recv().is_err());
        assert!(target_rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn recursive_path_request_advances_announce_cap_like_python() {
        let mut mgr = InterfaceManager::new(16);
        let mut source_rx = mgr.new_channel(16).tx_channel;
        let mut target_rx = mgr.new_channel(16).tx_channel;
        let source_iface = mgr.ifaces[0].address;
        mgr.ifaces[1].announce_bitrate_bps = 1;
        mgr.ifaces[1].announce_cap_percent = 1;

        let before = Instant::now();
        let packet = path_request_packet_with_data();
        let sent = mgr
            .send_recursive_path_request(TxMessage {
                tx_type: TxMessageType::Broadcast(Some(source_iface)),
                packet: packet.clone(),
            })
            .await;
        assert_eq!(sent.matched_ifaces, 1);
        assert_eq!(sent.sent_ifaces, 1);
        assert!(source_rx.try_recv().is_err());
        assert_eq!(target_rx.try_recv().expect("recursive request sent").packet, packet);
        assert!(
            mgr.ifaces[1].announce_allowed_at > before + Duration::from_secs(1),
            "a relayed path request spends the announce budget of the iface it leaves on"
        );
        assert!(
            mgr.ifaces[0].announce_allowed_at <= before,
            "the requester's iface sent nothing, so its budget is untouched"
        );
    }

    #[tokio::test]
    async fn recursive_path_request_paces_each_outgoing_iface_like_python() {
        let mut mgr = InterfaceManager::new(16);
        let mut source_rx = mgr.new_channel(16).tx_channel;
        let mut busy_rx = mgr.new_channel(16).tx_channel;
        let mut idle_rx = mgr.new_channel(16).tx_channel;
        let source_iface = mgr.ifaces[0].address;
        // Neither the requester's own budget nor a busy neighbour may hold the
        // request back from an iface that can carry it.
        mgr.ifaces[0].announce_allowed_at = Instant::now() + Duration::from_secs(30);
        mgr.ifaces[1].announce_allowed_at = Instant::now() + Duration::from_secs(30);

        let packet = path_request_packet_with_data();
        let sent = mgr
            .send_recursive_path_request(TxMessage {
                tx_type: TxMessageType::Broadcast(Some(source_iface)),
                packet: packet.clone(),
            })
            .await;

        assert_eq!(sent.matched_ifaces, 2);
        assert_eq!(sent.sent_ifaces, 1);
        assert_eq!(sent.failed_ifaces, 1);
        assert!(source_rx.try_recv().is_err());
        assert!(busy_rx.try_recv().is_err());
        assert_eq!(idle_rx.try_recv().expect("recursive request sent").packet, packet);
    }

    #[tokio::test]
    async fn saturated_broadcast_queue_returns_without_enqueue_timeout() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr.new_channel(1).tx_channel;
        let iface = mgr.ifaces[0].address;
        let first = Packet::default();
        let second = Packet::default();

        let fill =
            mgr.send(TxMessage { tx_type: TxMessageType::Direct(iface), packet: first }).await;
        assert_eq!(fill.sent_ifaces, 1);

        let started = Instant::now();
        let trace = mgr
            .send(TxMessage { tx_type: TxMessageType::Broadcast(None), packet: second })
            .await;

        assert!(
            started.elapsed() < Duration::from_millis(50),
            "broadcast dispatch must not wait for the enqueue timeout on saturated queues"
        );
        assert_eq!(trace.matched_ifaces, 1);
        assert_eq!(trace.sent_ifaces, 0);
        assert_eq!(trace.failed_ifaces, 1);
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn roaming_blocks_remote_announce_without_allowed_next_hop() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr
            .new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Roaming)
            .tx_channel;
        let packet = announce_packet();
        let trace = mgr
            .send_with_announce_policy(
                TxMessage { tx_type: TxMessageType::Broadcast(None), packet: packet.clone() },
                Some(AnnounceBroadcastPolicy {
                    local_destination: false,
                    next_hop_iface_mode: Some(InterfaceMode::Boundary),
                    next_hop_announces_to_internal: None,
                }),
            )
            .await;
        assert_eq!(trace.sent_ifaces, 0);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn roaming_allows_local_announce_broadcasts() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr
            .new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Roaming)
            .tx_channel;
        let packet = announce_packet();
        let trace = mgr
            .send_with_announce_policy(
                TxMessage { tx_type: TxMessageType::Broadcast(None), packet: packet.clone() },
                Some(AnnounceBroadcastPolicy {
                    local_destination: true,
                    next_hop_iface_mode: None,
                    next_hop_announces_to_internal: None,
                }),
            )
            .await;
        assert_eq!(trace.sent_ifaces, 1);
        assert_eq!(rx.try_recv().expect("announce").packet, packet);
    }

    #[tokio::test]
    async fn boundary_blocks_remote_announce_from_roaming_next_hop() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr
            .new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Boundary)
            .tx_channel;
        let packet = announce_packet();
        let trace = mgr
            .send_with_announce_policy(
                TxMessage { tx_type: TxMessageType::Broadcast(None), packet: packet.clone() },
                Some(AnnounceBroadcastPolicy {
                    local_destination: false,
                    next_hop_iface_mode: Some(InterfaceMode::Roaming),
                    next_hop_announces_to_internal: None,
                }),
            )
            .await;
        assert_eq!(trace.sent_ifaces, 0);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn boundary_allows_remote_announce_from_boundary_next_hop() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr
            .new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Boundary)
            .tx_channel;
        let packet = announce_packet();
        let trace = mgr
            .send_with_announce_policy(
                TxMessage { tx_type: TxMessageType::Broadcast(None), packet: packet.clone() },
                Some(AnnounceBroadcastPolicy {
                    local_destination: false,
                    next_hop_iface_mode: Some(InterfaceMode::Boundary),
                    next_hop_announces_to_internal: None,
                }),
            )
            .await;
        assert_eq!(trace.sent_ifaces, 1);
        assert_eq!(rx.try_recv().expect("announce").packet, packet);
    }

    include!("iface_tests_parts/announce_broadcast_policy.rs");

    #[tokio::test]
    async fn remote_announces_are_queued_and_released_by_hop_priority() {
        let mut mgr = InterfaceManager::new(16);
        let mut rx = mgr.new_channel(16).tx_channel;
        mgr.ifaces[0].announce_bitrate_bps = 1;

        let first = announce_packet_with(1, b"first-destination", 1);
        let trace = mgr
            .send_with_announce_policy(
                TxMessage { tx_type: TxMessageType::Broadcast(None), packet: first.clone() },
                Some(AnnounceBroadcastPolicy {
                    local_destination: false,
                    next_hop_iface_mode: Some(InterfaceMode::Full),
                    next_hop_announces_to_internal: None,
                }),
            )
            .await;
        assert_eq!(trace.sent_ifaces, 1);
        assert_eq!(rx.try_recv().expect("first announce").packet, first);

        let farther = announce_packet_with(4, b"farther-destination", 2);
        let nearer = announce_packet_with(2, b"nearer-destination", 3);
        let farther_trace = mgr
            .send_with_announce_policy(
                TxMessage { tx_type: TxMessageType::Broadcast(None), packet: farther },
                Some(AnnounceBroadcastPolicy {
                    local_destination: false,
                    next_hop_iface_mode: Some(InterfaceMode::Full),
                    next_hop_announces_to_internal: None,
                }),
            )
            .await;
        let nearer_trace = mgr
            .send_with_announce_policy(
                TxMessage { tx_type: TxMessageType::Broadcast(None), packet: nearer.clone() },
                Some(AnnounceBroadcastPolicy {
                    local_destination: false,
                    next_hop_iface_mode: Some(InterfaceMode::Full),
                    next_hop_announces_to_internal: None,
                }),
            )
            .await;
        assert_eq!(farther_trace.queued_ifaces, 1);
        assert_eq!(nearer_trace.queued_ifaces, 1);
        assert!(rx.try_recv().is_err());

        mgr.ifaces[0].announce_allowed_at = Instant::now();
        let release = mgr.release_queued_announces().await;
        assert_eq!(release.sent_ifaces, 1);
        assert_eq!(rx.try_recv().expect("released announce").packet, nearer);
    }

    fn announce_packet() -> Packet {
        Packet {
            header: crate::packet::Header {
                packet_type: PacketType::Announce,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn path_request_packet() -> Packet {
        Packet::default()
    }

    fn path_request_packet_with_data() -> Packet {
        Packet {
            data: crate::packet::PacketDataBuffer::new_from_slice(b"path-request"),
            ..Packet::default()
        }
    }

    fn announce_packet_with(hops: u8, seed: &[u8], emitted: u64) -> Packet {
        let mut data = [0u8; 96];
        data[..seed.len()].copy_from_slice(seed);
        let offset = crate::identity::PUBLIC_KEY_LENGTH * 2 + crate::destination::NAME_HASH_LENGTH;
        let emitted_be = emitted.to_be_bytes();
        data[offset + 5..offset + crate::destination::RAND_HASH_LENGTH]
            .copy_from_slice(&emitted_be[3..]);

        Packet {
            header: crate::packet::Header { packet_type: PacketType::Announce, hops, ..Default::default() },
            destination: AddressHash::new_from_hash(&Hash::new_from_slice(seed)),
            data: crate::packet::PacketDataBuffer::new_from_slice(&data),
            ..Default::default()
        }
    }
}
