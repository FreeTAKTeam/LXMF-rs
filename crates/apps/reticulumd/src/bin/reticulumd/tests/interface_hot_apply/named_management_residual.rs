//! Issue #649 residual lifecycle checks for RNS 1.5.5 named interface
//! management: repeated detach, unknown and badly configured names,
//! reconnection after detach, unrelated interfaces, and reload publishing the
//! new inherited policy to children accepted afterwards.
use super::super::named_management as management;
use super::super::ManagedInterfaceKey;
use super::*;
use rns_transport::hash::AddressHash;

fn available_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("reserve port");
    listener.local_addr().expect("local address").port()
}

async fn manage(
    bridge: &InterfaceHotApplyBridge,
    operation: &'static str,
    name: &'static str,
) -> io::Result<serde_json::Value> {
    let bridge = bridge.clone();
    tokio::task::spawn_blocking(move || bridge.manage_named_interface(operation, name))
        .await
        .expect("management task")
}

async fn interface_count(manager: &Arc<tokio::sync::Mutex<InterfaceManager>>) -> usize {
    manager.lock().await.interface_hashes().len()
}

async fn wait_for_count(manager: &Arc<tokio::sync::Mutex<InterfaceManager>>, expected: usize) {
    timeout(Duration::from_secs(2), async {
        while interface_count(manager).await != expected {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("expected {expected} registered interfaces"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn named_management_repeated_detach_unknown_names_and_reattach_leave_bystander_running() {
    let daemon = Arc::new(RpcDaemon::test_instance());
    let manager = Arc::new(tokio::sync::Mutex::new(InterfaceManager::new(8)));
    let temp = tempfile::tempdir().expect("temporary config directory");
    let config_path = temp.path().join("reticulum.toml");
    let (named_port, bystander_port) = (available_port(), available_port());
    let configured = format!(
        "interfaces = [\n  {{ type = \"tcp_server\", enabled = false, name = \"named-listener\", host = \"127.0.0.1\", port = {named_port} }},\n  {{ type = \"tcp_server\", enabled = false, name = \"bystander\", host = \"127.0.0.1\", port = {bystander_port} }}\n]\n"
    );
    std::fs::write(&config_path, &configured).expect("write config");
    let mut named = tcp_server_record("named-listener", "127.0.0.1", named_port);
    let mut bystander = tcp_server_record("bystander", "127.0.0.1", bystander_port);
    named.enabled = false;
    bystander.enabled = false;
    daemon.replace_interfaces(vec![named, bystander]);
    let bridge = InterfaceHotApplyBridge::spawn_with_daemon(
        manager.clone(),
        Vec::new(),
        Arc::downgrade(&daemon),
    )
    .with_management_config(Some(config_path.clone()), true);

    manage(&bridge, "attach", "bystander").await.expect("bystander attach");
    manage(&bridge, "attach", "named-listener").await.expect("named attach");
    let bystander_peer =
        TcpStream::connect(("127.0.0.1", bystander_port)).await.expect("bystander peer");
    let named_peer = TcpStream::connect(("127.0.0.1", named_port)).await.expect("named peer");
    wait_for_count(&manager, 4).await;

    let detached = manage(&bridge, "detach", "named-listener").await.expect("first detach");
    assert_eq!(detached["state"], "detached");
    wait_for_count(&manager, 2).await;
    assert!(TcpStream::connect(("127.0.0.1", named_port)).await.is_err(), "listener closed");
    let repeated = manage(&bridge, "detach", "named-listener").await.expect_err("second detach");
    assert_eq!(repeated.kind(), io::ErrorKind::NotFound, "{repeated}");
    let reload = manage(&bridge, "reload", "named-listener").await.expect_err("reload detached");
    assert_eq!(reload.kind(), io::ErrorKind::NotFound, "{reload}");
    for operation in ["attach", "reload", "detach"] {
        let unknown = manage(&bridge, operation, "ghost").await.expect_err("unknown name");
        assert_eq!(unknown.kind(), io::ErrorKind::NotFound, "{operation}: {unknown}");
    }
    assert_eq!(interface_count(&manager).await, 2, "failures start and stop nothing");

    std::fs::write(&config_path, "interfaces = [ not toml").expect("break config");
    let broken = manage(&bridge, "attach", "named-listener").await.expect_err("bad config");
    assert_ne!(broken.kind(), io::ErrorKind::NotFound, "{broken}");
    assert!(TcpStream::connect(("127.0.0.1", named_port)).await.is_err(), "nothing started");
    assert_eq!(interface_count(&manager).await, 2);

    // The bystander and its accepted child kept running through all of it.
    let second_bystander_peer =
        TcpStream::connect(("127.0.0.1", bystander_port)).await.expect("bystander still listens");
    wait_for_count(&manager, 3).await;

    std::fs::write(&config_path, &configured).expect("restore config");
    let reattached = manage(&bridge, "attach", "named-listener").await.expect("reattach");
    assert_eq!(reattached["state"], "active");
    let reconnected = TcpStream::connect(("127.0.0.1", named_port)).await.expect("reconnect");
    wait_for_count(&manager, 5).await;
    let records = daemon.interface_records();
    assert!(records.iter().all(|record| record.enabled), "both records active again");
    drop((bystander_peer, named_peer, second_bystander_peer, reconnected));
}

fn child_of(manager: &InterfaceManager, root: AddressHash) -> AddressHash {
    manager.interface_hashes().into_iter().find(|address| *address != root).expect("accepted child")
}

#[tokio::test(flavor = "current_thread")]
async fn named_management_reload_publishes_new_inherited_policy_to_accepted_children() {
    let daemon = Arc::new(RpcDaemon::test_instance());
    let weak = Arc::downgrade(&daemon);
    let manager = Arc::new(tokio::sync::Mutex::new(InterfaceManager::new(8)));
    let refreshes = runtime_refreshes();
    let mut managed = HashMap::new();
    let port = available_port();
    daemon.replace_interfaces(vec![]);
    let context = || NativeInterfaceContext {
        iface_manager: &manager,
        transport: None,
        reconnect_events: None,
    };
    let mut first = tcp_server_record("spawner", "127.0.0.1", port);
    first.settings = Some(json!({ "interface_mode": "full", "announce_cap": 5 }));
    management::apply(
        context(),
        &mut managed,
        management::NamedInterfaceAction::new("attach", "spawner", Some(first)),
        &refreshes,
        Some(&weak),
    )
    .await
    .expect("attach");
    let first_peer = TcpStream::connect(("127.0.0.1", port)).await.expect("first peer");
    wait_for_count(&manager, 2).await;
    let root = |managed: &HashMap<ManagedInterfaceKey, ManagedHotApplyInterface>| {
        managed
            .get(&super::super::configured_key("spawner"))
            .and_then(|active| active.native.as_ref())
            .expect("active root")
            .address
    };
    {
        let manager = manager.lock().await;
        let child = child_of(&manager, root(&managed));
        assert_eq!(manager.mode(&child), Some(InterfaceMode::Full));
        assert_eq!(manager.shared_config(&child).and_then(|c| c.recursive_prs), None);
        assert_eq!(manager.unknown_path_search(&child), None);
    }

    let mut second = tcp_server_record("spawner", "127.0.0.1", port);
    second.settings = Some(json!({
        "interface_mode": "boundary", "bitrate": 1200, "announce_cap": 1,
        "recursive_prs": true, "announces_from_internal": false, "announces_to_internal": true,
        "destination_cost": 8.5, "pr_cost": 4.0
    }));
    management::apply(
        context(),
        &mut managed,
        management::NamedInterfaceAction::new("reload", "spawner", Some(second)),
        &refreshes,
        Some(&weak),
    )
    .await
    .expect("reload");
    wait_for_count(&manager, 1).await;
    let second_peer = TcpStream::connect(("127.0.0.1", port)).await.expect("second peer");
    wait_for_count(&manager, 2).await;
    let manager_guard = manager.lock().await;
    let reloaded_root = root(&managed);
    let child = child_of(&manager_guard, reloaded_root);
    for address in [reloaded_root, child] {
        assert_eq!(manager_guard.mode(&address), Some(InterfaceMode::Boundary));
        assert_eq!(manager_guard.announce_pacing(&address), Some((1_200, 1)));
        let shared = manager_guard.shared_config(&address).expect("registered");
        assert_eq!(shared.recursive_prs, Some(true));
        assert_eq!(shared.announces_from_internal, Some(false));
        assert_eq!(shared.announces_to_internal, Some(true));
        let cost = |value| rns_core::stamp::StampCost::from_cost(value).ok();
        assert_eq!((shared.destination_cost, shared.pr_cost), (cost(8.5), cost(4.0)));
        assert_eq!(
            manager_guard.unknown_path_search(&address),
            Some(rns_transport::iface::UnknownPathSearch::AllInterfaces),
            "recursive_prs precedes the boundary-only filter"
        );
    }
    drop(manager_guard);
    management::apply(
        context(),
        &mut managed,
        management::NamedInterfaceAction::new("detach", "spawner", None),
        &refreshes,
        Some(&weak),
    )
    .await
    .expect("detach");
    assert_eq!(interface_count(&manager).await, 0, "root and accepted child stopped");
    drop((first_peer, second_peer));
}

/// RNS 1.5.5 stops a detached TCP client's reconnect loop
/// (`while not self.online and not self.detached`). A managed client that is
/// detached while reconnecting must not dial its endpoint again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn named_management_detached_reconnecting_client_never_dials_again() {
    let daemon = Arc::new(RpcDaemon::test_instance());
    let weak = Arc::downgrade(&daemon);
    let manager = Arc::new(tokio::sync::Mutex::new(InterfaceManager::new(8)));
    let refreshes = runtime_refreshes();
    let mut managed = HashMap::new();
    let port = available_port();
    daemon.replace_interfaces(vec![]);
    let attached = management::apply(
        NativeInterfaceContext { iface_manager: &manager, transport: None, reconnect_events: None },
        &mut managed,
        management::NamedInterfaceAction::new(
            "attach",
            "uplink",
            Some(tcp_record("uplink", "127.0.0.1", port)),
        ),
        &refreshes,
        Some(&weak),
    )
    .await
    .expect("a reconnecting client is a started worker");
    assert_eq!(attached["state"], "active");
    management::apply(
        NativeInterfaceContext { iface_manager: &manager, transport: None, reconnect_events: None },
        &mut managed,
        management::NamedInterfaceAction::new("detach", "uplink", None),
        &refreshes,
        Some(&weak),
    )
    .await
    .expect("detach joins the reconnect worker");
    assert_eq!(interface_count(&manager).await, 0);

    let listener = TcpListener::bind(("127.0.0.1", port)).await.expect("endpoint comes back");
    // The client's retry sleep is five seconds; a surviving loop would dial here.
    assert!(
        timeout(Duration::from_secs(6), listener.accept()).await.is_err(),
        "detached client reconnected"
    );
}
