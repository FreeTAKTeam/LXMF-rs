//! Outgoing application links share the embedded node's paths and identity.
use std::{sync::Arc, time::Duration};

use lxmf_runtime::InProcessBackend;
use lxmf_sdk::{app::ErrorCode, Severity};
use rns_transport::delivery::await_link_activation;
use rns_transport::destination::link::{Link, LinkEvent, LinkStatus};
use rns_transport::destination::{DestinationName, SingleOutputDestination};
use rns_transport::hash::AddressHash;
use rns_transport::transport::{SendPacketOutcome, Transport};
use rns_transport::PacketContext;
use serde_json::json;
use tokio::sync::{broadcast::error::RecvError, Mutex};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::{failure, invalid, Backend, BindingError, Embedded, NativeClient};

fn hash(value: &str) -> Result<AddressHash, BindingError> {
    let mut bytes = [0; 16];
    hex::decode_to_slice(value, &mut bytes).map_err(|_| invalid("expected 16-byte hex hash"))?;
    Ok(AddressHash::new(bytes))
}

fn disconnected() -> BindingError {
    BindingError::Sdk {
        code: ErrorCode::ConnectivityDisconnected.as_str().to_owned(),
        reason: "link unavailable".into(),
        retryable: true,
        terminal: false,
    }
}

impl NativeClient {
    fn node(&self) -> Result<&Embedded, BindingError> {
        match &self.backend {
            Backend::Local(_, node) => Ok(node),
            _ => {
                Err(failure(ErrorCode::CapabilityRequiredFeatureMissing, "embedded node required"))
            }
        }
    }
}

#[uniffi::export]
impl NativeClient {
    pub fn open_link(
        &self,
        destination: String,
        app_name: String,
        aspects: String,
        timeout_ms: u32,
    ) -> Result<String, BindingError> {
        let transport = &self.node()?.transport;
        let address = hash(&destination)?;
        if app_name.trim().is_empty() || timeout_ms == 0 {
            return Err(invalid("expected application name and positive timeout"));
        }
        let name = if aspects.is_empty() {
            DestinationName::new_app(&app_name)
        } else {
            DestinationName::new(&app_name, &aspects)
        };
        self.runtime.block_on(async {
            let timeout = Duration::from_millis(timeout_ms.into());
            let deadline = Instant::now() + timeout;
            if !transport.await_path(&address, timeout, None).await {
                return Err(disconnected());
            }
            let identity =
                transport.destination_identity(&address).await.ok_or_else(disconnected)?;
            let dest = SingleOutputDestination::new(identity, name).desc;
            if dest.address_hash != address {
                return Err(invalid("application name does not match announced destination"));
            }
            let link = transport.link(dest).await;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if await_link_activation(transport, &link, remaining).await.is_err() {
                transport.reset_out_link(&address).await;
                return Err(disconnected());
            }
            let id = link.lock().await.id().to_hex_string();
            Ok(id)
        })
    }

    pub fn identify_link(&self, id: String) -> Result<(), BindingError> {
        self.runtime.block_on(self.node()?.write_link(&id, None))
    }

    pub fn send_link(&self, id: String, data: Vec<u8>) -> Result<(), BindingError> {
        self.runtime.block_on(self.node()?.write_link(&id, Some(&data)))
    }

    pub fn close_link(&self, id: String) -> Result<(), BindingError> {
        let node = self.node()?;
        self.runtime.block_on(async {
            let link = node.outbound(&id).await?;
            node.transport.teardown_link(&link).await.map_err(|_| disconnected())?;
            Ok(())
        })
    }
}

impl Embedded {
    async fn outbound(&self, id: &str) -> Result<Arc<Mutex<Link>>, BindingError> {
        self.transport.find_out_link(&hash(id)?).await.ok_or_else(disconnected)
    }

    async fn write_link(&self, id: &str, data: Option<&[u8]>) -> Result<(), BindingError> {
        let link = self.outbound(id).await?;
        let packet = {
            let active = link.lock().await;
            if active.status() != LinkStatus::Active {
                return Err(disconnected());
            }
            match data {
                Some(bytes) if bytes.len() > active.link_mdu() => {
                    return Err(invalid("packet too large"))
                }
                Some(bytes) => active.data_packet(bytes),
                None => active.identify_packet(&active.identify_payload(&self.identity)),
            }
            .map_err(|_| invalid("cannot encode link packet"))?
        };
        match self.transport.send_link_packet_on_bound_iface(&link, packet).await {
            SendPacketOutcome::SentDirect => Ok(()),
            _ => Err(disconnected()),
        }
    }
}

pub(super) fn forward_events(transport: &Transport, backend: InProcessBackend) -> JoinHandle<()> {
    let mut events = transport.out_link_events();
    tokio::spawn(async move {
        loop {
            let event = match events.recv().await {
                Ok(event) => event,
                Err(RecvError::Closed) => break,
                Err(RecvError::Lagged(count)) => {
                    if backend
                        .record_event("StreamGap", Severity::Warn, json!({"dropped_count":count}))
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
            };
            let id = event.id.to_hex_string();
            let (kind, details) = match event.event {
                LinkEvent::Data(data) if data.context() == PacketContext::None => {
                    ("link_data", json!({"link_id":id,"data_hex":hex::encode(data.as_slice())}))
                }
                LinkEvent::Activated => (
                    "link_active",
                    json!({"link_id":id,"destination":event.address_hash.to_hex_string()}),
                ),
                LinkEvent::Closed => ("link_closed", json!({"link_id":id})),
                _ => continue,
            };
            if backend.record_event(kind, Severity::Info, details).is_err() {
                break;
            }
        }
    })
}
