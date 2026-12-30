//! Lookups on Link request path `/rdo/1/references`: which Relationships and
//! Properties name an object. Like a batch read it changes nothing, so it has
//! no request ID, expiry or replay state.

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{Destination, PublicIdentity};
use crate::owner::{Policy, MAX_MESSAGE};
use crate::record::{Record, MAX_RECORD};
use crate::relation::{valid_role, Property, PropertyValue, Relation, Relationship};
use crate::revision::Revision;
use crate::store::{RecordStore, StoreResult};

/// Native RNS Link request path for lookups.
pub const REFERENCES_PATH: &str = "/rdo/1/references";
/// Most records in one result.
pub const MAX_REFERENCES: usize = 1024;

/// The ends at which a record can name an object. [`Query::ends`] is a sum.
pub const RELATIONSHIP_SOURCE: u8 = 1;
pub const RELATIONSHIP_DESTINATION: u8 = 2;
pub const PROPERTY_SOURCE: u8 = 4;
pub const PROPERTY_VALUE: u8 = 8;
pub const ANY_END: u8 = 15;

/// Array and version bytes, the longest array head a result needs, and `next`.
const RESULT_HEAD: usize = 2 + 3 + 17;
/// Longest byte-string head of a record.
const ENTRY_HEAD: usize = 3;
// A node must always be able to return the first match.
const _: () = assert!(RESULT_HEAD + ENTRY_HEAD + MAX_RECORD <= MAX_MESSAGE);
/// RDO IDs taken from the index at a time while one result is filled.
const INDEX_STEP: usize = 256;

/// Which records to return for one object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub object: Destination,
    /// Where a record names `object`: a sum of the ends above.
    pub ends: u8,
    /// The specialized type of the Relationship or Property.
    pub kind: Option<String>,
    /// The role of `object` itself, not of the other end. Only Relationships
    /// have roles.
    pub role: Option<String>,
    /// Only records with a greater RDO ID.
    pub after: Option<Destination>,
}

impl Query {
    /// Every record that names `object`.
    pub fn new(object: Destination) -> Self {
        Self { object, ends: ANY_END, kind: None, role: None, after: None }
    }

    /// `[1, object, ends, type, role, after]`. Refuses a query that a node
    /// would drop without an answer.
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.check()?;
        let text = |text: &Option<String>| text.clone().map_or(Value::Null, Value::Text);
        Ok(cbor::encode(&Value::Array(vec![
            Value::Uint(1),
            Value::Bytes(self.object.to_vec()),
            Value::Uint(self.ends.into()),
            text(&self.kind),
            text(&self.role),
            self.after.map_or(Value::Null, |after| Value::Bytes(after.to_vec())),
        ])))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let items = cbor::decode(bytes, MAX_MESSAGE, true)?.into_array()?;
        let [version, object, ends, kind, role, after]: [Value; 6] =
            items.try_into().map_err(|_| RdoError::Malformed("lookup must have six items"))?;
        if version.as_uint()? != 1 {
            return Err(RdoError::UnsupportedVersion(version.as_uint()?));
        }
        let query = Self {
            object: object.into_fixed()?,
            ends: u8::try_from(ends.as_uint()?).map_err(|_| BAD_ENDS)?,
            kind: kind.into_nullable(Value::into_text)?,
            role: role.into_nullable(Value::into_text)?,
            after: after.into_nullable(Value::into_fixed)?,
        };
        query.check()?;
        Ok(query)
    }

    fn check(&self) -> Result<()> {
        if self.ends == 0 || self.ends > ANY_END {
            return Err(BAD_ENDS);
        }
        if self.role.as_deref().is_some_and(|role| !valid_role(role)) {
            return Err(RdoError::Malformed("role must have 1 to 128 bytes"));
        }
        if self.kind.as_ref().is_some_and(|kind| kind.len() > cbor::MAX_TEXT_BYTES) {
            return Err(RdoError::LimitExceeded);
        }
        Ok(())
    }

    /// Whether `revision` is an answer to this query, whatever `after` says.
    fn selects(&self, revision: &Revision) -> bool {
        references(revision)
            .iter()
            .any(|reference| reference.target == self.object && reference.matches(self))
    }
}

const BAD_ENDS: RdoError = RdoError::Malformed("lookup must name ends 1 to 15");

/// How one record names one object: the row of an index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reference {
    pub target: Destination,
    /// Sum of the ends at which `target` stands.
    pub ends: u8,
    pub kind: Box<str>,
    /// The role of `target` as a source and as a destination.
    pub source_role: Option<Box<str>>,
    pub destination_role: Option<Box<str>>,
}

impl Reference {
    /// One and the same end has to satisfy both `ends` and `role`.
    pub fn matches(&self, query: &Query) -> bool {
        if query.kind.as_deref().is_some_and(|kind| kind != &*self.kind) {
            return false;
        }
        let ends = self.ends & query.ends;
        let Some(role) = query.role.as_deref() else { return ends != 0 };
        (ends & RELATIONSHIP_SOURCE != 0 && self.source_role.as_deref() == Some(role))
            || (ends & RELATIONSHIP_DESTINATION != 0
                && self.destination_role.as_deref() == Some(role))
    }
}

