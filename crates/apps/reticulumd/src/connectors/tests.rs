use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{fs::PermissionsExt, net::UnixListener},
    path::{Path, PathBuf},
    time::Duration,
};

use nix::{errno::Errno, sys::signal, unistd::Pid};
use tokio::time::{sleep, timeout};

use super::{ConnectorDescription, ConnectorHost, ConnectorState};
use crate::config::{ConnectorConfig, DaemonConfig};

const NAME: &str = "fixture";
const KIND: &str = "gotenna";

#[tokio::test]
async fn no_entries_start_no_connector() {
    let config = DaemonConfig::from_toml("").expect("default daemon configuration");
    let host = ConnectorHost::start(&config.connectors);
    assert!(host.entries.is_empty());
    assert!(host.workers.is_empty());
    host.shutdown().await;
}

#[tokio::test]
async fn disabled_entries_start_no_connector() {
    let fixture = Fixture::new();
    let mut config = fixture.config(1);
    config.enabled = false;
    let host = ConnectorHost::start(&[config]);
    assert!(host.entries.is_empty());
    assert!(host.workers.is_empty());
    host.shutdown().await;
    assert!(!fixture.report.exists());
}

#[tokio::test]
async fn missing_executable_is_unavailable() {
    let fixture = Fixture::new();
    let mut config = fixture.config(1);
    config.command = format!("'{}/missing'", fixture.root.path().display());
    let host = ConnectorHost::start(&[config]);
    assert_unavailable(
        wait_until(&host, |state| !matches!(state, ConnectorState::Starting)).await,
        "could not start connector",
    );
    host.shutdown().await;
}

#[tokio::test]
async fn a_fixture_reports_its_capabilities_through_the_private_socket() {
    let fixture = Fixture::new();
    let config = fixture.config(1);
    let host = ConnectorHost::start(&[config]);

    let state = wait_until(&host, |state| !matches!(state, ConnectorState::Starting)).await;
    let ConnectorState::Available { description, .. } = state else {
        panic!("fixture did not become available: {state:?}");
    };
    assert_eq!(
        description,
        ConnectorDescription {
            contract_version: 1,
            kind: KIND.to_owned(),
            capabilities: vec!["discovery".to_owned()],
        }
    );
    let (_, socket) = fixture.report();
    let mode = fs::metadata(socket.parent().expect("socket directory"))
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    host.shutdown().await;
}

#[tokio::test]
async fn wrong_contract_version_is_unavailable() {
    let fixture = Fixture::new();
    let host = ConnectorHost::start(&[fixture.config(2)]);
    assert_unavailable(
        wait_until(&host, |state| !matches!(state, ConnectorState::Starting)).await,
        "contract version 2 is incompatible",
    );
    host.shutdown().await;
    assert_eq!(signal::kill(fixture.report().0, None), Err(Errno::ESRCH));
}

#[tokio::test]
async fn a_crashed_connector_is_unavailable() {
    let fixture = Fixture::new();
    let host = ConnectorHost::start(&[fixture.config(1)]);
    assert_available(&host).await;
    let pid = fixture.report().0;
    signal::kill(pid, signal::Signal::SIGKILL).expect("crash fixture");
    assert_unavailable(
        wait_until(&host, |state| matches!(state, ConnectorState::Unavailable { .. })).await,
        "connector exited",
    );
    host.shutdown().await;
    assert_eq!(signal::kill(pid, None), Err(Errno::ESRCH));
}

#[tokio::test]
async fn daemon_shutdown_reaps_the_connector_and_removes_its_socket() {
    let fixture = Fixture::new();
    let host = ConnectorHost::start(&[fixture.config(1)]);
    assert_available(&host).await;
    let (pid, socket) = fixture.report();
    host.shutdown().await;
    assert_eq!(signal::kill(pid, None), Err(Errno::ESRCH));
    assert!(!socket.parent().expect("connector socket directory").exists());
}

