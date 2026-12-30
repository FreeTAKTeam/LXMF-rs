//! Legacy binding v1 on the network (feature `binding-v1`).

use std::sync::Arc;
use std::time::Duration;

use rns_transport::destination::{DestinationDesc, DestinationName, SingleInputDestination};
use rns_transport::identity::PrivateIdentity;
use rns_transport::transport::Transport;
use tokio::sync::Mutex;

use super::{register, resolve};
use crate::error::Result;
use crate::identity::Destination;
use crate::lookup::{self, ObjectBinding, Token};

/// `rdo` / `object.<hex token>`, the name a legacy v1 owner registers.
pub fn object_name(token: &Token) -> DestinationName {
    DestinationName::new(lookup::APP_NAME, &lookup::object_aspect(token))
}

/// Registers an owned legacy v1 object on the transport, so path responses carry the
/// signed `CBOR([1, token])` app data. Announce the returned Destination with
/// [`lookup::announce_app_data`] as well. Requests advertised above the
/// 64 KiB message limit are refused before they are received.
pub async fn register_object(
    transport: &Transport,
    owner: &PrivateIdentity,
    token: &Token,
) -> Arc<Mutex<SingleInputDestination>> {
    let destination = register(transport, owner, object_name(token)).await;
    transport
        .set_destination_announce_app_data(&destination, Some(lookup::announce_app_data(token)))
        .await;
    destination
}

/// Starting from only the wanted Destination: requests its path and binds
/// the first signed announce for it whose token and Identity reconstruct it
/// under the legacy binding v1.
pub async fn resolve_object(
    transport: &Transport,
    wanted: &Destination,
    timeout: Duration,
) -> Result<(ObjectBinding, DestinationDesc)> {
    resolve(transport, wanted, timeout, |key, app_data| lookup::bind(key, wanted, app_data, wanted))
        .await
}
