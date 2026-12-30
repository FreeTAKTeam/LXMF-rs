//! Owner binding v2: every object has its own Reticulum Identity.
//!
//! The Destination name is always `rdo.object`, so one key gives exactly one
//! RDO ID and two objects cannot share a key.

use std::sync::Arc;

use crate::error::{RdoError, Result};
use crate::identity::{destination_hash, Destination, PublicIdentity, SigningIdentity};
use crate::lookup::APP_NAME;
use crate::owner::Owner;
use crate::revision::Revision;
use crate::store::{BoundedOwnerStore, MemoryStore, OwnerStore};

/// The only aspect after the app name [`APP_NAME`].
pub const OBJECT_ASPECT: &str = "object";

/// An object's public key together with the Destination derived from it. The
/// pair never changes, so an application may cache it without expiry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObjectIdentity {
    destination: Destination,
    key: PublicIdentity,
}

impl ObjectIdentity {
    pub fn new(key: PublicIdentity) -> Self {
        let destination = destination_hash(&key.0, &format!("{APP_NAME}.{OBJECT_ASPECT}"));
        Self { destination, key }
    }

    /// The RDO ID.
    pub fn destination(&self) -> Destination {
        self.destination
    }

    pub fn key(&self) -> PublicIdentity {
        self.key
    }

    /// Decodes a revision that must be about this object and signed by it.
    pub fn verify_revision(&self, bytes: &[u8]) -> Result<Revision> {
        let revision = Revision::verify(bytes, &self.key)?;
        self.check_object(&revision)?;
        Ok(revision)
    }

    pub(crate) fn check_object(&self, revision: &Revision) -> Result<()> {
        if revision.object != self.destination {
            return Err(RdoError::InvalidRevision("object is not the Destination of this key"));
        }
        Ok(())
    }
}

/// Checks an already signature-validated announce: its public key must
/// rebuild both the advertised and the separately requested Destination.
/// Announce application data carries no meaning in v2 and is not an input.
pub fn bind(
    key: PublicIdentity,
    advertised: &Destination,
    wanted: &Destination,
) -> Result<ObjectIdentity> {
    let object = ObjectIdentity::new(key);
    if object.destination != *advertised || object.destination != *wanted {
        return Err(RdoError::InvalidBinding("announce is for another object or name"));
    }
    Ok(object)
}

/// Validates a complete raw RNS announce packet (Destination and signature)
/// and binds it to the requested object Destination.
#[cfg(feature = "rns")]
pub fn verify_announce(raw: &[u8], wanted: &Destination) -> Result<ObjectIdentity> {
    let packet = crate::lookup::parse_packet(raw)?;
    let announce = crate::lookup::validate_announce(&packet)?;
    bind(announce.key, &announce.advertised, wanted)
}

/// Binding v2 owners. Every revision must name the Destination of `identity`,
/// so one Identity cannot own a second object.
impl Owner {
    /// Keeps history and replay records in memory, like [`Owner::new`].
    pub fn for_object(identity: SigningIdentity, history: Vec<Revision>) -> Result<Self> {
        Self::create_object(identity, history, Arc::new(MemoryStore::default()))
    }

    /// [`Owner::create`] for a binding v2 object.
    pub fn create_object(
        identity: SigningIdentity,
        history: Vec<Revision>,
        store: Arc<dyn OwnerStore>,
    ) -> Result<Self> {
        let object = ObjectIdentity::new(identity.public());
        history.iter().try_for_each(|revision| object.check_object(revision))?;
        Self::create(identity, history, store)
    }

    /// [`Owner::open`] for a binding v2 object, which its key already names.
    pub fn open_object(identity: SigningIdentity, store: Arc<dyn OwnerStore>) -> Result<Self> {
        let object = ObjectIdentity::new(identity.public()).destination();
        Self::open(identity, &object, store)
    }

    /// Reopens a binding v2 object keeping only the last `window` revisions
    /// resident (`window >= 1`; see [`crate::owner::DEFAULT_HISTORY_WINDOW`]).
    /// Out-of-window replay and withdrawal scans use `store` directly.
    pub fn open_object_window(
        identity: SigningIdentity,
        store: Arc<dyn BoundedOwnerStore>,
        window: usize,
    ) -> Result<Self> {
        Self::from_window(identity, store, window)
    }
}
