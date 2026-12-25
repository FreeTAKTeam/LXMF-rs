//! Batch reads on Link request path `/rdo/1/batch`: the records of many
//! objects over one Link. A batch changes nothing, so it has no request ID,
//! expiry or replay state.

use std::collections::HashSet;

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{Destination, PublicIdentity};
use crate::owner::{Policy, MAX_MESSAGE};
use crate::record::{Record, MAX_RECORD};

/// Native RNS Link request path for batch reads.
pub const BATCH_PATH: &str = "/rdo/1/batch";
pub const MAX_BATCH_OBJECTS: usize = 1024;

/// Array and version bytes, and the longest array head a result needs.
const RESULT_HEAD: usize = 2 + 3;
/// Longest byte-string head of a record.
const ENTRY_HEAD: usize = 3;
// A node must always be able to answer the first entry.
const _: () = assert!(RESULT_HEAD + ENTRY_HEAD + MAX_RECORD <= MAX_MESSAGE);

/// Encodes `[1, objects]`. Refuses no, too many or repeated objects, which a
/// node would drop without an answer.
pub fn encode_request(objects: &[Destination]) -> Result<Vec<u8>> {
    check_objects(objects)?;
    let objects = objects.iter().map(|object| Value::Bytes(object.to_vec())).collect();
    Ok(cbor::encode(&Value::Array(vec![Value::Uint(1), Value::Array(objects)])))
}

pub fn decode_request(bytes: &[u8]) -> Result<Vec<Destination>> {
    let objects = versioned_array(bytes, false)?
        .into_iter()
        .map(Value::into_fixed)
        .collect::<Result<Vec<Destination>>>()?;
    check_objects(&objects)?;
    Ok(objects)
}

fn check_objects(objects: &[Destination]) -> Result<()> {
    if objects.is_empty() {
        return Err(RdoError::Malformed("batch names no object"));
    }
    if objects.len() > MAX_BATCH_OBJECTS {
        return Err(RdoError::LimitExceeded);
    }
    let mut seen = HashSet::with_capacity(objects.len());
    if !objects.iter().all(|object| seen.insert(object)) {
        return Err(RdoError::Malformed("batch repeats an object"));
    }
    Ok(())
}

/// Answers one request from the authenticated Link initiator. `None` means
/// drop: unidentified or undecodable. `record` returns the encoded record
/// held for an object. It is asked only for objects the initiator may read,
/// and every reason not to supply one gives the same null.
pub fn answer(
    initiator: Option<&PublicIdentity>,
    bytes: &[u8],
    policy: &dyn Policy,
    mut record: impl FnMut(&Destination) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let initiator = initiator?;
    let objects = decode_request(bytes).ok()?;
    let mut entries = Vec::new();
    let mut size = RESULT_HEAD;
    for object in &objects {
        let supplied = policy.may_read(initiator, object).then(|| record(object)).flatten();
        let entry = supplied.filter(|record| record.len() <= MAX_RECORD);
        size += entry.as_ref().map_or(1, |record| ENTRY_HEAD + record.len());
        if size > MAX_MESSAGE {
            break;
        }
        entries.push(entry.map_or(Value::Null, Value::Bytes));
    }
    Some(cbor::encode(&Value::Array(vec![Value::Uint(1), Value::Array(entries)])))
}

/// What a batch read found for one object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Record(Box<Record>),
    /// The node does not supply this record to this requester. That says
    /// nothing about whether the object exists.
    NotSupplied,
    /// The node sent something that is not a valid record of this object.
    Invalid(RdoError),
}

/// Checks a result against the request it answers, entry by entry. The
/// outcomes cover the first objects of `asked`; the node did not consider the
/// others, which have to be asked for again. One bad record does not fail the
/// rest. This verifies one signature per record.
pub fn check_result(asked: &[Destination], bytes: &[u8]) -> Result<Vec<Outcome>> {
    let entries = versioned_array(bytes, true)?;
    if entries.is_empty() || entries.len() > asked.len() {
        return Err(RdoError::Malformed("batch result does not fit its request"));
    }
    Ok(entries
        .into_iter()
        .zip(asked)
        .map(|(entry, object)| match entry {
            Value::Null => Outcome::NotSupplied,
            entry => match entry.into_bytes().and_then(|bytes| Record::accept(&bytes, object)) {
                Ok(record) => Outcome::Record(Box::new(record)),
                Err(error) => Outcome::Invalid(error),
            },
        })
        .collect())
}

/// The array in `[1, array]`, the shape of batch and offer messages.
pub(crate) fn versioned_array(bytes: &[u8], allow_null: bool) -> Result<Vec<Value>> {
    let items = cbor::decode(bytes, MAX_MESSAGE, allow_null)?.into_array()?;
    let [version, entries]: [Value; 2] =
        items.try_into().map_err(|_| RdoError::Malformed("message must have two items"))?;
    if version.as_uint()? != 1 {
        return Err(RdoError::UnsupportedVersion(version.as_uint()?));
    }
    entries.into_array()
}
