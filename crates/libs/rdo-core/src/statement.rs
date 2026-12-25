//! Owner statements: which twin owns an object, signed by both.

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{Destination, PublicIdentity, Signature, SigningIdentity};
use crate::object::ObjectIdentity;

const SIGNING_DOMAIN: &str = "rdo.owner-statement.v1";
/// Largest encoded statement: array and version bytes, a Destination, a public
/// key, a time and two signatures.
pub const MAX_STATEMENT: usize = 2 + 17 + 66 + 9 + 2 * 66;

/// A checked owner statement. The object's key and the Twin Identity have both
/// signed it, so neither a twin nor an object can claim the other alone.
///
/// It holds for the object, not for one revision, and it cannot be recalled
/// from those who have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerStatement {
    object: Destination,
    twin: PublicIdentity,
    issued: u64,
    bytes: Vec<u8>,
}

impl OwnerStatement {
    /// `issued` is UTC Unix seconds. A later statement replaces an earlier one.
    pub fn issue(object: &SigningIdentity, twin: &SigningIdentity, issued: u64) -> Self {
        let id = ObjectIdentity::new(object.public()).destination();
        let fields = fields(&id, &twin.public(), issued);
        let message = signed_bytes(&fields);
        let mut items = vec![Value::Uint(1)];
        items.extend(fields);
        items.extend([object, twin].map(|key| Value::Bytes(key.sign(&message).to_vec())));
        let bytes = cbor::encode(&Value::Array(items));
        Self { object: id, twin: twin.public(), issued, bytes }
    }

    /// Accepts a statement about `object` that both keys have signed.
    pub fn accept(bytes: &[u8], object: &ObjectIdentity) -> Result<Self> {
        let (statement, [by_object, by_twin]) = Self::decode(bytes)?;
        if statement.object != object.destination() {
            return Err(RdoError::InvalidStatement("it is about another object"));
        }
        let message = signed_bytes(&fields(&statement.object, &statement.twin, statement.issued));
        object.key().verify(&message, &by_object)?;
        statement.twin.verify(&message, &by_twin)?;
        Ok(statement)
    }

    /// Reads a statement that was accepted before it was stored.
    pub(crate) fn decode_stored(bytes: &[u8]) -> Result<Self> {
        Self::decode(bytes).map(|(statement, _)| statement)
    }

    fn decode(bytes: &[u8]) -> Result<(Self, [Signature; 2])> {
        let items = cbor::decode(bytes, MAX_STATEMENT, false)?.into_array()?;
        let [version, object, twin, issued, by_object, by_twin]: [Value; 6] = items
            .try_into()
            .map_err(|_| RdoError::Malformed("owner statement must have six items"))?;
        if version.as_uint()? != 1 {
            return Err(RdoError::UnsupportedVersion(version.as_uint()?));
        }
        let statement = Self {
            object: object.into_fixed()?,
            twin: PublicIdentity(twin.into_fixed()?),
            issued: issued.as_uint()?,
            bytes: bytes.to_vec(),
        };
        Ok((statement, [by_object.into_fixed()?, by_twin.into_fixed()?]))
    }

    pub fn object(&self) -> Destination {
        self.object
    }

    /// The Twin Identity, which has no name here.
    pub fn twin(&self) -> PublicIdentity {
        self.twin
    }

    pub fn issued(&self) -> u64 {
        self.issued
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The statement that counts among those held for one object: the latest.
    /// `None` when there is none, or when the latest ones name different twins.
    pub fn current(held: &[Self]) -> Option<&Self> {
        let latest = held.iter().max_by_key(|statement| statement.issued)?;
        let disputed = |other: &Self| other.issued == latest.issued && other.twin != latest.twin;
        (!held.iter().any(disputed)).then_some(latest)
    }

    /// Whether one twin owns both objects. `None` means unknown, because the
    /// evidence for either is missing. It must not be read as no.
    pub fn same_owner(one: Option<&Self>, other: Option<&Self>) -> Option<bool> {
        Some(one?.twin == other?.twin)
    }
}

fn fields(object: &Destination, twin: &PublicIdentity, issued: u64) -> [Value; 3] {
    [Value::Bytes(object.to_vec()), Value::Bytes(twin.0.to_vec()), Value::Uint(issued)]
}

fn signed_bytes(fields: &[Value; 3]) -> Vec<u8> {
    let head = [Value::Text(SIGNING_DOMAIN.into()), Value::Uint(1)];
    cbor::encode(&Value::Array(head.into_iter().chain(fields.iter().cloned()).collect()))
}
