//! Tunnel synthesis against Python RNS (#822). A Python TCP client
//! synthesizes a tunnel on connect. RNS 1.6.x sends the extended form and
//! expects one extended answer; older versions send and accept only the
//! legacy form.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use rand_core::OsRng;
use rns_core::identity::PrivateIdentity;
use rns_transport::identity_bridge::to_transport_private_identity;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{Transport, TransportConfig};

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
}

fn reticulum_py_repo() -> PathBuf {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let path = std::env::var("RETICULUM_PY_REPO")
        .map(PathBuf::from)
        .unwrap_or_else(|_| repo_root.join("../reticulum"));
    if path.is_absolute() {
        path
    } else {
        repo_root.join(path)
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires pinned local Python Reticulum checkout"]
async fn python_tcp_client_tunnel_synthesis_forms_a_tunnel() {
    let port = free_port();
    let identity = to_transport_private_identity(&PrivateIdentity::new_from_rand(OsRng));
    let mut config = TransportConfig::new("tunnel-synthesis", &identity, true);
    config.set_transport_enabled(true);
    let transport = Transport::new(config);
    let manager = transport.iface_manager();
    let server = TcpServer::new(format!("127.0.0.1:{port}"), manager.clone());
    manager.lock().await.spawn(server, TcpServer::spawn);
    tokio::time::sleep(Duration::from_millis(300)).await;

    let temp = tempfile::tempdir().unwrap();
    std::fs::write(
        temp.path().join("config"),
        format!(
            "[reticulum]\n  enable_transport = no\n  share_instance = no\n\n\
             [logging]\n  loglevel = 2\n\n[interfaces]\n  [[TCP Client Interface]]\n\
             \x20   type = TCPClientInterface\n    enabled = yes\n\
             \x20   target_host = 127.0.0.1\n    target_port = {port}\n"
        ),
    )
    .unwrap();
    let helper =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/python_tunnel_client.py");
    let python = std::env::var("LXMF_PYTHON_BIN").unwrap_or_else(|_| "python3".into());
    let output = tokio::task::spawn_blocking(move || {
        Command::new(python)
            .arg("-u")
            .arg(helper)
            .arg(temp.path())
            .arg("10")
            .env("PYTHONPATH", reticulum_py_repo())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("run Python tunnel client")
    })
    .await
    .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Python client failed: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_str(stdout.lines().last().expect("report line")).expect("JSON report");

    assert_eq!(
        transport.tunnel_count().await,
        1,
        "Rust did not record the Python tunnel: {report}"
    );
    let remote = futures_remote(&transport).await;
    if report["extended"] == true {
        // RNS 1.6.x: Rust parsed the extended synthesis and answered once.
        let remote = remote.expect("Rust kept the Python transport's extension");
        assert_eq!(remote.implementation, "RNS");
        assert!(remote.version.first().is_some_and(|major| *major >= 1));
        assert_eq!(report["remote_impl"], "LXMF-rs", "Python did not accept the answer: {report}");
        assert_eq!(report["remote_is_tn"], true);
        assert_eq!(report["remote_dst_cost"], 23.5);
        assert_eq!(report["remote_pr_cost"].as_f64().map(|c| (c * 256.0).round()), Some(4045.0));
    } else {
        assert!(remote.is_none(), "legacy peers send no extension");
    }
}

async fn futures_remote(
    transport: &Transport,
) -> Option<rns_transport::transport::tunnel_synthesis::RemoteTransportInfo> {
    for snapshot in transport.interface_traffic_snapshots().await {
        if let Some(info) = transport.remote_transport_info(&snapshot.address).await {
            return Some(info);
        }
    }
    None
}
