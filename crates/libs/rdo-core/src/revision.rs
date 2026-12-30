//! Signed, immutable RDO revisions: `[1, object, parent, type, body, signature]`.

use std::collections::{BTreeMap, BTreeSet};

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{sha256, Destination, Digest, PublicIdentity, Signature, SigningIdentity};
use crate::relation::{is_relation, Relation};

/// Whole encoded revision limit.
pub const MAX_REVISION: usize = 48 * 1024;
pub const ONTOLOGY: &str = "https://freetakteam.github.io/rdo/ontology#";
/// Most objects that a withdrawal can name within [`MAX_REVISION`]: 17 bytes each,
/// next to at most 192 for everything else.
pub const MAX_NAMED: usize = (MAX_REVISION - 192) / 17;
const SIGNING_DOMAIN: &str = "rdo.revision.v1";
const WITHDRAWN: &str = "nothing follows a withdrawal";
const NAMES_NOTHING: RdoError = RdoError::InvalidRevision(
    "the withdrawal of a Relationship or Property must list the objects it named",
);

/// A revision whose structure and owner signature have been checked. It comes only
/// from the functions that sign or verify one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Revision {
    pub object: Destination,
    /// Revision ID of the exact predecessor, `None` for genesis.
    pub parent: Option<Digest>,
    /// Vocabulary IRI of the object type.
    pub type_iri: String,
    /// `None` in a [withdrawal](Revision::is_withdrawal).
    pub body: Option<BTreeMap<u64, Value>>,
    /// The objects that a withdrawn Relationship or Property has named, so that
    /// their nodes can tell that the withdrawal concerns them. It says nothing
    /// about them. Empty in any other revision.
    pub withdrawn_from: BTreeSet<Destination>,
    /// Revision ID: SHA-256 of the whole encoded revision, signature included.
    pub id: Digest,
    /// The exact signed bytes, retained for READ results and offline replicas.
    pub bytes: Vec<u8>,
}

impl Revision {
    /// Serializes and signs a revision that has a state, as the object's owner.
    pub fn sign(
        owner: &SigningIdentity,
        object: Destination,
        parent: Option<Digest>,
        type_iri: &str,
        body: BTreeMap<u64, Value>,
    ) -> Result<Self> {
        Self::seal(owner, object, parent, type_iri, Some(body), BTreeSet::new())
    }

    /// Serializes and signs the withdrawal of an object whose head is `parent`.
    /// `withdrawn_from` holds the objects that a Relationship or Property has
    /// named, and is empty for any other type.
    pub fn sign_withdrawal(
        owner: &SigningIdentity,
        object: Destination,
        parent: Digest,
        type_iri: &str,
        withdrawn_from: BTreeSet<Destination>,
    ) -> Result<Self> {
        Self::seal(owner, object, Some(parent), type_iri, None, withdrawn_from)
    }

    fn seal(
        owner: &SigningIdentity,
        object: Destination,
        parent: Option<Digest>,
        type_iri: &str,
        body: Option<BTreeMap<u64, Value>>,
        withdrawn_from: BTreeSet<Destination>,
    ) -> Result<Self> {
        let type_iri = type_iri.to_owned();
        let mut revision =
            Self { object, parent, type_iri, body, withdrawn_from, id: [0; 32], bytes: Vec::new() };
        revision.check_content()?;
        let fields = revision.fields();
        let signature = owner.sign(&signed_bytes(&fields));
        revision.bytes = encode(fields, &signature);
        if revision.bytes.len() > MAX_REVISION {
            return Err(RdoError::LimitExceeded);
        }
        revision.id = sha256(&revision.bytes);
        Ok(revision)
    }

    /// Decodes a revision and verifies it against the resolved owner Identity.
    pub fn verify(bytes: &[u8], owner: &PublicIdentity) -> Result<Self> {
        let (revision, signature) = Self::decode(bytes)?;
        owner.verify(&signed_bytes(&revision.fields()), &signature)?;
        revision.check_content()?;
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
        let (body, withdrawn_from) = match body {
            Value::Null => (None, BTreeSet::new()),
            Value::Array(named) => (None, decode_named(named)?),
            state => (Some(state.into_map()?), BTreeSet::new()),
        };
        let revision = Self {
            object: object.into_fixed()?,
            parent: parent.into_nullable(Value::into_fixed)?,
            type_iri: type_iri.into_text()?,
            body,
            withdrawn_from,
            id: sha256(bytes),
            bytes: bytes.to_vec(),
        };
        Ok((revision, signature.into_fixed()?))
    }

