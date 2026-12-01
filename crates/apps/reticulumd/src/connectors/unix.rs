use std::{
    io,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{ExitStatus, Stdio},
    time::Duration,
};

use http_body_util::{BodyExt, Empty, Limited};
use hyper::{body::Bytes, header, Request, StatusCode};
use hyper_util::rt::TokioIo;
use nix::{
    errno::Errno,
    sys::signal::{kill, Signal},
    unistd::Pid,
};
use rns_transport::iface::pipe::PipeInterface;
use tokio::{
    net::UnixStream,
    process::{Child, Command},
    sync::watch,
    time::{sleep, timeout, Instant},
};

use super::{unavailable, ConnectorDescription, ConnectorState, CONTRACT_VERSION};
use crate::config::ConnectorConfig;

pub(super) const SOCKET_ENV: &str = "FABRIC_CONNECTOR_SOCKET";
const DESCRIBE_PATH: &str = "/api/v1/describe";
const STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
const STARTUP_POLL: Duration = Duration::from_millis(25);
const RESTART_DELAY: Duration = Duration::from_secs(5);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);
const MAX_DESCRIPTION_BYTES: usize = 8192;

#[derive(Debug, thiserror::Error)]
enum ConnectorError {
    #[error("invalid connector command: {0}")]
    Command(String),
    #[error("could not create a private connector socket directory: {0}")]
    SocketDirectory(io::Error),
    #[error("could not start connector: {0}")]
    Spawn(io::Error),
    #[error("could not inspect connector process: {0}")]
    Process(io::Error),
    #[error("connector exited with {0}")]
    Exit(ExitStatus),
    #[error("could not connect to connector socket: {0}")]
    Connect(io::Error),
    #[error("connector describe timed out")]
    DescribeTimeout,
    #[error("connector describe HTTP exchange failed: {0}")]
    Http(#[from] hyper::Error),
    #[error("connector describe returned HTTP {0}")]
    HttpStatus(StatusCode),
    #[error("connector describe response body is invalid: {0}")]
    Body(Box<dyn std::error::Error + Send + Sync>),
    #[error("connector describe returned invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("connector contract version {0} is incompatible. Expected {CONTRACT_VERSION}.")]
    Version(u32),
    #[error("connector described type {actual:?}. Configured type is {expected:?}.")]
    Kind { actual: String, expected: String },
}

pub(super) async fn supervise(
    config: ConnectorConfig,
    state: watch::Sender<ConnectorState>,
    mut stop: watch::Receiver<bool>,
) {
    let argv = match PipeInterface::parse_command(&config.command) {
        Ok(argv) => argv,
        Err(error) => {
            unavailable(&state, &config, ConnectorError::Command(error));
            return;
        }
    };
    let directory = match tempfile::Builder::new()
        .prefix("fabric-connector-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
    {
        Ok(directory) => directory,
        Err(error) => {
            unavailable(&state, &config, ConnectorError::SocketDirectory(error));
            return;
        }
    };
    while !*stop.borrow() {
        let socket = directory.path().join("c.sock");
        let mut child = match spawn(&argv, &socket) {
            Ok(child) => child,
            Err(error) => {
                unavailable(&state, &config, error);
                return;
            }
        };

        let description = tokio::select! {
            biased;
            _ = stop.changed() => {
                terminate(&mut child, &config.name).await;
                return;
            }
            result = describe_child(&socket, &mut child, &config.kind) => result,
        };
        match description {
            Ok(description) => {
                log::info!("[connector] {} ({}) is available", config.name, config.kind);
                state.send_replace(ConnectorState::Available { description });
            }
            Err(error) => {
                unavailable(&state, &config, &error);
                terminate(&mut child, &config.name).await;
                return;
            }
        }

        tokio::select! {
            biased;
            _ = stop.changed() => {
                terminate(&mut child, &config.name).await;
                return;
            }
            result = child.wait() => {
                let error = match result {
                    Ok(status) => ConnectorError::Exit(status),
                    Err(error) => ConnectorError::Process(error),
                };
                unavailable(&state, &config, error);
            }
        }
        if let Err(error) = remove_socket(&socket) {
            unavailable(&state, &config, error);
            return;
        }
        tokio::select! {
            _ = stop.changed() => return,
            _ = sleep(RESTART_DELAY) => (),
        }
    }
}

fn spawn(argv: &[String], socket: &Path) -> Result<Child, ConnectorError> {
    let Some((executable, args)) = argv.split_first() else {
        return Err(ConnectorError::Command("a command is required".to_owned()));
    };
    Command::new(executable)
        .args(args)
        .env(SOCKET_ENV, socket)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(ConnectorError::Spawn)
}

async fn describe_child(
    socket: &Path,
    child: &mut Child,
    expected_kind: &str,
) -> Result<ConnectorDescription, ConnectorError> {
    timeout(STARTUP_TIMEOUT, async {
        let description = loop {
            let child_status = child.try_wait().map_err(ConnectorError::Process)?;
            if let Some(status) = child_status {
                return Err(ConnectorError::Exit(status));
            }
            match describe(socket).await {
                Err(ConnectorError::Connect(error))
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    ) =>
                {
                    sleep(STARTUP_POLL).await;
                }
                result => break result?,
            }
        };
        if description.contract_version != CONTRACT_VERSION {
            return Err(ConnectorError::Version(description.contract_version));
        }
        if description.kind != expected_kind {
            return Err(ConnectorError::Kind {
                actual: description.kind,
                expected: expected_kind.to_owned(),
            });
        }
        Ok(description)
    })
    .await
    .map_err(|_| ConnectorError::DescribeTimeout)?
}

async fn describe(socket: &Path) -> Result<ConnectorDescription, ConnectorError> {
    let stream = UnixStream::connect(socket).await.map_err(ConnectorError::Connect)?;
    let (mut sender, connection) =
        hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    let mut request = Request::new(Empty::<Bytes>::new());
    *request.uri_mut() = hyper::Uri::from_static(DESCRIBE_PATH);
    request.headers_mut().insert(header::HOST, header::HeaderValue::from_static("connector"));
    request.headers_mut().insert(header::CONNECTION, header::HeaderValue::from_static("close"));

    let exchange = async move {
        let response = sender.send_request(request).await?;
        if response.status() != StatusCode::OK {
            return Err(ConnectorError::HttpStatus(response.status()));
        }
        let body = Limited::new(response.into_body(), MAX_DESCRIPTION_BYTES)
            .collect()
            .await
            .map_err(ConnectorError::Body)?
            .to_bytes();
        Ok(serde_json::from_slice(&body)?)
    };
    tokio::pin!(exchange);
    tokio::pin!(connection);
    tokio::select! {
        biased;
        result = &mut exchange => result,
        connected = &mut connection => {
            connected?;
            exchange.await
        }
    }
}

fn remove_socket(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

async fn terminate(child: &mut Child, name: &str) {
    let deadline = Instant::now() + SHUTDOWN_GRACE;
    if let Some(pid) = child.id().and_then(|id| i32::try_from(id).ok()).map(Pid::from_raw) {
        if let Err(error) = kill(pid, Signal::SIGTERM) {
            if error != Errno::ESRCH {
                log::warn!("[connector] could not signal {name}: {error}");
            }
        }
    }
    match tokio::time::timeout_at(deadline, child.wait()).await {
        Ok(Ok(_)) => return,
        Ok(Err(error)) => log::warn!("[connector] could not reap {name}: {error}"),
        Err(_) => log::warn!("[connector] {name} did not exit within the shutdown grace period"),
    }
    if let Err(error) = child.kill().await {
        log::error!("[connector] could not terminate {name}: {error}");
    }
}