/// One entry for each object that an accepted head names. An object at both
/// ends has one entry with both. A withdrawal has none, although it lists objects.
pub(crate) fn references(head: &Revision) -> Vec<Reference> {
    let entry = |target, ends, kind: &str| Reference {
        target,
        ends,
        kind: kind.into(),
        source_role: None,
        destination_role: None,
    };
    let (mut source, other) = match head.relation() {
        None => return Vec::new(),
        Some(Relation::Relationship(relationship)) => {
            let Relationship { source, kind, destination, source_role, destination_role } =
                relationship;
            let mut from = entry(source, RELATIONSHIP_SOURCE, &kind);
            from.source_role = source_role.map(Into::into);
            let mut to = entry(destination, RELATIONSHIP_DESTINATION, &kind);
            to.destination_role = destination_role.map(Into::into);
            (from, Some(to))
        }
        Some(Relation::Property(Property { source, kind, value })) => {
            let other = match value {
                PropertyValue::Reference(object) => Some(entry(object, PROPERTY_VALUE, &kind)),
                PropertyValue::Literal { .. } => None,
            };
            (entry(source, PROPERTY_SOURCE, &kind), other)
        }
    };
    match other {
        Some(other) if other.target == source.target => {
            source.ends |= other.ends;
            source.destination_role = other.destination_role;
            vec![source]
        }
        Some(other) => vec![source, other],
        None => vec![source],
    }
}

/// Answers one lookup from the authenticated Link initiator with the records
/// in `store` that it may read, at most `most` of them (up to
/// [`MAX_REFERENCES`]). `Ok(None)` means drop: unidentified or undecodable.
/// Nothing tells the initiator that a record was left out.
pub fn answer(
    initiator: Option<&PublicIdentity>,
    bytes: &[u8],
    policy: &dyn Policy,
    store: &dyn RecordStore,
    most: usize,
) -> StoreResult<Option<Vec<u8>>> {
    let Some(initiator) = initiator else { return Ok(None) };
    let Ok(mut query) = Query::decode(bytes) else { return Ok(None) };
    let most = most.clamp(1, MAX_REFERENCES);
    let mut records = Vec::new();
    let mut size = RESULT_HEAD;
    let mut last = None;
    let next = 'filled: loop {
        let found = store.referring(&query, INDEX_STEP)?;
        for object in &found {
            if !policy.may_read_reference(initiator, object, &query.object) {
                continue;
            }
            // It may have been changed or withdrawn since the index was read.
            let Some(record) = store.matching_record(&query, object)? else { continue };
            size += ENTRY_HEAD + record.len();
            if records.len() == most || size > MAX_MESSAGE {
                break 'filled last;
            }
            records.push(Value::Bytes(record));
            last = Some(*object);
        }
        if found.len() < INDEX_STEP {
            break None;
        }
        query.after = found.last().copied();
    };
    let next = next.map_or(Value::Null, |next: Destination| Value::Bytes(next.to_vec()));
    Ok(Some(cbor::encode(&Value::Array(vec![Value::Uint(1), Value::Array(records), next]))))
}

/// One checked lookup result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Records that match, in increasing order of their RDO ID.
    pub records: Vec<Record>,
    /// Entries left out because they are not valid records, do not match the
    /// request or are out of order.
    pub ignored: usize,
    /// Set as [`Query::after`] this gives the next page. `None` on the last.
    pub next: Option<Destination>,
}

/// Checks a result against the query it answers. This verifies one signature
/// per record, and two more for an owner statement.
///
/// The records are never all there are: the node knows only what it was
/// offered, and does not say what it withholds.
pub fn check_result(query: &Query, bytes: &[u8]) -> Result<Page> {
    let items = cbor::decode(bytes, MAX_MESSAGE, true)?.into_array()?;
    let [version, entries, next]: [Value; 3] =
        items.try_into().map_err(|_| RdoError::Malformed("lookup result must have three items"))?;
    if version.as_uint()? != 1 {
        return Err(RdoError::UnsupportedVersion(version.as_uint()?));
    }
    let (entries, next) = (entries.into_array()?, next.into_nullable(Value::into_fixed)?);
    if entries.len() > MAX_REFERENCES {
        return Err(RdoError::LimitExceeded);
    }
    // Otherwise a node could keep a requester asking for ever.
    if next.is_some() && (next <= query.after || entries.is_empty()) {
        return Err(RdoError::Malformed("lookup does not advance"));
    }
    let count = entries.len();
    let mut last = query.after;
    let mut records = Vec::with_capacity(count);
    for entry in entries {
        let record = entry.into_bytes().and_then(|bytes| Record::accept_any(&bytes));
        let Ok(record) = record else { continue };
        let object = Some(record.object().destination());
        if object > last && query.selects(record.revision()) {
            last = object;
            records.push(record);
        }
    }
    Ok(Page { ignored: count - records.len(), records, next })
}
