//! Records: `[1, public_key, revision]` with an optional owner statement, what a
//! receiver needs to check one revision whoever sent it (binding v2 only).

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{Destination, PublicIdentity};
use crate::object::ObjectIdentity;
use crate::owner::Owner;
use crate::revision::{Revision, MAX_REVISION};
use crate::statement::{OwnerStatement, MAX_STATEMENT};

/// Largest encoded record: array and version bytes, a 64-byte key, a maximum
/// revision and an owner statement, each with its byte-string head.
pub const MAX_RECORD: usize = 2 + (2 + 64) + (3 + MAX_REVISION) + (2 + MAX_STATEMENT);

/// A checked record. It proves who wrote the revision, not that the revision
/// is the newest or that the sender owns the object. Only an owner statement
/// shows which twin owns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    object: ObjectIdentity,
    revision: Revision,
    statement: Option<OwnerStatement>,
}

impl Record {
    /// Decodes a record and accepts it only if it is about `wanted`, its key
    /// derives that Destination, and that key signed the revision. An owner
    /// statement that is not valid for the same object refuses the record.
    pub fn accept(bytes: &[u8], wanted: &Destination) -> Result<Self> {
        Self::check(bytes, |object| {
            if object.destination() != *wanted {
                return Err(RdoError::InvalidRevision("record key belongs to another object"));
            }
            Ok(())
        })
    }

    /// Like [`Self::accept`] for a record that was not asked for by its RDO ID.
    /// The caller learns from it which object it is about.
    pub fn accept_any(bytes: &[u8]) -> Result<Self> {
        Self::check(bytes, |_| Ok(()))
    }

    /// `wanted` runs before any signature is checked.
    fn check(bytes: &[u8], wanted: impl Fn(&ObjectIdentity) -> Result<()>) -> Result<Self> {
        let mut items = cbor::decode(bytes, MAX_RECORD, false)?.into_array()?;
        let statement = if items.len() == 4 { items.pop() } else { None };
        let [version, key, revision]: [Value; 3] = items
            .try_into()
            .map_err(|_| RdoError::Malformed("record must have three or four items"))?;
        if version.as_uint()? != 1 {
            return Err(RdoError::UnsupportedVersion(version.as_uint()?));
        }
        let object = ObjectIdentity::new(PublicIdentity(key.into_fixed()?));
        wanted(&object)?;
        let revision = object.verify_revision(&revision.into_bytes()?)?;
        let statement = statement
            .map(|statement| OwnerStatement::accept(&statement.into_bytes()?, &object))
            .transpose()?;
        Ok(Self { object, revision, statement })
    }

    pub fn encode(&self) -> Vec<u8> {
        let statement = self.statement.as_ref().map(OwnerStatement::as_bytes);
        encode(&self.object.key(), &self.revision.bytes, statement)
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

    /// Which twin owns the object. `None` means that the sender did not say.
    pub fn statement(&self) -> Option<&OwnerStatement> {
        self.statement.as_ref()
    }
}

pub(crate) fn encode(key: &PublicIdentity, revision: &[u8], statement: Option<&[u8]>) -> Vec<u8> {
    let mut items =
        vec![Value::Uint(1), Value::Bytes(key.0.to_vec()), Value::Bytes(revision.to_vec())];
    items.extend(statement.map(|statement| Value::Bytes(statement.to_vec())));
    cbor::encode(&Value::Array(items))
}

impl Owner {
    /// The current head as a record, with the owner statement if
    /// [`Owner::set_statement`] attached one. Fails for a legacy v1 object, whose
    /// Destination no receiver could derive from the key.
    pub fn record(&self) -> Result<Record> {
        self.to_record(self.head())
    }

    /// Every retained revision as a record, oldest first, for a receiver that
    /// lacks revisions in between.
    pub fn records(&self) -> Result<Vec<Record>> {
        self.history().iter().map(|revision| self.to_record(revision)).collect()
    }

    fn to_record(&self, revision: &Revision) -> Result<Record> {
        let object = ObjectIdentity::new(self.key());
        object.check_object(revision)?;
        Ok(Record { object, revision: revision.clone(), statement: self.statement().cloned() })
    }
}

/// What an offered revision means to a receiver that already holds a head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offered {
    /// The head itself.
    Head,
    /// The direct successor of the head, or a withdrawal of the object whatever
    /// revisions are missing in between. It replaces the head.
    Successor,
    /// Older, a fork, further ahead, or another object. Keep the head; a READ
    /// on the object's own Link tells what is current. Once the head is a
    /// withdrawal, every other revision gets this.
    Unconfirmed,
}

impl Revision {
    /// Applies the successor rule with `self` as the accepted head.
    pub fn compare_offer(&self, offered: &Revision) -> Offered {
        if offered.id == self.id {
            Offered::Head
        } else if self.check_successor(offered).is_ok() || self.is_withdrawn_by(offered) {
            Offered::Successor
        } else {
            Offered::Unconfirmed
        }
    }

    /// Nothing can follow a withdrawal, so a gap before it does not matter.
    fn is_withdrawn_by(&self, offered: &Revision) -> bool {
        !self.is_withdrawal()
            && offered.is_withdrawal()
            && offered.object == self.object
            && offered.type_iri == self.type_iri
    }
}
