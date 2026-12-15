use std::sync::Arc;
use std::time::Duration;

use lxmf_core::message::WireMessage;
use lxmf_runtime::{InProcessBackend, InProcessBackendConfig};
use lxmf_sdk::{app::ErrorCode, Severity};
use rand_core::OsRng;
use rns_transport::destination::{
    DestinationName, SingleInputDestination, SingleOutputDestination,
};
use rns_transport::hash::AddressHash;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::InterfaceSharedConfig;
use rns_transport::transport::{ReceivedData, ReceivedPayloadMode, Transport, TransportConfig};
use serde_json::{json, Value};
use tokio::runtime::Handle;
use tokio::sync::{broadcast::error::RecvError, Mutex};
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

use crate::{failure, invalid, BindingError, NativeIdentity};

#[uniffi::export]
pub fn generate_identity() -> Vec<u8> {
    PrivateIdentity::new_from_rand(OsRng).to_private_key_bytes().to_vec()
}

fn parse_key(bytes: Vec<u8>) -> Result<PrivateIdentity, BindingError> {
    PrivateIdentity::from_private_key_bytes(&Zeroizing::new(bytes))
        .map_err(|_| invalid("expected a 64-byte private identity"))
}

fn delivery_name() -> DestinationName {
    DestinationName::new("lxmf", "delivery")
}

#[uniffi::export]
pub fn delivery_address(key: Vec<u8>) -> Result<String, BindingError> {
    let destination = SingleInputDestination::new(parse_key(key)?, delivery_name());
    Ok(destination.desc.address_hash.to_hex_string())
}

#[derive(uniffi::Record)]
pub struct NativeTcpPeer {
    endpoint: String,
    network_name: Option<String>,
    passphrase: Option<String>,
}

pub(crate) struct Embedded {
    pub backend: InProcessBackend,
    pub address: String,
    pub transport: Arc<Transport>,
    destination: Arc<Mutex<SingleInputDestination>>,
    pub identity: PrivateIdentity,
    receiver: JoinHandle<()>,
    link_events: JoinHandle<()>,
}

impl Drop for Embedded {
    fn drop(&mut self) {
        self.receiver.abort();
        self.link_events.abort();
    }
}

impl Embedded {
    pub async fn new(key: Vec<u8>, peers: Vec<NativeTcpPeer>) -> Result<Self, BindingError> {
        let identity = parse_key(key)?;
        for peer in &peers {
            if !peer.endpoint.rsplit_once(':').is_some_and(|(host, port)| {
                !host.trim().is_empty() && port.parse::<u16>().is_ok_and(|port| port != 0)
            }) {
                return Err(invalid("expected a TCP peer in host:port form"));
            }
            if peer.network_name.as_deref() == Some("") || peer.passphrase.as_deref() == Some("") {
                return Err(invalid("IFAC credentials must not be empty"));
            }
        }
        let transport =
            Arc::new(Transport::new(TransportConfig::new("lxmf-kotlin", &identity, true)));
        let destination =
            transport.add_destination_with_deferred_proofs(identity.clone(), delivery_name()).await;
        let source = destination.lock().await.desc.address_hash;
        let backend = InProcessBackend::new(InProcessBackendConfig::new(
            AddressHash::new_from_rand(OsRng).to_hex_string(),
            Handle::current(),
            transport.clone(),
            identity.clone(),
            source,
        ));
        let packets = transport.received_data_events_with_proofs();
        for peer in peers {
            let policy = InterfaceSharedConfig {
                network_name: peer.network_name,
                passphrase: peer.passphrase,
                ..Default::default()
            };
            // Apply IFAC before the first byte can leave the interface.
            transport.iface_manager().lock().await.try_spawn_as_with_mode(
                TcpClient::new(peer.endpoint),
                TcpClient::spawn,
                Default::default(),
                Default::default(),
                |manager, address| match manager.try_set_shared_config(address, policy) {
                    Ok(true) => Ok(()),
                    _ => Err(invalid("unable to configure TCP interface")),
                },
            )?;
        }
        let receiver = receive(transport.clone(), backend.clone(), source, packets);
        let link_events = crate::links::forward_events(&transport, backend.clone());
        Ok(Self {
            backend,
            address: source.to_hex_string(),
            transport,
            destination,
            identity,
            receiver,
            link_events,
        })
    }

