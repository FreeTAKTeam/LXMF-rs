//! Binding v2 over RNS. Everything here takes or returns an
//! [`ObjectIdentity`], so a legacy v1 lookup cannot be used by mistake.

use std::sync::Arc;
use std::time::Duration;

use rns_transport::destination::link::Link;
use rns_transport::destination::{new_out, DestinationName, SingleInputDestination};
use rns_transport::identity::{Identity, PrivateIdentity};
use rns_transport::transport::Transport;
use tokio::sync::Mutex;

use super::{open_object_link, transport_error};
use crate::error::Result;
use crate::identity::Destination;
use crate::lookup::APP_NAME;
use crate::object::{self, ObjectIdentity, OBJECT_ASPECT};

/// Registers an owned object under its own Identity, so the transport answers
/// path requests for it. When announcing the returned Destination, pass no
/// application data.
pub async fn register(
    transport: &Transport,
    object: &PrivateIdentity,
) -> Arc<Mutex<SingleInputDestination>> {
    transport.add_destination(object.clone(), DestinationName::new(APP_NAME, OBJECT_ASPECT)).await
}

/// Starting from only the wanted Destination: requests its path and binds the
/// first signed announce for it whose key reconstructs it.
pub async fn resolve(
    transport: &Transport,
    wanted: &Destination,
    timeout: Duration,
) -> Result<ObjectIdentity> {
    // The payload, if any, says nothing about the object.
    let bind = |key, _app_data: &[u8]| object::bind(key, wanted, wanted);
    super::resolve(transport, wanted, timeout, bind).await.map(|(object, _)| object)
}

/// Opens a Link to an object, resolved now or taken from a cache, and
/// identifies with `me`: the caller's own node Identity, never an object's.
pub async fn open_link(
    transport: &Transport,
    me: &PrivateIdentity,
    object: &ObjectIdentity,
    timeout: Duration,
) -> Result<Arc<Mutex<Link>>> {
    let key = object.key().0;
    let identity = Identity::try_new_from_slices(&key[..32], &key[32..])
        .map_err(|error| transport_error("object key", error))?;
    let desc = new_out(identity, APP_NAME, OBJECT_ASPECT).desc;
    open_object_link(transport, me, desc, timeout).await
}