#[tokio::test]
async fn meshchat_api_forwards_json_through_the_fixture_and_reports_unavailable() {
    use axum::{
        body::{to_bytes, Body},
        http::{Request, StatusCode},
        Router,
    };
    use serde_json::{json, Value};
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn call(
        router: &Router,
        method: &str,
        suffix: &str,
        body: &'static str,
    ) -> (StatusCode, Value) {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(format!("/api/fabric/v1/connectors{suffix}"))
                    .header("host", "127.0.0.1")
                    .body(Body::from(body))
                    .expect("HTTP request"),
            )
            .await
            .expect("router");
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 8192).await.expect("response body");
        (status, serde_json::from_slice(&bytes).expect("JSON response"))
    }

    let fixture = Fixture::new();
    let host = ConnectorHost::start(&[fixture.config(1)]);
    assert_available(&host).await;
    let router = meshchat_api::router_with_connectors(
        Arc::new(rns_rpc::RpcDaemon::test_instance()),
        None,
        Some(Arc::new(host.access())),
    );
    assert_eq!(
        call(&router, "GET", "", "").await,
        (
            StatusCode::OK,
            json!([{
                "name": NAME, "state": "available", "type": KIND,
                "capabilities": ["discovery"], "contract_version": 1,
            }])
        )
    );
    assert_eq!(
        call(&router, "GET", "/fixture/state", "").await,
        (StatusCode::OK, json!({"source": "socket fixture"}))
    );
    assert_eq!(
        call(&router, "POST", "/fixture/discovery?scope=fixture", r#"{"timeoutSeconds":4}"#).await,
        (StatusCode::ACCEPTED, json!({"timeoutSeconds":4}))
    );
    let (status, _) = call(&router, "GET", "/unknown/state", "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    signal::kill(fixture.report().0, signal::Signal::SIGKILL).expect("crash fixture");
    wait_until(&host, |state| matches!(state, ConnectorState::Unavailable { .. })).await;
    let (status, unavailable) = call(&router, "GET", "/fixture/state", "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let message = unavailable["message"].as_str().expect("unavailable error");
    assert!(message.contains("Connector fixture is unavailable"), "{message}");
    let (_, list) = call(&router, "GET", "", "").await;
    assert_eq!(list[0]["state"], "unavailable");
    assert_eq!(list[0]["capabilities"], json!([]));
    host.shutdown().await;
}

#[tokio::test]
async fn a_connector_that_exits_during_startup_is_restarted() {
    let fixture = Fixture::new();
    let mut config = fixture.config(1);
    let marker = fixture.root.path().join("first-start");
    config.command =
        format!("env CONNECTOR_FIXTURE_FAIL_FIRST='{}' {}", marker.display(), config.command);
    let host = ConnectorHost::start(&[config]);
    assert_unavailable(
        wait_until(&host, |state| !matches!(state, ConnectorState::Starting)).await,
        "connector exited",
    );
    assert!(marker.exists(), "the first launch should have exited before describing itself");
    let state = wait_until_within(&host, Duration::from_secs(15), |state| {
        matches!(state, ConnectorState::Available { .. })
    })
    .await;
    assert!(matches!(state, ConnectorState::Available { .. }), "{state:?}");
    let pid = fixture.report().0;
    host.shutdown().await;
    assert_eq!(signal::kill(pid, None), Err(Errno::ESRCH));
}

async fn assert_available(host: &ConnectorHost) {
    let state = wait_until(host, |state| !matches!(state, ConnectorState::Starting)).await;
    assert!(matches!(state, ConnectorState::Available { .. }), "{state:?}");
}

fn assert_unavailable(state: ConnectorState, expected: &str) {
    let ConnectorState::Unavailable { reason } = state else {
        panic!("expected an unavailable connector, got {state:?}");
    };
    assert!(reason.contains(expected), "{reason}");
}

async fn wait_until(
    host: &ConnectorHost,
    ready: impl Fn(&ConnectorState) -> bool,
) -> ConnectorState {
    wait_until_within(host, Duration::from_secs(8), ready).await
}

async fn wait_until_within(
    host: &ConnectorHost,
    deadline: Duration,
    ready: impl Fn(&ConnectorState) -> bool,
) -> ConnectorState {
    timeout(deadline, async {
        loop {
            let state = host.state(NAME).expect("enabled connector");
            if ready(&state) {
                return state;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("connector state did not change before the deadline")
}

struct Fixture {
    root: tempfile::TempDir,
    report: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("fixture directory");
        let report = root.path().join("fixture");
        Self { root, report }
    }

    fn config(&self, contract_version: u32) -> ConnectorConfig {
        let executable = std::env::current_exe().expect("test executable");
        let command = format!(
            "env CONNECTOR_FIXTURE_REPORT='{}' CONNECTOR_FIXTURE_VERSION={contract_version} '{}' --exact connectors::tests::fixture_executable",
            self.report.display(),
            executable.display()
        );
        let input = format!(
            "connectors = [{{ type = \"{KIND}\", name = \"{NAME}\", enabled = true, command = {} }}]",
            serde_json::to_string(&command).expect("TOML command")
        );
        DaemonConfig::from_toml(&input)
            .expect("fixture configuration")
            .connectors
            .pop()
            .expect("parsed connector")
    }

    fn report(&self) -> (Pid, PathBuf) {
        let report = fs::read_to_string(&self.report).expect("fixture report");
        let (pid, socket) = report.split_once('\n').expect("fixture PID and socket path");
        (Pid::from_raw(pid.parse().expect("fixture PID")), Path::new(socket).to_path_buf())
    }
}

#[test]
fn fixture_executable() {
    let Some(report) = std::env::var_os("CONNECTOR_FIXTURE_REPORT") else {
        return;
    };
    let socket = PathBuf::from(
        std::env::var_os(super::unix::SOCKET_ENV).expect("socket argument from the host"),
    );
    let version = std::env::var("CONNECTOR_FIXTURE_VERSION")
        .expect("fixture version")
        .parse::<u32>()
        .expect("integer fixture version");
    if let Some(marker) = std::env::var_os("CONNECTOR_FIXTURE_FAIL_FIRST") {
        if !Path::new(&marker).exists() {
            fs::write(&marker, b"").expect("write first-start marker");
            std::process::exit(1);
        }
    }
    let listener = UnixListener::bind(&socket).expect("fixture Unix listener");
    fs::write(report, format!("{}\n{}", std::process::id(), socket.display()))
        .expect("write fixture report");
    for incoming in listener.incoming() {
        let mut stream = incoming.expect("accept fixture request");
        let mut request = BufReader::new(&stream);
        let mut line = String::new();
        request.read_line(&mut line).expect("read request line");
        let target = line.trim_end().to_owned();
        let mut length = 0;
        loop {
            line.clear();
            let read = request.read_line(&mut line).expect("fixture headers");
            assert!(read > 0);
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().expect("fixture request length");
                }
            }
        }
        let mut body = vec![0; length];
        request.read_exact(&mut body).expect("read fixture body");
        let (status, body) = match target.as_str() {
            "GET /api/v1/describe HTTP/1.1" => (
                "200 OK",
                serde_json::json!({
                    "contract_version": version,
                    "type": KIND,
                    "capabilities": ["discovery"]
                })
                .to_string(),
            ),
            "GET /api/v1/state HTTP/1.1" => ("200 OK", r#"{"source":"socket fixture"}"#.to_owned()),
            "POST /api/v1/discovery?scope=fixture HTTP/1.1" => {
                ("202 Accepted", String::from_utf8(body).expect("fixture JSON"))
            }
            _ => panic!("unexpected fixture route {target}"),
        };
        write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("write fixture response");
    }
}