    pub fn identity(&self) -> NativeIdentity {
        NativeIdentity {
            identity: self.identity.address_hash().to_hex_string(),
            public_key: self.identity.as_identity().to_hex_string(),
            display_name: None,
        }
    }

    pub async fn announce(&self) -> Result<(), BindingError> {
        self.transport.send_announce(&self.destination, None).await;
        self.backend
            .record_event("announce_sent", Severity::Info, json!({"destination": self.address}))
            .map_err(|_| failure(ErrorCode::InternalUnexpectedFailure, "announce event failed"))
    }
}

fn receive(
    transport: Arc<Transport>,
    backend: InProcessBackend,
    local: AddressHash,
    mut packets: tokio::sync::broadcast::Receiver<rns_transport::transport::ReceivedDataWithProof>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let delivery = match packets.recv().await {
                Ok(packet) => packet,
                Err(RecvError::Closed) => break,
                Err(RecvError::Lagged(count)) => {
                    if backend
                        .record_event("StreamGap", Severity::Warn, json!({"dropped_count": count}))
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
            };
            if delivery.received.destination != local
                && !delivery.received.data.as_slice().starts_with(local.as_slice())
                && transport.find_out_link(&delivery.received.destination).await.is_some()
            {
                continue; // Outbound application links have their own packet consumers.
            }
            let (kind, severity, payload) =
                match verified(&transport, local, delivery.received).await {
                    Ok(payload) => ("InboundMessageReceived", Severity::Info, payload),
                    Err(reason) => ("inbound_dropped", Severity::Warn, json!({"reason": reason})),
                };
            if backend.record_event(kind, severity, payload).is_err() {
                break;
            }
            if kind == "InboundMessageReceived" {
                if let Some(proof) = delivery.proof {
                    if !transport.prove_destination_packet(proof).await
                        && backend
                            .record_event("proof_dispatch_failed", Severity::Warn, json!({}))
                            .is_err()
                    {
                        break;
                    }
                }
            }
        }
    })
}

async fn verified(
    transport: &Transport,
    local: AddressHash,
    data: ReceivedData,
) -> Result<Value, &'static str> {
    let mut wire = Vec::new();
    if matches!(data.payload_mode, ReceivedPayloadMode::DestinationStripped) {
        wire.extend_from_slice(local.as_slice());
    }
    wire.extend_from_slice(data.data.as_slice());
    let message = WireMessage::unpack(&wire).map_err(|_| "malformed message")?;
    if message.destination != local.as_slice() {
        return Err("wrong destination");
    }
    let source = AddressHash::new(message.source);
    if transport.destination_identity(&source).await.is_none() {
        transport.await_path(&source, Duration::from_secs(5), None).await;
    }
    let sender = transport.destination_identity(&source).await.ok_or("unknown sender")?;
    if SingleOutputDestination::new(sender, delivery_name()).desc.address_hash != source {
        return Err("sender is not an LXMF delivery destination");
    }
    let identity = lxmf_core::identity::Identity::try_new_from_slices(
        sender.public_key_bytes(),
        sender.verifying_key_bytes(),
    )
    .map_err(|_| "invalid identity")?;
    if !message.verify(&identity).map_err(|_| "invalid wire signature")? {
        return Err("invalid signature");
    }
    // Wire bytes remain available for binary messages; these fields are display text.
    let content = message.payload.content.as_deref().map(|bytes| String::from_utf8_lossy(bytes));
    let title = message.payload.title.as_deref().map(|bytes| String::from_utf8_lossy(bytes));
    Ok(json!({
        "message_id": hex::encode(message.try_message_id().map_err(|_| "invalid payload")?),
        "source_hash": source.to_hex_string(),
        "destination_hash": local.to_hex_string(),
        "lxmf_bytes_hex": hex::encode(wire),
        "signature_checked": true,
        "signature_valid": true,
        "content": content,
        "title": title,
    }))
}
