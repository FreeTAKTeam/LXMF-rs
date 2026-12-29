//! One identity talking to objects: resolve by hash, Link, and every request.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand_core::{OsRng, RngCore};
use rdo_core::cbor::Value;
use rdo_core::references::Query;
use rdo_core::rns::offers::offer;
use rdo_core::rns::references::ReferenceLookup;
use rdo_core::rns::{call, object, system_clock};
use rdo_core::{Digest, ObjectIdentity, OpResult, Record, Request, Revision, Status};
use rns_transport::destination::link::{unpack_response_envelope, Link};
use rns_transport::identity::PrivateIdentity;
use rns_transport::transport::Transport;
use tokio::sync::Mutex;

use crate::manifest::Id;
use crate::Res;

/// A lookup that a relay dropped takes up to 30 s to be let through again.
const TIMEOUT: Duration = Duration::from_secs(40);
/// Request lifetime. An owner refuses more than 300 s by its own clock, so this
/// leaves 70 s for a clock that is behind.
const LIFETIME: u64 = 230;

pub type Body = BTreeMap<u64, Value>;

pub struct Caller {
    pub transport: Arc<Transport>,
    pub me: PrivateIdentity,
    pub timeout: Duration,
}

/// An open Link to one object.
pub struct Session<'a> {
    caller: &'a Caller,
    object: ObjectIdentity,
    link: Arc<Mutex<Link>>,
}

impl Caller {
    pub fn new(transport: Arc<Transport>, me: PrivateIdentity) -> Self {
        Self { transport, me, timeout: TIMEOUT }
    }

    pub async fn resolve(&self, id: Id) -> Res<ObjectIdentity> {
        Ok(object::resolve(&self.transport, &id.0, self.timeout).await?)
    }

    pub async fn open(&self, object: ObjectIdentity) -> Res<Session<'_>> {
        let link = object::open_link(&self.transport, &self.me, &object, self.timeout).await?;
        Ok(Session { caller: self, object, link })
    }

    pub async fn connect(&self, id: Id) -> Res<Session<'_>> {
        self.open(self.resolve(id).await?).await
    }

    /// The object's current signed revision, from its owner.
    pub async fn read(&self, id: Id) -> Res<Revision> {
        let session = self.connect(id).await?;
        let read = session.read().await;
        session.close().await;
        read
    }

    /// Proposes `body` against the current head.
    pub async fn change(&self, id: Id, body: Body) -> Res<OpResult> {
        let session = self.connect(id).await?;
        let head = session.read().await?.id;
        let result = session.call(&propose(id, head, body)).await;
        session.close().await;
        result
    }

    /// Proposes the content the object already has: harmless if it were let
    /// through, and enough to see whether it would be.
    pub async fn repeat_content(&self, id: Id) -> Res<Status> {
        let body = self.read(id).await?.body.ok_or("the object is withdrawn")?;
        Ok(self.change(id, body).await?.status)
    }
}

impl Session<'_> {
    pub fn caller(&self) -> &Caller {
        self.caller
    }

    pub fn link(&self) -> &Arc<Mutex<Link>> {
        &self.link
    }

    pub async fn call(&self, request: &Request) -> Res<OpResult> {
        Ok(call(&self.caller.transport, &self.link, request, self.caller.timeout).await?)
    }

    pub async fn read(&self) -> Res<Revision> {
        let request = Request::read(random_id(), self.object.destination(), expires());
        let result = self.call(&request).await?;
        let (Status::Applied, Some(bytes)) = (result.status, result.value) else {
            return Err(format!("READ answered {:?}", result.status).into());
        };
        let revision = self.object.verify_revision(&bytes)?;
        if Some(revision.id) != result.version {
            return Err("READ answered with another version than its revision".into());
        }
        Ok(revision)
    }

    /// Everything that this node returns for `query`, over all its pages.
    pub async fn lookup(&self, query: Query) -> Res<Vec<Record>> {
        lookup(self.caller, &self.link, query).await
    }

    /// Whether the node keeps each of `records`.
    pub async fn offer(&self, records: &[Record]) -> Res<Vec<bool>> {
        Ok(offer(&self.caller.transport, &self.link, records, self.caller.timeout).await?)
    }

    pub async fn close(self) {
        // A Link that is already gone needs no closing.
        if let Err(error) = self.caller.transport.teardown_link(&self.link).await {
            log::debug!("closing a link: {error:?}");
        }
    }
}

pub async fn lookup(caller: &Caller, link: &Arc<Mutex<Link>>, query: Query) -> Res<Vec<Record>> {
    let (mut lookup, mut found) = (ReferenceLookup::new(query), Vec::new());
    while let Some(page) = lookup.next(&caller.transport, link, caller.timeout).await? {
        if page.ignored > 0 {
            return Err(format!("{} records do not answer the lookup", page.ignored).into());
        }
        found.extend(page.records);
    }
    Ok(found)
}

/// Sends any request bytes and returns the bytes that answer them.
pub async fn exchange(
    caller: &Caller,
    link: &Arc<Mutex<Link>>,
    path: &str,
    request: Vec<u8>,
) -> Res<Vec<u8>> {
    let fail = |error| format!("request: {error:?}");
    let payload = Link::request_payload(path, rmpv::Value::Binary(request)).map_err(fail)?;
    let (transport, timeout) = (&caller.transport, caller.timeout);
    let mut receipt =
        transport.send_request_on_link(link, payload, timeout, None).await.map_err(fail)?;
    let response = tokio::time::timeout(timeout, receipt.wait())
        .await
        .map_err(|_| "no answer to a request")?
        .map_err(|error| format!("request: {error:?}"))?;
    let (_, value) = unpack_response_envelope(&response.data).map_err(fail)?;
    Ok(value.as_slice().ok_or("the answer is not bytes")?.to_vec())
}

pub fn propose(id: Id, expected: Digest, body: Body) -> Request {
    Request::propose(random_id(), id.0, expected, body, expires())
}

pub fn random_id() -> [u8; 16] {
    let mut id = [0; 16];
    OsRng.fill_bytes(&mut id);
    id
}

pub fn expires() -> u64 {
    system_clock() + LIFETIME
}

/// Runs `step` and says how long it took.
pub async fn timed<T>(step: impl std::future::Future<Output = T>) -> (T, Duration) {
    let started = Instant::now();
    let value = step.await;
    (value, started.elapsed())
}
