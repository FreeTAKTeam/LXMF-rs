//! Offers on Link request path `/rdo/1/offer`: records handed to a node that
//! may want to answer lookups with them. Repeating an offer is harmless, so it
//! has no request ID, expiry or replay state.

use std::collections::BTreeSet;

use crate::batch::versioned_array;
use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{Destination, PublicIdentity};
use crate::owner::{Policy, MAX_MESSAGE};
use crate::record::Record;
use crate::references::references;
use crate::revision::Revision;
use crate::store::{RecordStore, StoreResult, Terms};

/// Native RNS Link request path for offers.
pub const OFFER_PATH: &str = "/rdo/1/offer";
/// Most records in one request.
pub const MAX_OFFER: usize = 1024;

/// Array and version bytes, and the longest array head a request needs.
const REQUEST_HEAD: usize = 2 + 3;
/// Longest byte-string head of a record.
const ENTRY_HEAD: usize = 3;

/// Encodes `[1, records]` for the first of `records`, as many as one request
/// holds, and returns their number. One always fits.
pub fn encode_request(records: &[Record]) -> Result<(usize, Vec<u8>)> {
    let mut size = REQUEST_HEAD;
    let mut entries = Vec::new();
    for record in records.iter().take(MAX_OFFER) {
        let record = record.encode();
        size += ENTRY_HEAD + record.len();
        if size > MAX_MESSAGE {
            break;
        }
        entries.push(Value::Bytes(record));
    }
    if entries.is_empty() {
        return Err(RdoError::Malformed("offer has no record"));
    }
    Ok((entries.len(), encode(entries)))
}

/// The encoded records of a request, not yet checked.
pub fn decode_request(bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
    let records = versioned_array(bytes, false)?;
    if records.is_empty() {
        return Err(RdoError::Malformed("offer has no record"));
    }
    if records.len() > MAX_OFFER {
        return Err(RdoError::LimitExceeded);
    }
    records.into_iter().map(Value::into_bytes).collect()
}

/// Handles one offer from the authenticated Link initiator: verifies each
/// record and lets `store` decide which to keep. `terms` receives the identity
/// hash of the sender. `Ok(None)` means drop: unidentified or undecodable. A
/// sender that the policy does not accept gets the answer that nothing was
/// kept, and its records are not looked at.
pub fn answer(
    initiator: Option<&PublicIdentity>,
    bytes: &[u8],
    policy: &dyn Policy,
    store: &dyn RecordStore,
    terms: impl FnOnce(Destination) -> Terms,
) -> StoreResult<Option<Vec<u8>>> {
    let Some(sender) = initiator else { return Ok(None) };
    let Ok(offered) = decode_request(bytes) else { return Ok(None) };
    let mut answers = vec![false; offered.len()];
    if policy.may_offer(sender) {
        let (positions, records): (Vec<usize>, Vec<Record>) = offered
            .iter()
            .enumerate()
            .filter_map(|(position, bytes)| Some((position, Record::accept_any(bytes).ok()?)))
            .unzip();
        let kept = store.keep(&records, &terms(sender.hash()))?;
        positions.into_iter().zip(kept).for_each(|(position, kept)| answers[position] = kept);
    }
    Ok(Some(encode(answers.into_iter().map(|kept| Value::Uint(u64::from(!kept))).collect())))
}

/// Checks a result for `count` offered records. An entry is true if the node
/// holds that revision or a later one. That is not agreement with the record.
pub fn check_result(count: usize, bytes: &[u8]) -> Result<Vec<bool>> {
    let answers = versioned_array(bytes, false)?;
    if answers.len() != count {
        return Err(RdoError::Malformed("offer result does not fit its request"));
    }
    answers
        .iter()
        .map(|answer| match answer.as_uint()? {
            0 => Ok(true),
            1 => Ok(false),
            _ => Err(RdoError::Malformed("unknown offer answer")),
        })
        .collect()
}

/// The objects whose nodes should hear of the head of this accepted chain. For
/// a change these are the objects that the head and its predecessor name. A
/// withdrawal names none itself, so it goes to every object ever named.
pub fn recipients(history: &[Revision]) -> BTreeSet<Destination> {
    let withdrawn = history.last().is_some_and(Revision::is_withdrawal);
    let revisions = if withdrawn { history.len() } else { 2 };
    let named = history.iter().rev().take(revisions).flat_map(references);
    named.map(|entry| entry.target).collect()
}

fn encode(items: Vec<Value>) -> Vec<u8> {
    cbor::encode(&Value::Array(vec![Value::Uint(1), Value::Array(items)]))
}
