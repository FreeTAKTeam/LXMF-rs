//! Owner operations on Link request path `/rdo/1/op`: READ, PROPOSE and WITHDRAW
//! with single-owner commits and duplicate-request replay.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::{Destination, Digest, PublicIdentity, SigningIdentity};
use crate::object::ObjectIdentity;
use crate::revision::{Revision, MAX_NAMED};
use crate::statement::OwnerStatement;
use crate::store::{
    BoundedOwnerStore, Commit, MemoryStore, OwnerStore, Replay, ReplayKey, StoreError, StoreResult,
};

/// Native RNS Link request path for owner operations.
pub const REQUEST_PATH: &str = "/rdo/1/op";
/// Default number of most-recent revisions kept resident in windowed mode.
pub const DEFAULT_HISTORY_WINDOW: usize = 2;
/// Whole request/result limit.
pub const MAX_MESSAGE: usize = 64 * 1024;
/// Longest accepted request lifetime, in seconds.
pub const MAX_LIFETIME: u64 = 300;
/// Times one request is decided again after another owner committed first.
const COMMIT_ATTEMPTS: usize = 3;

pub type RequestId = [u8; 16];

/// RDO result status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Read,
    Propose,
    Withdraw,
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
    fn bare(id: RequestId, status: Status) -> Self {
        Self { id, status, version: None, value: None }
    }

    fn applied(id: RequestId, revision: &Revision) -> Self {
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

/// The owner's access policy, applied to the authenticated Link initiator and
/// the object whose Link carried the request. Applications keep their own rules
/// (mission, team) behind this trait.
pub trait Policy {
    fn may_read(&self, initiator: &PublicIdentity, object: &Destination) -> bool;
    fn may_propose(&self, initiator: &PublicIdentity, object: &Destination) -> bool;
    /// Whether the caller may end the object for good. The right to propose
    /// changes does not include it.
    fn may_withdraw(&self, _initiator: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
    /// Whether a lookup of `named` may return `record`, which names it. Override
    /// this for records that others offered: by offering one, its owner lets the
    /// node show it to whoever may read the object it names.
    fn may_read_reference(
        &self,
        initiator: &PublicIdentity,
        record: &Destination,
        _named: &Destination,
    ) -> bool {
        self.may_read(initiator, record)
    }
    /// Whether to keep records that `sender` offers. It need not own them: each
    /// record is checked on its own.
    fn may_offer(&self, _sender: &PublicIdentity) -> bool {
        false
    }
}

enum OwnerBackend {
    Full(Arc<dyn OwnerStore>),
    Window { store: Arc<dyn BoundedOwnerStore>, cap: usize },
}

impl OwnerBackend {
    fn as_store(&self) -> &dyn OwnerStore {
        match self {
            Self::Full(store) => &**store,
            Self::Window { store, .. } => &**store,
        }
    }
}

/// The single owner of one object: its accepted history, backed by a store
/// that also keeps the replay records.
pub struct Owner {
    identity: SigningIdentity,
    history: Vec<Revision>,
    statement: Option<OwnerStatement>,
    store: OwnerBackend,
}

impl Owner {
    /// Starts from an accepted chain (genesis first), verifying every link.
    /// History and replay records stay in memory.
    ///
    /// Legacy binding v1: one Identity may own many objects, so the object is
    /// not compared with the key. Use [`Owner::for_object`] for binding v2.
    pub fn new(identity: SigningIdentity, history: Vec<Revision>) -> Result<Self> {
        Self::create(identity, history, Arc::new(MemoryStore::default()))
    }

    /// Like [`Self::new`], and publishes the chain to `store` as a new object.
    pub fn create(
        identity: SigningIdentity,
        history: Vec<Revision>,
        store: Arc<dyn OwnerStore>,
    ) -> Result<Self> {
        check_links(&history)?;
        for revision in &history {
            Revision::verify(&revision.bytes, &identity.public())?;
        }
        let key = identity.public();
        let object = history[0].object;
        let is_v2 = ObjectIdentity::new(key).destination() == object;
        store.create(&object, is_v2.then_some(&key), &history)?;
        Ok(Self { identity, history, statement: None, store: OwnerBackend::Full(store) })
    }

    /// Reopens an object from `store`, verifying its chain as [`Self::new`]
    /// does. Stored state that is missing or does not verify is an error.
    pub fn open(
        identity: SigningIdentity,
        object: &Destination,
        store: Arc<dyn OwnerStore>,
    ) -> Result<Self> {
        let (history, statement) = load(&*store, &identity.public(), object)?;
        Ok(Self { identity, history, statement, store: OwnerBackend::Full(store) })
    }

    pub(crate) fn from_window(
        identity: SigningIdentity,
        store: Arc<dyn BoundedOwnerStore>,
        window: usize,
    ) -> Result<Self> {
        let object = ObjectIdentity::new(identity.public()).destination();
        let (history, statement) = load_window(&*store, &identity.public(), &object, window)?;
        Ok(Self {
            identity,
            history,
            statement,
            store: OwnerBackend::Window { store, cap: window },
        })
    }

    pub fn object(&self) -> Destination {
        self.head().object
    }

    /// The public half of the Identity that signs for this object.
    pub fn key(&self) -> PublicIdentity {
        self.identity.public()
    }

    pub fn head(&self) -> &Revision {
        self.history.last().expect("history is never empty")
    }

    /// Accepted revisions currently kept in memory, oldest first. Full-history
    /// owners retain every revision; windowed owners keep at most the last `window`.
    pub fn history(&self) -> &[Revision] {
        &self.history
    }

    /// Whether this owner keeps only a bounded suffix of its revision history.
    pub fn is_windowed(&self) -> bool {
        matches!(self.store, OwnerBackend::Window { .. })
    }

    /// Number of revisions currently held in memory.
    pub fn resident_revisions(&self) -> usize {
        self.history.len()
    }

    /// Total encoded byte length of revisions currently held in memory.
    pub fn resident_revision_bytes(&self) -> usize {
        self.history.iter().map(|revision| revision.bytes.len()).sum()
    }

    /// The owner statement that [`Owner::record`] carries.
    pub fn statement(&self) -> Option<&OwnerStatement> {
        self.statement.as_ref()
    }

    /// Attaches an owner statement to this object's record, or removes it. The
    /// store keeps it. Attach one only if everyone who may read the object may
    /// learn who owns it: those who received it keep it after it is removed.
    pub fn set_statement(&mut self, statement: Option<OwnerStatement>) -> Result<()> {
        if statement.as_ref().is_some_and(|statement| statement.object() != self.object()) {
            return Err(RdoError::InvalidStatement("it is about another object"));
        }
        self.store
            .as_store()
            .set_statement(&self.object(), statement.as_ref().map(OwnerStatement::as_bytes))?;
        self.statement = statement;
        Ok(())
    }

    /// Withdrawal belongs to binding v2; for v1 op 2 is unassigned.
    pub(crate) fn is_object_identity(&self) -> bool {
        ObjectIdentity::new(self.key()).destination() == self.object()
    }

    /// Serves one request from the authenticated Link initiator received on
    /// `link_destination`. `None` means drop: undecodable or unidentified.
    /// Blocks until the store has made the result durable. ERROR means that it
    /// could not; the caller should READ before it proposes again.
    pub fn handle(
        &mut self,
        initiator: Option<&PublicIdentity>,
        link_destination: &Destination,
        bytes: &[u8],
        now: u64,
        policy: &dyn Policy,
    ) -> Option<Vec<u8>> {
        let initiator = initiator?;
        let request = Request::decode(bytes).ok()?;

        // Judge the object this Link reaches, not the one the request claims:
        // naming another object must not reveal the caller's rights over it.
        let allowed = match request.op {
            1 => policy.may_propose(initiator, link_destination),
            2 if self.is_object_identity() => policy.may_withdraw(initiator, link_destination),
            _ => policy.may_read(initiator, link_destination),
        };
        if !allowed {
            return Some(OpResult::bare(request.id, Status::NotAuthorized).encode());
        }
        // Not admitted, so not recorded: every retry gets the same check, and
        // a far-off expiry cannot hold replay storage.
        let fresh = now < request.expires && request.expires <= now.saturating_add(MAX_LIFETIME);
        if !fresh || request.object != *link_destination || request.object != self.object() {
            return Some(OpResult::bare(request.id, Status::Rejected).encode());
        }
        let key = ReplayKey { initiator: initiator.hash(), object: self.object(), id: request.id };
        let result = self.answer(key, &request, bytes, now).unwrap_or_else(|error| {
            let object: String = key.object.iter().map(|byte| format!("{byte:02x}")).collect();
            log::error!("rdo: request on object {object} not committed: {error}");
            OpResult::bare(request.id, Status::Error)
        });
        Some(result.encode())
    }

    /// Returns the retained result, or decides and commits a new one.
    fn answer(
        &mut self,
        key: ReplayKey,
        request: &Request,
        bytes: &[u8],
        now: u64,
    ) -> Result<OpResult> {
        for _ in 0..COMMIT_ATTEMPTS {
            if let Some(replay) = self.store.as_store().replay(&key, now)? {
                if replay.request != bytes {
                    return Ok(OpResult::bare(request.id, Status::Rejected));
                }
                return self.retained(request.id, &replay);
            }
            let (result, successor) = match self.decide(request) {
                Ok(decided) => decided,
                Err(StoreError::Conflict) => {
                    self.reload()?;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            let replay = Replay {
                request: bytes.to_vec(),
                status: result.status,
                version: result.version,
                expires: request.expires,
            };
            let commit = Commit {
                key,
                expected: self.head().id,
                successor: successor.as_ref(),
                replay: &replay,
            };
            match self.store.as_store().commit(&commit, now) {
                Ok(()) => {
                    if let Some(next) = successor {
                        self.history.push(next);
                        if let OwnerBackend::Window { cap, .. } = self.store {
                            if self.history.len() > cap {
                                let excess = self.history.len() - cap;
                                self.history.drain(..excess);
                            }
                        }
                    }
                    return Ok(result);
                }
                // Another owner was first, or an earlier commit that failed
                // here had reached the disk after all.
                Err(StoreError::Conflict) => self.reload()?,
                Err(error) => return Err(error.into()),
            }
        }
        Err(StoreError::Conflict.into())
    }

    fn reload(&mut self) -> Result<()> {
        match &self.store {
            OwnerBackend::Full(store) => {
                (self.history, self.statement) =
                    load(&**store, &self.identity.public(), &self.object())?;
            }
            OwnerBackend::Window { store, cap } => {
                (self.history, self.statement) =
                    load_window(&**store, &self.identity.public(), &self.object(), *cap)?;
            }
        }
        Ok(())
    }

    fn retained(&mut self, id: RequestId, replay: &Replay) -> Result<OpResult> {
        let (status, version) = (replay.status, replay.version);
        let value = match (status, version) {
            (Status::Applied, Some(version)) => {
                if let Some(applied) = self.history.iter().rfind(|revision| revision.id == version)
                {
                    Some(applied.bytes.clone())
                } else {
                    match &self.store {
                        OwnerBackend::Full(_) => {
                            // Another owner of the same store may have committed it.
                            self.reload()?;
                            let applied =
                                self.history.iter().rfind(|revision| revision.id == version);
                            let missing =
                                || StoreError::Corrupt("retained result names no revision".into());
                            Some(applied.ok_or_else(missing)?.bytes.clone())
                        }
                        OwnerBackend::Window { store, .. } => {
                            let bytes = store.load_revision(&self.object(), &version)?.ok_or_else(
                                || StoreError::Corrupt("retained result names no revision".into()),
                            )?;
                            let identity = ObjectIdentity::new(self.identity.public());
                            let revision = identity.verify_revision(&bytes)?;
                            if revision.id != version {
                                return Err(StoreError::Corrupt(
                                    "stored revision bytes do not match retained revision ID"
                                        .into(),
                                )
                                .into());
                            }
                            Some(bytes)
                        }
                    }
                }
            }
            (Status::Applied, None) => {
                return Err(StoreError::Corrupt("APPLIED result without version".into()).into());
            }
            _ => None,
        };
        Ok(OpResult { id, status, version, value })
    }

    /// The result for an admitted request and, if it changes the object, the
    /// signed successor. Nothing is accepted before the store has both.
    fn decide(&self, request: &Request) -> StoreResult<(OpResult, Option<Revision>)> {
        let head = self.head();
        let (expected, body) = match (request.op, request.expected, &request.args) {
            (0, None, None) => return Ok((OpResult::applied(request.id, head), None)),
            (1, Some(expected), Some(body)) => (expected, Some(body)),
            (2, Some(expected), None) if self.is_object_identity() => (expected, None),
            _ => return Ok((OpResult::bare(request.id, Status::Rejected), None)),
        };
        if expected != head.id {
            let stale =
                OpResult { version: Some(head.id), ..OpResult::bare(request.id, Status::Stale) };
            return Ok((stale, None));
        }
        let next = match body {
            Some(body) => head.successor(&self.identity, body.clone()),
            None => {
                if head.is_withdrawal() {
                    return Ok((OpResult::bare(request.id, Status::Rejected), None));
                }
                match &self.store {
                    OwnerBackend::Full(_) => Revision::withdrawal(&self.identity, &self.history),
                    OwnerBackend::Window { store, .. } => {
                        let targets =
                            store.withdrawal_targets(&self.object(), &head.id, MAX_NAMED)?;
                        let named: BTreeSet<Destination> = targets.into_iter().collect();
                        Revision::withdrawal_with_targets(&self.identity, head, named)
                    }
                }
            }
        };
        match next {
            Ok(next) => Ok((OpResult::applied(request.id, &next), Some(next))),
            Err(_) => Ok((OpResult::bare(request.id, Status::Rejected), None)),
        }
    }
}

fn check_links(history: &[Revision]) -> Result<()> {
    let Some(genesis) = history.first() else {
        return Err(RdoError::InvalidRevision("history is empty"));
    };
    if genesis.parent.is_some() {
        return Err(RdoError::InvalidRevision("history must start at genesis"));
    }
    for pair in history.windows(2) {
        pair[0].check_successor(&pair[1])?;
    }
    Ok(())
}

fn load(
    store: &dyn OwnerStore,
    owner: &PublicIdentity,
    object: &Destination,
) -> Result<(Vec<Revision>, Option<OwnerStatement>)> {
    let chain = store.load(object)?;
    let history =
        chain.revisions.iter().map(|b| Revision::verify(b, owner)).collect::<Result<Vec<_>>>()?;
    check_links(&history)?;
    if history[0].object != *object || history.last().map(|head| head.id) != Some(chain.head) {
        return Err(StoreError::Corrupt("revisions do not end at the recorded head".into()).into());
    }
    let identity = ObjectIdentity::new(*owner);
    if chain.key.is_none() && identity.destination() == *object {
        store.set_key(object, owner)?;
    }
    let statement =
        chain.statement.map(|bytes| OwnerStatement::accept(&bytes, &identity)).transpose()?;
    Ok((history, statement))
}

fn load_window(
    store: &dyn BoundedOwnerStore,
    owner: &PublicIdentity,
    object: &Destination,
    window: usize,
) -> Result<(Vec<Revision>, Option<OwnerStatement>)> {
    if window == 0 {
        return Err(StoreError::Failed("history window must be at least 1".into()).into());
    }
    let loaded = store.load_window(object, window)?.ok_or(StoreError::UnknownObject)?;
    let len = loaded.revisions.len();
    if len == 0 {
        return Err(StoreError::Corrupt("window is empty".into()).into());
    }
    if len > window {
        return Err(StoreError::Corrupt("window exceeds requested bound".into()).into());
    }
    let identity = ObjectIdentity::new(*owner);
    let history =
        loaded.revisions.iter().map(|b| identity.verify_revision(b)).collect::<Result<Vec<_>>>()?;
    let min_head_seq = (len - 1) as u64;
    if loaded.head_seq < min_head_seq {
        return Err(
            StoreError::Corrupt("window head_seq is smaller than window length".into()).into()
        );
    }
    let reaches_genesis = loaded.head_seq == min_head_seq;
    if len < window && !reaches_genesis {
        return Err(StoreError::Corrupt("short window does not reach genesis".into()).into());
    }
    if reaches_genesis && history[0].parent.is_some() {
        return Err(RdoError::InvalidRevision(
            "window reaches genesis but first revision has a parent",
        ));
    }
    if !reaches_genesis && history[0].parent.is_none() {
        return Err(StoreError::Corrupt("genesis revision appears past seq 0".into()).into());
    }
    for pair in history.windows(2) {
        pair[0].check_successor(&pair[1])?;
    }
    if history.last().map(|head| head.id) != Some(loaded.head) {
        return Err(StoreError::Corrupt("revisions do not end at the recorded head".into()).into());
    }
    if loaded.key.is_none() {
        store.set_key(object, owner)?;
    }
    let statement =
        loaded.statement.map(|bytes| OwnerStatement::accept(&bytes, &identity)).transpose()?;
    Ok((history, statement))
}
