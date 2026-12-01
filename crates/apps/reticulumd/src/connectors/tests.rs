use std::{
    fs,
    io::{BufRead, BufReader, Write},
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

    assert_eq!(
        wait_until(&host, |state| !matches!(state, ConnectorState::Starting)).await,
        ConnectorState::Available {
            description: ConnectorDescription {
                contract_version: 1,
                kind: KIND.to_owned(),
                capabilities: vec!["discovery".to_owned()],
            }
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
    timeout(Duration::from_secs(8), async {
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
    let listener = UnixListener::bind(&socket).expect("fixture Unix listener");
    fs::write(report, format!("{}\n{}", std::process::id(), socket.display()))
        .expect("write fixture report");
    for incoming in listener.incoming() {
        let mut stream = incoming.expect("accept fixture request");
        let mut request = BufReader::new(&stream);
        let mut line = String::new();
        request.read_line(&mut line).expect("read request line");
        assert_eq!(line, "GET /api/v1/describe HTTP/1.1\r\n");
        loop {
            line.clear();
            let read = request.read_line(&mut line).expect("fixture headers");
            assert!(read > 0);
            if line == "\r\n" {
                break;
            }
        }
        let body = serde_json::json!({
            "contract_version": version,
            "type": KIND,
            "capabilities": ["discovery"]
        });
        let body = body.to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("write description");
    }
}
