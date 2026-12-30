//! Legacy owner binding v1: many objects under one shared Identity, told apart
//! by a token in the Destination name. Kept for RPP, which pins v1. New
//! objects use [`crate::object`].

use std::sync::Arc;

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{destination_hash, Destination, PublicIdentity, SigningIdentity};
#[cfg(feature = "rns")]
use crate::object::{parse_packet, validate_announce};
use crate::owner::Owner;
use crate::revision::Revision;
use crate::store::{MemoryStore, OwnerStore};

pub use crate::object::APP_NAME;
/// `CBOR([1, token])` is exactly this long.
pub const APP_DATA_LEN: usize = 19;

pub type Token = [u8; 16];

/// A verified (Destination, token, owner Identity) tuple, safe to cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectBinding {
    pub destination: Destination,
    pub token: Token,
    pub owner: PublicIdentity,
}

/// The aspects after the app name: `object.<32 lowercase hex digits>`.
pub fn object_aspect(token: &Token) -> String {
    let hex: String = token.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("object.{hex}")
}

/// The canonical SINGLE Destination of the object with this token.
pub fn object_destination(owner: &PublicIdentity, token: &Token) -> Destination {
    destination_hash(&owner.0, &format!("{APP_NAME}.{}", object_aspect(token)))
}

/// The announce application payload, `CBOR([1, token])`.
pub fn announce_app_data(token: &Token) -> Vec<u8> {
    cbor::encode(&Value::Array(vec![Value::Uint(1), Value::Bytes(token.to_vec())]))
}

/// Parses the exact 19-byte announce payload and returns its token.
pub fn parse_announce_app_data(app_data: &[u8]) -> Result<Token> {
    if app_data.len() != APP_DATA_LEN {
        return Err(RdoError::InvalidBinding("app data is not CBOR([1, token])"));
    }
    match cbor::decode(app_data, APP_DATA_LEN, false)?.into_array()?.as_slice() {
        [Value::Uint(1), Value::Bytes(token)] => {
            token.as_slice().try_into().map_err(|_| RdoError::InvalidBinding("token length"))
        }
        _ => Err(RdoError::InvalidBinding("app data is not CBOR([1, token])")),
    }
}

/// Checks an already signature-validated announce: the token in its app data
/// and its public Identity must reconstruct both the advertised Destination
/// and the separately requested one.
pub fn bind(
    owner: PublicIdentity,
    advertised: &Destination,
    app_data: &[u8],
    wanted: &Destination,
) -> Result<ObjectBinding> {
    let token = parse_announce_app_data(app_data)?;
    let destination = object_destination(&owner, &token);
    if destination != *advertised || destination != *wanted {
        return Err(RdoError::InvalidBinding("announce is for another object"));
    }
    Ok(ObjectBinding { destination, token, owner })
}

/// Validates a complete raw RNS announce packet (Destination and signature)
/// and binds it to the requested object Destination.
#[cfg(feature = "rns")]
pub fn verify_announce(raw: &[u8], wanted: &Destination) -> Result<ObjectBinding> {
    let packet = parse_packet(raw)?;
    let announce = validate_announce(&packet)?;
    // shortcut: a stamped announce must have its stamp stripped by RNS before
    // this point; raw stamped packets are not parsed here yet.
    bind(announce.key, &announce.advertised, announce.app_data, wanted)
}

/// Binding v1 owners. One Identity may own many objects, so the object is not
/// compared with the key. For binding v2 use [`Owner::for_object`],
/// [`Owner::create_object`] and [`Owner::open_object`].
impl Owner {
    /// Starts from an accepted chain (genesis first), verifying every link.
    /// History and replay records stay in memory.
    pub fn new(identity: SigningIdentity, history: Vec<Revision>) -> Result<Self> {
        Self::create(identity, history, Arc::new(MemoryStore::default()))
    }

    /// Like [`Self::new`], and publishes the chain to `store` as a new object.
    pub fn create(
        identity: SigningIdentity,
        history: Vec<Revision>,
        store: Arc<dyn OwnerStore>,
    ) -> Result<Self> {
        Self::create_chain(identity, history, store)
    }

    /// Reopens an object from `store`, verifying its chain as [`Self::new`]
    /// does. Stored state that is missing or does not verify is an error.
    pub fn open(
        identity: SigningIdentity,
        object: &Destination,
        store: Arc<dyn OwnerStore>,
    ) -> Result<Self> {
        Self::open_chain(identity, object, store)
    }
}
