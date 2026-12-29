//! Test control: the client tells a node what to do (crash, act as itself,
//! report) over the network under test, so nobody has to type at five
//! machines. Not part of RDO. It uses the `rdo.records` address that each node
//! has, and obeys only the client's editor identity.

use std::future::Future;
use std::sync::Arc;

use rdo_core::rns::public_identity;
use rdo_core::PublicIdentity;
use rns_transport::destination::link::Link;
use rns_transport::hash::{address_hash, AddressHash};
use rns_transport::packet::PacketContext;
use rns_transport::transport::Transport;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{broadcast, Mutex};

use crate::call::{exchange, Caller};
use crate::manifest::Id;
use crate::Res;

const PATH: &str = "/graph-network/control";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    /// Is the node up and serving? Answers with its counters.
    Status,
    /// Start again with the first data after so many milliseconds.
    Reset(u64),
    /// Be killed now and come back after some seconds.
    Down(u64),
    /// Be killed right after the next change of this object is on disk and
    /// before it is answered.
    CrashAfterCommit(Id),
    /// As this Twin, propose the unchanged content to a foreign object. The
    /// answer is the RDO status.
    ProposeTo(Id),
}

/// Serves commands from `client`, one at a time, until the transport closes.
pub async fn serve<F: Future<Output = Value>>(
    transport: Arc<Transport>,
    client: PublicIdentity,
    act: impl Fn(Command) -> F,
) -> Res<()> {
    let mut events = transport.received_data_events();
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                log::warn!("control: missed {missed} events");
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => return Err("transport closed".into()),
        };
        let (Some(PacketContext::Request), Some(id)) = (event.context, event.request_id) else {
            continue;
        };
        let Some(command) = parse(event.data.as_slice()) else { continue };
        let Some(link) = transport.find_in_link(&event.destination).await else { continue };
        let peer = link.lock().await.identified_peer_identity().map(public_identity);
        if peer != Some(client) {
            log::warn!("control: refused {command:?} from another identity");
            continue;
        }
        log::info!("control: {command:?}");
        let answer = act(command).await;
        if let Err(error) = respond(&transport, &event.destination, id.to_vec(), answer).await {
            log::warn!("control: answer not sent: {error}");
        }
    }
}

fn parse(packed: &[u8]) -> Option<Command> {
    let value = rmpv::decode::read_value(&mut &*packed).ok()?;
    match value.as_array()?.as_slice() {
        [_, path, rmpv::Value::Binary(data)]
            if path.as_slice() == Some(address_hash(PATH.as_bytes()).as_slice()) =>
        {
            serde_json::from_slice(data).ok()
        }
        _ => None,
    }
}

async fn respond(transport: &Transport, link: &AddressHash, id: Vec<u8>, answer: Value) -> Res<()> {
    let answer = rmpv::Value::Binary(serde_json::to_vec(&answer)?);
    let mut packed = Vec::new();
    let envelope = rmpv::Value::Array(vec![rmpv::Value::Binary(id.clone()), answer]);
    rmpv::encode::write_value(&mut packed, &envelope)?;
    let sent = transport.send_response(link, id, packed, None).await;
    sent.map(|_| ()).map_err(|error| format!("{error:?}").into())
}

pub async fn send(caller: &Caller, link: &Arc<Mutex<Link>>, command: &Command) -> Res<Value> {
    let answer = exchange(caller, link, PATH, serde_json::to_vec(command)?).await?;
    Ok(serde_json::from_slice(&answer)?)
}
