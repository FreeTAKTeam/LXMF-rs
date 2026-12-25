//! Records: `[1, public_key, revision]`, what a receiver needs to check one
//! revision whoever sent it (binding v2 only).

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{Destination, PublicIdentity};
use crate::object::ObjectIdentity;
use crate::owner::Owner;
use crate::revision::{Revision, MAX_REVISION};

/// Largest encoded record: array and version bytes, a 64-byte key and a
/// maximum revision, each with its byte-string head.
pub const MAX_RECORD: usize = 2 + (2 + 64) + (3 + MAX_REVISION);

/// A checked record. It proves who wrote the revision, not that the revision
/// is the newest or that the sender owns the object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    object: ObjectIdentity,
    revision: Revision,
}

impl Record {
    /// Decodes a record and accepts it only if it is about `wanted`, its key
    /// derives that Destination, and that key signed the revision.
    pub fn accept(bytes: &[u8], wanted: &Destination) -> Result<Self> {
        let items = cbor::decode(bytes, MAX_RECORD, false)?.into_array()?;
        let [version, key, revision]: [Value; 3] =
            items.try_into().map_err(|_| RdoError::Malformed("record must have three items"))?;
        if version.as_uint()? != 1 {
            return Err(RdoError::UnsupportedVersion(version.as_uint()?));
        }
        let object = ObjectIdentity::new(PublicIdentity(key.into_fixed()?));
        if object.destination() != *wanted {
            return Err(RdoError::InvalidRevision("record key belongs to another object"));
        }
        let revision = object.verify_revision(&revision.into_bytes()?)?;
        Ok(Self { object, revision })
    }

    pub fn encode(&self) -> Vec<u8> {
        cbor::encode(&Value::Array(vec![
            Value::Uint(1),
            Value::Bytes(self.object.key().0.to_vec()),
            Value::Bytes(self.revision.bytes.clone()),
        ]))
    }

    pub fn object(&self) -> &ObjectIdentity {
        &self.object
    }

    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    pub fn into_revision(self) -> Revision {
        self.revision
    }
}

impl Owner {
    /// The current head as a record. Fails for a legacy v1 object, whose
    /// Destination no receiver could derive from the key.
    pub fn record(&self) -> Result<Record> {
        let object = ObjectIdentity::new(self.key());
        object.check_object(self.head())?;
        Ok(Record { object, revision: self.head().clone() })
    }
}

/// What an offered revision means to a receiver that already holds a head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offered {
    /// The head itself.
    Head,
    /// The direct successor of the head, which may replace it.
    Successor,
    /// Older, a fork, further ahead, or another object. Keep the head; a READ
    /// on the object's own Link tells what is current.
    Unconfirmed,
}

impl Revision {
    /// Applies the successor rule with `self` as the accepted head.
    pub fn compare_offer(&self, offered: &Revision) -> Offered {
        if offered.id == self.id {
            Offered::Head
        } else if self.check_successor(offered).is_ok() {
            Offered::Successor
        } else {
            Offered::Unconfirmed
        }
    }
}