    /// Signs the revision that replaces this one. Refused once this one is a
    /// withdrawal.
    pub fn successor(&self, owner: &SigningIdentity, body: BTreeMap<u64, Value>) -> Result<Self> {
        if self.is_withdrawal() {
            return Err(RdoError::InvalidRevision(WITHDRAWN));
        }
        Self::sign(owner, self.object, Some(self.id), &self.type_iri, body)
    }

    /// Signs the withdrawal that ends an object with these accepted revisions,
    /// oldest first. It names every object that they name. If those are more
    /// than [`MAX_NAMED`], it names the ones that were named last.
    pub fn withdrawal(owner: &SigningIdentity, history: &[Revision]) -> Result<Self> {
        let head = history.last().ok_or(RdoError::InvalidRevision("history is empty"))?;
        if head.is_withdrawal() {
            return Err(RdoError::InvalidRevision(WITHDRAWN));
        }
        let mut named = BTreeSet::new();
        for revision in history.iter().rev() {
            if collect_named_into(&mut named, revision, MAX_NAMED) {
                break;
            }
        }
        Self::withdrawal_with_targets(owner, head, named)
    }

    /// Signs the withdrawal of `head` using targets already collected from
    /// history (newest-first, up to [`MAX_NAMED`]).
    pub(crate) fn withdrawal_with_targets(
        owner: &SigningIdentity,
        head: &Revision,
        named: BTreeSet<Destination>,
    ) -> Result<Self> {
        if head.is_withdrawal() {
            return Err(RdoError::InvalidRevision(WITHDRAWN));
        }
        Self::sign_withdrawal(owner, head.object, head.id, &head.type_iri, named)
    }

    /// The objects that this revision names: the ends of a Relationship or
    /// Property, or those that its withdrawal lists.
    pub fn named(&self) -> BTreeSet<Destination> {
        let ends = self.relation().map(|relation| relation.ends());
        let ends = ends.into_iter().flat_map(|(source, other)| [Some(source), other]);
        ends.flatten().chain(self.withdrawn_from.iter().copied()).collect()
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

    /// Object, parent, type and body, as they are signed.
    fn fields(&self) -> [Value; 4] {
        let bytes = |object: &Destination| Value::Bytes(object.to_vec());
        [
            bytes(&self.object),
            self.parent.map_or(Value::Null, |parent| Value::Bytes(parent.to_vec())),
            Value::Text(self.type_iri.clone()),
            match &self.body {
                Some(body) => Value::Map(body.clone()),
                None if self.withdrawn_from.is_empty() => Value::Null,
                None => Value::Array(self.withdrawn_from.iter().map(bytes).collect()),
            },
        ]
    }

    /// Structural checks for a withdrawal and the M3 base types. Other types
    /// (Object, Class and M2 types such as the RPP Package) only need a
    /// uint-keyed map here; their own profiles validate the body.
    fn check_content(&self) -> Result<()> {
        if let Some(body) = &self.body {
            return Relation::decode(&self.type_iri, body).map(drop);
        }
        if self.parent.is_none() {
            return Err(RdoError::InvalidRevision("a withdrawal must name its predecessor"));
        }
        match (is_relation(&self.type_iri), self.withdrawn_from.is_empty()) {
            (true, true) => Err(NAMES_NOTHING),
            (false, false) => Err(RdoError::InvalidRevision(
                "only the withdrawal of a Relationship or Property names objects",
            )),
            _ => Ok(()),
        }
    }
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

/// Inserts destinations named by `revision` (in sorted `BTreeSet` order) into
/// `named`, stopping once `named.len() == limit`. Returns `true` when full.
pub(crate) fn collect_named_into(
    named: &mut BTreeSet<Destination>,
    revision: &Revision,
    limit: usize,
) -> bool {
    for object in revision.named() {
        if named.len() >= limit {
            return true;
        }
        named.insert(object);
    }
    named.len() >= limit
}

/// The list in the withdrawal of a Relationship or Property.
fn decode_named(items: Vec<Value>) -> Result<BTreeSet<Destination>> {
    if items.is_empty() {
        return Err(NAMES_NOTHING);
    }
    let mut named = BTreeSet::new();
    for item in items {
        let object: Destination = item.into_fixed()?;
        if named.last().is_some_and(|last| *last >= object) {
            return Err(RdoError::Noncanonical("objects of a withdrawal repeat or are unsorted"));
        }
        named.insert(object);
    }
    Ok(named)
}
