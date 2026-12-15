use std::{
    io,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{ExitStatus, Stdio},
    time::Duration,
};

use http_body_util::{BodyExt, Full, Limited};
use hyper::{body::Bytes, header, Request, StatusCode};
use hyper_util::rt::TokioIo;
use meshchat_api::connectors::{ConnectorReply, ConnectorRequest, ConnectorRequestError};
use nix::{
    errno::Errno,
    sys::signal::{kill, Signal},
    unistd::Pid,
};
use rns_transport::iface::pipe::PipeInterface;
use serde_json::Value;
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
const MAX_REPLY_BYTES: usize = 8 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(90);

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
    #[error("connector HTTP exchange failed: {0}")]
    Http(#[from] hyper::Error),
    #[error("connector describe returned HTTP {0}")]
    HttpStatus(StatusCode),
    #[error("connector response body is invalid: {0}")]
    Body(Box<dyn std::error::Error + Send + Sync>),
    #[error("connector response must be application/json")]
    ContentType,
    #[error("connector returned invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("connector contract version {0} is incompatible. Expected {CONTRACT_VERSION}.")]
    Version(u32),
    #[error("connector described type {actual:?}. Configured type is {expected:?}.")]
    Kind { actual: String, expected: String },
}

impl ConnectorError {
    /// A startup failure that a later launch can recover from. Contract and
    /// configuration failures are permanent and end supervision.
    fn is_transient(&self) -> bool {
        match self {
            Self::Exit(_)
            | Self::Process(_)
            | Self::Connect(_)
            | Self::DescribeTimeout
            | Self::Http(_)
            | Self::Body(_) => true,
            Self::Command(_)
            | Self::SocketDirectory(_)
            | Self::Spawn(_)
            | Self::HttpStatus(_)
            | Self::ContentType
            | Self::Json(_)
            | Self::Version(_)
            | Self::Kind { .. } => false,
        }
    }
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
    while !*stop.borrow() {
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
                state.send_replace(ConnectorState::Available { description, socket });
            }
            Err(error) => {
                unavailable(&state, &config, &error);
                terminate(&mut child, &config.name).await;
                if !error.is_transient() {
                    return;
                }
                drop(directory);
                if !wait_before_restart(&mut stop).await {
                    return;
                }
                continue;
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
        drop(directory);
        if !wait_before_restart(&mut stop).await {
            return;
        }
    }
}

/// Waits out the restart delay. Returns `false` when the host asked the supervisor to stop.
async fn wait_before_restart(stop: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        _ = stop.changed() => false,
        _ = sleep(RESTART_DELAY) => true,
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
    let mut request = Request::new(Full::new(Bytes::new()));
    *request.uri_mut() = hyper::Uri::from_static(DESCRIBE_PATH);
    let (status, body) = exchange(socket, request, MAX_DESCRIPTION_BYTES).await?;
    if status != StatusCode::OK {
        return Err(ConnectorError::HttpStatus(status));
    }
    Ok(serde_json::from_slice(&body)?)
}

pub(super) async fn forward(socket: &Path, request: ConnectorRequest) -> ConnectorReply {
    let body = request.body.as_ref().map(Value::to_string).unwrap_or_default();
    let mut message = Request::new(Full::new(Bytes::from(body)));
    *message.method_mut() = request.method;
    *message.uri_mut() = request.path.into();
    if request.body.is_some() {
        message
            .headers_mut()
            .insert(header::CONTENT_TYPE, header::HeaderValue::from_static("application/json"));
    }

    let (status, body) =
        match timeout(REQUEST_TIMEOUT, exchange(socket, message, MAX_REPLY_BYTES)).await {
            Err(_) => {
                return Err(ConnectorRequestError::Unavailable(
                    "Connector request timed out.".to_owned(),
                ))
            }
            Ok(Err(error @ (ConnectorError::Connect(_) | ConnectorError::Http(_)))) => {
                return Err(ConnectorRequestError::Unavailable(error.to_string()));
            }
            Ok(Err(error)) => return Err(ConnectorRequestError::InvalidReply(error.to_string())),
            Ok(Ok(reply)) => reply,
        };
    let body = serde_json::from_slice(&body)
        .map_err(|error| ConnectorRequestError::InvalidReply(error.to_string()))?;
    Ok((status, body))
}

async fn exchange(
    socket: &Path,
    mut request: Request<Full<Bytes>>,
    max_body: usize,
) -> Result<(StatusCode, Bytes), ConnectorError> {
    let stream = UnixStream::connect(socket).await.map_err(ConnectorError::Connect)?;
    let (mut sender, connection) =
        hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    request.headers_mut().insert(header::HOST, header::HeaderValue::from_static("connector"));
    request.headers_mut().insert(header::CONNECTION, header::HeaderValue::from_static("close"));

    let exchange = async move {
        let response = sender.send_request(request).await?;
        let status = response.status();
        let is_json = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|header| header.to_str().ok())
            .and_then(|header| header.split(';').next())
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"));
        if !is_json {
            return Err(ConnectorError::ContentType);
        }
        let body = Limited::new(response.into_body(), max_body)
            .collect()
            .await
            .map_err(ConnectorError::Body)?
            .to_bytes();
        Ok((status, body))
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
