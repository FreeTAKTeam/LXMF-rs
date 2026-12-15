//! UniFFI boundary for the Kotlin SDK. Calls run on the caller's IO dispatcher.
use std::collections::HashMap;
use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine};
use lxmf_runtime::InProcessBackend;
use lxmf_sdk::{app, RpcBackendClient, ShutdownMode, ZmqPipelineBackendClient};
use serde_json::json;
use tokio::runtime::{Builder, Runtime};

mod embedded;
mod events;
mod links;
use embedded::{Embedded, NativeTcpPeer};
use events::NativeEvents;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum BindingError {
    #[error("{code}: {reason}")]
    Sdk { code: String, reason: String, retryable: bool, terminal: bool },
}

impl From<app::Error> for BindingError {
    fn from(error: app::Error) -> Self {
        Self::Sdk {
            code: error.code.as_str().to_owned(),
            reason: error.message,
            retryable: error.retryable,
            terminal: error.terminal,
        }
    }
}

fn failure(code: app::ErrorCode, reason: &str) -> BindingError {
    BindingError::Sdk {
        code: code.as_str().to_owned(),
        reason: reason.to_owned(),
        retryable: false,
        terminal: true,
    }
}

fn invalid(reason: &str) -> BindingError {
    failure(app::ErrorCode::ValidationInvalidArgument, reason)
}

fn runtime() -> Result<Arc<Runtime>, BindingError> {
    Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map(Arc::new)
        .map_err(|_| failure(app::ErrorCode::InternalUnexpectedFailure, "Tokio startup failed"))
}

enum Backend {
    Rpc(app::Client<RpcBackendClient>),
    Zmq(app::Client<ZmqPipelineBackendClient>),
    Local(app::Client<InProcessBackend>, Box<Embedded>),
}

// The app client is generic over its backend. Keep this detail out of the ABI.
macro_rules! dispatch {
    ($self:expr, $client:ident => $call:expr) => {
        match &$self.backend {
            Backend::Rpc($client) => $call,
            Backend::Zmq($client) => $call,
            Backend::Local($client, _) => $call,
        }
    };
}

#[derive(uniffi::Object)]
pub struct NativeClient {
    backend: Backend,
    runtime: Arc<Runtime>,
}

#[derive(uniffi::Record)]
pub struct NativeStatus {
    state: String,
    terminal: bool,
    attempts: u32,
    reason: Option<String>,
}

#[derive(uniffi::Record)]
pub struct NativeIdentity {
    identity: String,
    public_key: String,
    display_name: Option<String>,
}

#[derive(uniffi::Record)]
pub struct NativeSend {
    source: String,
    destination: String,
    payload: HashMap<String, String>,
    correlation_id: String,
    ttl_ms: u64,
    delivery_method: Option<String>,
    idempotency_key: Option<String>,
}

#[uniffi::export]
impl NativeClient {
    #[uniffi::constructor]
    pub fn rpc(endpoint: String) -> Result<Self, BindingError> {
        if endpoint.starts_with("https:") || endpoint.starts_with("tls:") {
            return Err(invalid("TLS configuration is not available in the Kotlin wrapper"));
        }
        Ok(Self { backend: Backend::Rpc(app::Client::rpc(endpoint)), runtime: runtime()? })
    }

    #[uniffi::constructor]
    pub fn zmq(endpoint: String) -> Result<Self, BindingError> {
        let client = app::Client::zmq_local(endpoint).map_err(app::Error::from)?;
        Ok(Self { backend: Backend::Zmq(client), runtime: runtime()? })
    }

    #[uniffi::constructor]
    pub fn embedded(key: Vec<u8>, peers: Vec<NativeTcpPeer>) -> Result<Self, BindingError> {
        let runtime = runtime()?;
        let node = runtime.block_on(Embedded::new(key, peers))?;
        let client = app::Client::new(node.backend.clone());
        Ok(Self { backend: Backend::Local(client, Box::new(node)), runtime })
    }

    pub fn start(&self, profile: String, batch_limit: u32) -> Result<String, BindingError> {
        let mut config = match profile.as_str() {
            "mobile_default" => app::Config::mobile_default(),
            "desktop_default" => app::Config::desktop_default(),
            _ => return Err(invalid("unsupported profile")),
        };
        config.event_batch_size = Some(batch_limit as usize);
        if !matches!(self.backend, Backend::Local(..)) {
            config = config
                .with_requested_capability("sdk.capability.async_events")
                .with_requested_capability("sdk.capability.identity_multi")
                .with_requested_capability("sdk.capability.identity_discovery");
        }
        let handle = dispatch!(self, client => client.runtime().start(config))?;
        Ok(handle.runtime_id)
    }

    pub fn stop(&self, immediate: bool) -> Result<(), BindingError> {
        let mode = if immediate { ShutdownMode::Immediate } else { ShutdownMode::Graceful };
        dispatch!(self, client => client.runtime().stop(mode))?;
        Ok(())
    }

    pub fn send(&self, input: NativeSend, retry: bool) -> Result<String, BindingError> {
        let mut request =
            app::SendRequest::new(input.source, input.destination, json!(input.payload))
                .with_correlation_id(input.correlation_id)
                .with_ttl_ms(input.ttl_ms);
        request.delivery_method = input.delivery_method;
        request.idempotency_key = input.idempotency_key;
        if let Backend::Local(_, node) = &self.backend {
            if !request.source.eq_ignore_ascii_case(&node.address) {
                return Err(invalid("source does not match the embedded delivery address"));
            }
            let content = input.payload.get("content").ok_or_else(|| invalid("missing content"))?;
            request = request.with_extension(
                lxmf_runtime::EXT_RAW_BYTES_BASE64,
                json!(STANDARD.encode(content)),
            );
        }
        // Never automatically replay a potentially accepted non-idempotent send.
        let receipt = if retry
            && request.idempotency_key.is_some()
            && !matches!(self.backend, Backend::Local(..))
        {
            dispatch!(self, client => client.send_with_profile_defaults(request))?.receipt
        } else {
            dispatch!(self, client => client.send(request))?
        };
        Ok(receipt.message_id)
    }

    pub fn status(&self, id: String) -> Result<Option<NativeStatus>, BindingError> {
        let status = dispatch!(self, client => client.delivery_status(id))?;
        Ok(status.map(|s| NativeStatus {
            state: format!("{:?}", s.state).to_ascii_lowercase(),
            terminal: s.terminal,
            attempts: s.attempts,
            reason: s.reason_code,
        }))
    }

    pub fn subscribe(&self, replay: bool) -> Result<NativeEvents, BindingError> {
        let start =
            if replay { app::SubscriptionStart::Head } else { app::SubscriptionStart::Tail };
        let _entered = self.runtime.enter();
        Ok(dispatch!(self, client => NativeEvents::new(
            client.events().subscribe(start)?, self.runtime.clone()
        )))
    }

    pub fn identities(&self) -> Result<Vec<NativeIdentity>, BindingError> {
        if let Backend::Local(_, node) = &self.backend {
            return Ok(vec![node.identity()]);
        }
        let identities = dispatch!(self, client => client.identity().list())?;
        Ok(identities
            .into_iter()
            .map(|i| NativeIdentity {
                identity: i.identity,
                public_key: i.public_key,
                display_name: i.display_name,
            })
            .collect())
    }

    pub fn announce(&self) -> Result<(), BindingError> {
        if let Backend::Local(_, node) = &self.backend {
            self.runtime.block_on(node.announce())?;
        } else {
            dispatch!(self, client => client.identity().announce_now())?;
        }
        Ok(())
    }
}
