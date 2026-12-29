//! Signed, immutable RDO revisions: `[1, object, parent, type, body, signature]`.

use std::collections::BTreeMap;

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{sha256, Destination, Digest, PublicIdentity, Signature, SigningIdentity};
use crate::relation::Relation;

/// Whole encoded revision limit.
pub const MAX_REVISION: usize = 48 * 1024;
pub const ONTOLOGY: &str = "https://freetakteam.github.io/rdo/ontology#";
const SIGNING_DOMAIN: &str = "rdo.revision.v1";
const WITHDRAWN: &str = "nothing follows a withdrawal";

/// A revision whose structure and owner signature have been checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    pub object: Destination,
    /// Revision ID of the exact predecessor, `None` for genesis.
    pub parent: Option<Digest>,
    /// Vocabulary IRI of the object type.
    pub type_iri: String,
    /// `None` in a [withdrawal](Revision::is_withdrawal).
    pub body: Option<BTreeMap<u64, Value>>,
    /// Revision ID: SHA-256 of the whole encoded revision, signature included.
    pub id: Digest,
    /// The exact signed bytes, retained for READ results and offline replicas.
    pub bytes: Vec<u8>,
}

impl Revision {
    /// Serializes and signs a revision as the object's owner. Without a body it
    /// is a withdrawal, which needs a parent.
    pub fn sign(
        owner: &SigningIdentity,
        object: Destination,
        parent: Option<Digest>,
        type_iri: &str,
        body: impl Into<Option<BTreeMap<u64, Value>>>,
    ) -> Result<Self> {
        let body = body.into();
        check_content(parent.as_ref(), type_iri, body.as_ref())?;
        let fields = fields(object, parent, type_iri, body.clone());
        let signature = owner.sign(&signed_bytes(&fields));
        let bytes = encode(fields, &signature);
        if bytes.len() > MAX_REVISION {
            return Err(RdoError::LimitExceeded);
        }
        Ok(Self { object, parent, type_iri: type_iri.to_owned(), body, id: sha256(&bytes), bytes })
    }

    /// Decodes a revision and verifies it against the resolved owner Identity.
    pub fn verify(bytes: &[u8], owner: &PublicIdentity) -> Result<Self> {
        let (revision, signature) = Self::decode(bytes)?;
        let Self { object, parent, type_iri, body, .. } = &revision;
        let fields = fields(*object, *parent, type_iri, body.clone());
        owner.verify(&signed_bytes(&fields), &signature)?;
        check_content(parent.as_ref(), type_iri, body.as_ref())?;
        Ok(revision)
    }

    /// Reads a revision that was verified before it was stored.
    pub(crate) fn decode_stored(bytes: &[u8]) -> Result<Self> {
        Self::decode(bytes).map(|(revision, _)| revision)
    }

    fn decode(bytes: &[u8]) -> Result<(Self, Signature)> {
        let items = cbor::decode(bytes, MAX_REVISION, true)?.into_array()?;
        let [version, object, parent, type_iri, body, signature]: [Value; 6] =
            items.try_into().map_err(|_| RdoError::Malformed("revision must have six items"))?;
        if version.as_uint()? != 1 {
            return Err(RdoError::UnsupportedVersion(version.as_uint()?));
        }
        let revision = Self {
            object: object.into_fixed()?,
            parent: parent.into_nullable(Value::into_fixed)?,
            type_iri: type_iri.into_text()?,
            body: body.into_nullable(Value::into_map)?,
            id: sha256(bytes),
            bytes: bytes.to_vec(),
        };
        Ok((revision, signature.into_fixed()?))
    }

    /// Signs the revision that replaces this one, or withdraws the object if
    /// `body` is `None`. Refused once this one is a withdrawal.
    pub fn successor(
        &self,
        owner: &SigningIdentity,
        body: Option<BTreeMap<u64, Value>>,
    ) -> Result<Self> {
        if self.is_withdrawal() {
            return Err(RdoError::InvalidRevision(WITHDRAWN));
        }
        Self::sign(owner, self.object, Some(self.id), &self.type_iri, body)
    }

    /// Whether this revision says that the owner no longer publishes the object.
    /// It is the last one.
    pub fn is_withdrawal(&self) -> bool {
        self.body.is_none()
    }

    /// A valid successor keeps object and type and names this exact revision.
    /// A withdrawal has none.
    pub fn check_successor(&self, successor: &Revision) -> Result<()> {
        if self.is_withdrawal() {
            return Err(RdoError::InvalidRevision(WITHDRAWN));
        }
        if successor.object != self.object || successor.type_iri != self.type_iri {
            return Err(RdoError::InvalidRevision("successor changes object or type"));
        }
        if successor.parent != Some(self.id) {
            return Err(RdoError::InvalidRevision("successor does not name the accepted head"));
        }
        Ok(())
    }
}

fn fields(
    object: Destination,
    parent: Option<Digest>,
    type_iri: &str,
    body: Option<BTreeMap<u64, Value>>,
) -> [Value; 4] {
    [
        Value::Bytes(object.to_vec()),
        parent.map_or(Value::Null, |parent| Value::Bytes(parent.to_vec())),
        Value::Text(type_iri.to_owned()),
        body.map_or(Value::Null, Value::Map),
    ]
}

fn signed_bytes(fields: &[Value; 4]) -> Vec<u8> {
    let head = [Value::Text(SIGNING_DOMAIN.into()), Value::Uint(1)];
    cbor::encode(&Value::Array(head.into_iter().chain(fields.iter().cloned()).collect()))
}

fn encode(fields: [Value; 4], signature: &[u8; 64]) -> Vec<u8> {
    let mut items = vec![Value::Uint(1)];
    items.extend(fields);
    items.push(Value::Bytes(signature.to_vec()));
    cbor::encode(&Value::Array(items))
}

/// Structural checks for a withdrawal and the M3 base types. Other types
/// (Object, Class and M2 types such as the RPP Package) only need a uint-keyed
/// map here; their own profiles validate the body.
fn check_content(
    parent: Option<&Digest>,
    type_iri: &str,
    body: Option<&BTreeMap<u64, Value>>,
) -> Result<()> {
    match body {
        Some(body) => Relation::decode(type_iri, body).map(drop),
        None if parent.is_none() => {
            Err(RdoError::InvalidRevision("a withdrawal must name its predecessor"))
        }
        None => Ok(()),
    }
}
