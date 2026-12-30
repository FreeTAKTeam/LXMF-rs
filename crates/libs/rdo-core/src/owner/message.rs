//! The request and the result of one owner operation.

use std::collections::BTreeMap;

use super::MAX_MESSAGE;
use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{Destination, Digest};
use crate::revision::Revision;

pub type RequestId = [u8; 16];

/// RDO result status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Status {
    Applied = 0,
    Rejected = 1,
    Pending = 2,
    Stale = 3,
    NotAuthorized = 4,
    NotFound = 5,
    Error = 6,
}

impl Status {
    pub fn from_u64(value: u64) -> Result<Self> {
        Ok(match value {
            0 => Self::Applied,
            1 => Self::Rejected,
            2 => Self::Pending,
            3 => Self::Stale,
            4 => Self::NotAuthorized,
            5 => Self::NotFound,
            6 => Self::Error,
            _ => return Err(RdoError::Malformed("unknown result status")),
        })
    }
}

/// `[1, id, object, op, expected, args, expires]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: RequestId,
    pub object: Destination,
    /// Raw operation number; unassigned numbers are rejected by the owner.
    pub op: u64,
    pub expected: Option<Digest>,
    /// Null, or the proposed replacement body map.
    pub args: Option<BTreeMap<u64, Value>>,
    pub expires: u64,
}

impl Request {
    pub fn read(id: RequestId, object: Destination, expires: u64) -> Self {
        Self { id, object, op: 0, expected: None, args: None, expires }
    }

    pub fn propose(
        id: RequestId,
        object: Destination,
        expected: Digest,
        body: BTreeMap<u64, Value>,
        expires: u64,
    ) -> Self {
        Self { id, object, op: 1, expected: Some(expected), args: Some(body), expires }
    }

    /// Asks the owner to withdraw the object for good (binding v2 only).
    pub fn withdraw(id: RequestId, object: Destination, expected: Digest, expires: u64) -> Self {
        Self { id, object, op: 2, expected: Some(expected), args: None, expires }
    }

    pub fn encode(&self) -> Vec<u8> {
        cbor::encode(&Value::Array(vec![
            Value::Uint(1),
            Value::Bytes(self.id.to_vec()),
            Value::Bytes(self.object.to_vec()),
            Value::Uint(self.op),
            self.expected.map_or(Value::Null, |digest| Value::Bytes(digest.to_vec())),
            self.args.clone().map_or(Value::Null, Value::Map),
            Value::Uint(self.expires),
        ]))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let items = cbor::decode(bytes, MAX_MESSAGE, true)?.into_array()?;
        let [version, id, object, op, expected, args, expires]: [Value; 7] =
            items.try_into().map_err(|_| RdoError::Malformed("request must have seven items"))?;
        if version.as_uint()? != 1 {
            return Err(RdoError::UnsupportedVersion(version.as_uint()?));
        }
        Ok(Self {
            id: id.into_fixed()?,
            object: object.into_fixed()?,
            op: op.as_uint()?,
            expected: expected.into_nullable(Value::into_fixed)?,
            args: args.into_nullable(Value::into_map)?,
            expires: expires.as_uint()?,
        })
    }
}

/// `[1, id, status, version, value]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpResult {
    pub id: RequestId,
    pub status: Status,
    pub version: Option<Digest>,
    /// Exact signed revision bytes when specified.
    pub value: Option<Vec<u8>>,
}

impl OpResult {
    pub(super) fn bare(id: RequestId, status: Status) -> Self {
        Self { id, status, version: None, value: None }
    }

    pub(super) fn applied(id: RequestId, revision: &Revision) -> Self {
        Self {
            id,
            status: Status::Applied,
            version: Some(revision.id),
            value: Some(revision.bytes.clone()),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        cbor::encode(&Value::Array(vec![
            Value::Uint(1),
            Value::Bytes(self.id.to_vec()),
            Value::Uint(self.status as u64),
            self.version.map_or(Value::Null, |digest| Value::Bytes(digest.to_vec())),
            self.value.clone().map_or(Value::Null, Value::Bytes),
        ]))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let items = cbor::decode(bytes, MAX_MESSAGE, true)?.into_array()?;
        let [version, id, status, digest, value]: [Value; 5] =
            items.try_into().map_err(|_| RdoError::Malformed("result must have five items"))?;
        if version.as_uint()? != 1 {
            return Err(RdoError::UnsupportedVersion(version.as_uint()?));
        }
        Ok(Self {
            id: id.into_fixed()?,
            status: Status::from_u64(status.as_uint()?)?,
            version: digest.into_nullable(Value::into_fixed)?,
            value: value.into_nullable(Value::into_bytes)?,
        })
    }
}
