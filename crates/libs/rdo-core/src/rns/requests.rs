//! Native Link requests in either framing: a packet up to the Link MDU, a
//! Resource above it. Shared by every RDO request path.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use rns_transport::destination::link::{unpack_response_envelope, Link};
use rns_transport::hash::{address_hash, AddressHash};
use rns_transport::packet::PacketContext;
use rns_transport::resource::{ResourceEvent, ResourceEventKind};
use rns_transport::transport::{ReceivedData, Transport};
use tokio::sync::{broadcast, Mutex};

use super::{destination_bytes, public_identity, transport_error};
use crate::error::{RdoError, Result};
use crate::identity::{Destination, PublicIdentity};
use crate::owner::MAX_MESSAGE;

/// Room for the RNS response envelope around a full result.
const MAX_RESPONSE: usize = MAX_MESSAGE + 64;

pub(super) struct InboundRequest {
    pub link_id: AddressHash,
    pub request_id: Vec<u8>,
    /// `[time, path_hash, data]`.
    pub packed: Vec<u8>,
}

/// The requests that arrive on any Link of a transport.
pub(super) struct Inbound {
    data: broadcast::Receiver<ReceivedData>,
    resources: broadcast::Receiver<ResourceEvent>,
}

impl Inbound {
    pub fn subscribe(transport: &Transport) -> Self {
        Self { data: transport.received_data_events(), resources: transport.resource_events() }
    }

    /// Fails only when the transport's event channels close.
    pub async fn next(&mut self) -> Result<InboundRequest> {
        loop {
            tokio::select! {
                event = self.data.recv() => match event {
                    Ok(event) if event.context == Some(PacketContext::Request) => {
                        if let Some(id) = event.request_id {
                            return Ok(InboundRequest {
                                link_id: event.destination,
                                request_id: id.to_vec(),
                                packed: event.data.as_slice().to_vec(),
                            });
                        }
                    }
                    Ok(_) => {}
                    Err(error) => lagged_or_closed("data", error)?,
                },
                event = self.resources.recv() => match event {
                    Ok(ResourceEvent { link_id, kind: ResourceEventKind::Complete(complete), .. })
                        if complete.is_request =>
                    {
                        if let Some(request_id) = complete.request_id {
                            return Ok(InboundRequest { link_id, request_id, packed: complete.data });
                        }
                    }
                    Ok(_) => {}
                    Err(error) => lagged_or_closed("resource", error)?,
                },
            }
        }
    }
}

fn lagged_or_closed(stream: &str, error: broadcast::error::RecvError) -> Result<()> {
    match error {
        broadcast::error::RecvError::Lagged(missed) => {
            log::warn!("rdo: {stream} events lagged by {missed}; clients will retry");
            Ok(())
        }
        broadcast::error::RecvError::Closed => {
            Err(RdoError::Transport(format!("{stream} events closed")))
        }
    }
}

/// Unpacks `[time, path_hash, data]` and returns `data` for `path` only.
pub(super) fn request_data(packed: &[u8], path: &str) -> Option<Vec<u8>> {
    let mut cursor = Cursor::new(packed);
    let value = rmpv::decode::read_value(&mut cursor).ok()?;
    if cursor.position() != packed.len() as u64 {
        return None;
    }
    match value.as_array()?.as_slice() {
        [_, path_hash, rmpv::Value::Binary(data)]
            if path_hash.as_slice() == Some(address_hash(path.as_bytes()).as_slice()) =>
        {
            Some(data.clone())
        }
        _ => None,
    }
}

/// The local Destination an inbound Link reached, and the initiator if it has
/// identified.
pub(super) async fn link_ends(
    transport: &Transport,
    link_id: &AddressHash,
) -> Option<(Destination, Option<PublicIdentity>)> {
    let link = transport.find_in_link(link_id).await?;
    let guard = link.lock().await;
    let destination = destination_bytes(&guard.destination().address_hash);
    Some((destination, guard.identified_peer_identity().map(public_identity)))
}

pub(super) async fn respond(
    transport: &Transport,
    link_id: AddressHash,
    request_id: Vec<u8>,
    result: Vec<u8>,
) {
    let envelope = rmpv::Value::Array(vec![
        rmpv::Value::Binary(request_id.clone()),
        rmpv::Value::Binary(result),
    ]);
    let mut encoded = Vec::new();
    if let Err(error) = rmpv::encode::write_value(&mut encoded, &envelope) {
        log::warn!("rdo: response envelope on link {link_id} failed: {error}");
        return;
    }
    if let Err(error) = transport.send_response(&link_id, request_id, encoded, None).await {
        log::warn!("rdo: response on link {link_id} failed: {error:?}");
    }
}

/// Sends one request and returns the byte string that answers it.
pub(super) async fn exchange(
    transport: &Transport,
    link: &Arc<Mutex<Link>>,
    path: &str,
    request: Vec<u8>,
    timeout: Duration,
) -> Result<Vec<u8>> {
    let payload = Link::request_payload(path, rmpv::Value::Binary(request))
        .map_err(|e| transport_error("request payload", e))?;
    let mut receipt = transport
        .send_request_on_link(link, payload, timeout, Some(MAX_RESPONSE))
        .await
        .map_err(|e| transport_error("send request", e))?;
    let response = tokio::time::timeout(timeout, receipt.wait())
        .await
        .map_err(|_| RdoError::Transport("response timed out".into()))?
        .map_err(|e| transport_error("request", e))?;
    let (_, value) =
        unpack_response_envelope(&response.data).map_err(|e| transport_error("response", e))?;
    match value {
        rmpv::Value::Binary(bytes) => Ok(bytes),
        _ => Err(RdoError::Malformed("response is not a byte string")),
    }
}
