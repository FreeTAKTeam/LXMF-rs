//! RNS adapter (feature `rns`): resolve an object from its Destination alone,
//! and serve or call owner operations on `/rdo/1/op` over identified Links.
//!
//! [`object`] registers, resolves and opens binding v2 objects, and
//! [`records`] serves and fetches many of them over one Link. [`references`]
//! finds what names an object, and [`offers`] tells other nodes about it.
//! [`register_object`] and [`resolve_object`] are for the legacy binding v1.
//! Service and calls are the same for both.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};
use std::time::Duration;

use rns_transport::destination::link::{Link, LinkEvent, LinkStatus};
use rns_transport::destination::{
    DestinationAnnounce, DestinationDesc, DestinationName, SingleInputDestination,
};
use rns_transport::hash::AddressHash;
use rns_transport::identity::{Identity, PrivateIdentity};
use rns_transport::transport::{SendPacketOutcome, Transport};
use tokio::sync::{broadcast, Mutex, Notify, Semaphore};

use crate::error::{RdoError, Result};
use crate::identity::{Destination, PublicIdentity};
use crate::lookup::{self, ObjectBinding, Token};
use crate::object::ObjectIdentity;
use crate::owner::{
    OpResult, Owner, Policy, Request, Status, MAX_LIFETIME, MAX_MESSAGE, REQUEST_PATH,
};
use crate::record::{self, Record};
use crate::revision::Revision;
use crate::store::StoreError;

/// `[time, path_hash, data]` around a `MAX_MESSAGE` byte string: array header,
/// float64, bin8 path hash, bin32 header.
const REQUEST_ENVELOPE: usize = 1 + 9 + (2 + 16) + 5;
/// Transfer size of a full `/rdo/1/op` request Resource, the size the transport
/// checks before it accepts one: a 4-byte random prefix, padded to the next
/// 16-byte AES block, plus the Link token's IV and HMAC. A sender compresses
/// only when that is smaller, so no valid request is larger.
const MAX_REQUEST_TRANSFER: usize = ((4 + REQUEST_ENVELOPE + MAX_MESSAGE) / 16 + 1) * 16 + 16 + 32;

/// Pause between the path requests of one lookup.
const PATH_RETRY: Duration = Duration::from_secs(2);

mod lazy;
pub mod object;
pub mod offers;
pub mod records;
pub mod references;
mod requests;

use lazy::{AcquireOutcome, LazyOwnerCache};
pub use lazy::{
    KeyError, KeyProvider, LazyOwnerConfig, OwnerMemoryStats, RdoDestinationResolver,
    DEFAULT_MAX_ACTIVE_OWNERS, DEFAULT_MAX_CHANGED_QUEUE,
};

use requests::{exchange, link_ends, request_data, respond, Inbound};

/// Requests in progress at once, each on one blocking thread. Further requests
/// wait in the transport's event queue.
const MAX_IN_PROGRESS: usize = 32;

/// Clock in UTC Unix seconds.
pub type Clock = fn() -> u64;

pub fn system_clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// `rdo` / `object.<hex token>`, the name a legacy v1 owner registers.
pub fn object_name(token: &Token) -> DestinationName {
    DestinationName::new(lookup::APP_NAME, &lookup::object_aspect(token))
}

pub fn public_identity(identity: &Identity) -> PublicIdentity {
    let mut bytes = [0u8; 64];
    bytes[..32].copy_from_slice(identity.public_key_bytes());
    bytes[32..].copy_from_slice(identity.verifying_key_bytes());
    PublicIdentity(bytes)
}

fn transport_error(context: &str, error: impl std::fmt::Debug) -> RdoError {
    RdoError::Transport(format!("{context}: {error:?}"))
}

fn destination_bytes(hash: &AddressHash) -> Destination {
    hash.as_slice().try_into().unwrap_or([0; 16])
}

fn lock<T>(mutex: &StdMutex<T>) -> MutexGuard<'_, T> {
    // An owner accepts a revision only after its store has it; a poisoned guard
    // holds valid state.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Registers an owned legacy v1 object on the transport, so path responses carry the
/// signed `CBOR([1, token])` app data. Announce the returned Destination with
/// [`lookup::announce_app_data`] as well. Requests advertised above the
/// 64 KiB message limit are refused before they are received.
pub async fn register_object(
    transport: &Transport,
    owner: &PrivateIdentity,
    token: &Token,
) -> Arc<Mutex<SingleInputDestination>> {
    let destination = register(transport, owner, object_name(token)).await;
    transport
        .set_destination_announce_app_data(&destination, Some(lookup::announce_app_data(token)))
        .await;
    destination
}

/// Registers a Destination that refuses oversized requests on arrival.
async fn register(
    transport: &Transport,
    identity: &PrivateIdentity,
    name: DestinationName,
) -> Arc<Mutex<SingleInputDestination>> {
    let mut destination = SingleInputDestination::new(identity.clone(), name);
    if let Err(error) = destination.set_max_request_size(MAX_REQUEST_TRANSFER) {
        log::error!("rdo: no request size limit on {}: {error:?}", destination.desc.address_hash);
    }
    transport.register_destination(destination).await
}

/// Serves `/rdo/1/op` for every registered owned object. Requests for one
/// object run one at a time; different objects only share their store.
pub struct OwnerService {
    transport: Arc<Transport>,
    owners: StdMutex<HashMap<Destination, Arc<StdMutex<Owner>>>>,
    lazy: Option<Arc<LazyOwnerCache>>,
    in_progress: Arc<Semaphore>,
    changed: Arc<Changed>,
    policy: Arc<dyn Policy + Send + Sync>,
    clock: Clock,
}

/// Objects with a new head since an [`offers::Outbox`] last looked. Bounded by
/// `max_len`; additional distinct changes set `overflowed = true`.
struct ChangedInner {
    objects: BTreeSet<Destination>,
    overflowed: bool,
    max_len: usize,
}

struct Changed {
    inner: StdMutex<ChangedInner>,
    added: Notify,
}

impl Changed {
    fn new(max_len: usize) -> Self {
        Self {
            inner: StdMutex::new(ChangedInner {
                objects: BTreeSet::new(),
                overflowed: false,
                max_len,
            }),
            added: Notify::new(),
        }
    }

    fn record(&self, destination: Destination) {
        let mut inner = lock(&self.inner);
        if inner.objects.contains(&destination) {
            return;
        }
        if inner.objects.len() >= inner.max_len {
            inner.overflowed = true;
            drop(inner);
            self.added.notify_one();
            return;
        }
        inner.objects.insert(destination);
        drop(inner);
        self.added.notify_one();
    }

    fn take(&self) -> BTreeSet<Destination> {
        let mut inner = lock(&self.inner);
        inner.overflowed = false;
        std::mem::take(&mut inner.objects)
    }

    fn is_empty_and_not_overflowed(&self) -> bool {
        let inner = lock(&self.inner);
        inner.objects.is_empty() && !inner.overflowed
    }

    fn snapshot(&self) -> (usize, bool) {
        let inner = lock(&self.inner);
        (inner.objects.len(), inner.overflowed)
    }
}

impl OwnerService {
    pub fn new(
        transport: Arc<Transport>,
        policy: Arc<dyn Policy + Send + Sync>,
        clock: Clock,
    ) -> Self {
        let in_progress = Arc::new(Semaphore::new(MAX_IN_PROGRESS));
        let (owners, changed) =
            (StdMutex::default(), Arc::new(Changed::new(DEFAULT_MAX_CHANGED_QUEUE)));
        Self { transport, owners, lazy: None, in_progress, changed, policy, clock }
    }

    /// Creates an [`OwnerService`] that lazily activates owned binding v2 objects
    /// through a hard-capped lease-tracked cache. Pinned owners added via
    /// [`Self::add`] continue to be served alongside lazy objects.
    pub fn with_lazy(
        transport: Arc<Transport>,
        policy: Arc<dyn Policy + Send + Sync>,
        clock: Clock,
        config: LazyOwnerConfig,
    ) -> Self {
        let in_progress = Arc::new(Semaphore::new(MAX_IN_PROGRESS));
        let max_changed = config.max_changed_queue;
        let lazy = Some(Arc::new(LazyOwnerCache::new(config)));
        let (owners, changed) = (StdMutex::default(), Arc::new(Changed::new(max_changed)));
        Self { transport, owners, lazy, in_progress, changed, policy, clock }
    }

    pub fn add(&self, owner: Owner) {
        lock(&self.owners).insert(owner.object(), Arc::new(StdMutex::new(owner)));
    }

    /// The pinned owner of `object`, e.g. to inspect its committed history. It
    /// stays locked while a request on that object waits for the disk. Lazily
    /// cached owners are never returned here.
    pub fn owner(&self, object: &Destination) -> Option<Arc<StdMutex<Owner>>> {
        lock(&self.owners).get(object).cloned()
    }

    /// Point-in-time residency, lease, cache, and queue metrics.
    pub fn memory_stats(&self) -> OwnerMemoryStats {
        let pinned: Vec<Arc<StdMutex<Owner>>> = lock(&self.owners).values().cloned().collect();
        let pinned_owners = pinned.len();
        let mut pinned_revs = 0usize;
        let mut pinned_bytes = 0usize;
        for owner in pinned {
            let guard = lock(&owner);
            pinned_revs += guard.resident_revisions();
            pinned_bytes += guard.resident_revision_bytes();
        }
        let (changed_queue_len, changed_overflowed) = self.changed.snapshot();
        match &self.lazy {
            Some(lazy) => {
                let cache = lazy.stats();
                OwnerMemoryStats {
                    pinned_owners,
                    lazy_active_owners: cache.lazy_active_owners,
                    live_owner_leases: cache.live_owner_leases,
                    resident_revisions: pinned_revs + cache.resident_revisions,
                    resident_revision_bytes: pinned_bytes + cache.resident_revision_bytes,
                    changed_queue_len,
                    changed_overflowed,
                    singleflight_coalesced: cache.singleflight_coalesced,
                    owner_evictions: cache.owner_evictions,
                    overload_drops: cache.overload_drops,
                    cold_hits: cache.cold_hits,
                    warm_hits: cache.warm_hits,
                }
            }
            None => OwnerMemoryStats {
                pinned_owners,
                resident_revisions: pinned_revs,
                resident_revision_bytes: pinned_bytes,
                changed_queue_len,
                changed_overflowed,
                ..OwnerMemoryStats::default()
            },
        }
    }

    /// Keyless check whether `object` is a locally owned binding v2 object
    /// (pinned or present with a key in the bounded owner store). Never consults
    /// `KeyProvider` or replicas.
    pub(super) fn admits_v2(&self, object: &Destination) -> bool {
        if let Some(owner) = self.owner(object) {
            return lock(&owner).is_object_identity();
        }
        let Some(lazy) = &self.lazy else { return false };
        match lazy.store().exists(object) {
            Ok(true) => {}
            _ => return false,
        }
        matches!(lazy.store().load_window(object, 1), Ok(Some(window)) if window.key.is_some())
    }

    /// Keyless check whether `object` is locally owned (pinned or in `rdo_objects`).
    pub(super) fn is_owned_local(&self, object: &Destination) -> bool {
        if self.owner(object).is_some() {
            return true;
        }
        self.lazy.as_ref().is_some_and(|lazy| matches!(lazy.store().exists(object), Ok(true)))
    }

    /// Keyless encoded head record for a locally owned binding v2 object in the
    /// bounded store (`rdo_objects` only, never `rdo_replicas`).
    pub(super) fn owned_head_record_encoded(
        &self,
        object: &Destination,
    ) -> Result<Option<Vec<u8>>> {
        let Some(lazy) = &self.lazy else { return Ok(None) };
        if !lazy.store().exists(object)? {
            return Ok(None);
        }
        let Some(window) = lazy.store().load_window(object, 1)? else {
            return Ok(None);
        };
        let Some(key) = window.key else {
            return Ok(None);
        };
        if ObjectIdentity::new(key).destination() != *object {
            return Err(
                StoreError::Corrupt("stored object key does not match destination".into()).into()
            );
        }
        let Some(head_bytes) = window.revisions.last() else {
            return Err(StoreError::Corrupt("window is empty".into()).into());
        };
        Ok(Some(record::encode(&key, head_bytes, window.statement.as_deref())))
    }

    /// Keyless head [`Record`] for a locally owned binding v2 object.
    pub(super) fn owned_head_record(&self, object: &Destination) -> Result<Option<Record>> {
        let Some(encoded) = self.owned_head_record_encoded(object)? else {
            return Ok(None);
        };
        Record::accept(&encoded, object).map(Some)
    }

    /// Keyless metadata `(public_key, statement)` for a locally owned binding v2 object.
    pub(super) fn owned_record_meta(
        &self,
        object: &Destination,
    ) -> Result<Option<(PublicIdentity, Option<Vec<u8>>)>> {
        let Some(lazy) = &self.lazy else { return Ok(None) };
        if !lazy.store().exists(object)? {
            return Ok(None);
        }
        let Some(window) = lazy.store().load_window(object, 1)? else {
            return Ok(None);
        };
        let Some(key) = window.key else {
            return Ok(None);
        };
        if ObjectIdentity::new(key).destination() != *object {
            return Err(
                StoreError::Corrupt("stored object key does not match destination".into()).into()
            );
        }
        Ok(Some((key, window.statement)))
    }

    /// Keyless recipient calculation from the head (and predecessor) in the
    /// bounded store, without invoking [`KeyProvider`] or hydrating an [`Owner`].
    pub(super) fn owned_recipients(&self, object: &Destination) -> Option<BTreeSet<Destination>> {
        if let Some(owner) = self.owner(object) {
            let owner = lock(&owner);
            if !owner.is_object_identity() {
                return None;
            }
            return Some(crate::offers::recipients(owner.history()));
        }
        let lazy = self.lazy.as_ref()?;
        if !matches!(lazy.store().exists(object), Ok(true)) {
            return None;
        }
        let window = lazy.store().load_window(object, 2).ok()??;
        let key = window.key?;
        let identity = ObjectIdentity::new(key);
        if identity.destination() != *object {
            return None;
        }
        let revisions: Vec<Revision> = window
            .revisions
            .iter()
            .map(|bytes| identity.verify_revision(bytes))
            .collect::<Result<_>>()
            .ok()?;
        Some(crate::offers::recipients(&revisions))
    }

    /// Loads one page of records from the bounded store for lagging-replica catch-up.
    pub(super) fn load_records_page(
        &self,
        object: &Destination,
        key: &PublicIdentity,
        statement: Option<&[u8]>,
        from_seq: u64,
        limit: usize,
    ) -> Result<Vec<(u64, Record)>> {
        let Some(lazy) = &self.lazy else { return Ok(Vec::new()) };
        let rows = lazy.store().load_records_page(object, from_seq, limit)?;
        rows.into_iter()
            .map(|(seq, bytes)| {
                let encoded = record::encode(key, &bytes, statement);
                let rec = Record::accept(&encoded, object)?;
                Ok((seq, rec))
            })
            .collect()
    }

    /// Waits until a request has changed an object since the last
    /// [`offers::Outbox::deliver`].
    pub async fn changed(&self) {
        while self.changed.is_empty_and_not_overflowed() {
            self.changed.added.notified().await;
        }
    }

    fn take_changed(&self) -> BTreeSet<Destination> {
        self.changed.take()
    }

    /// Runs until the transport's event channels close. A request up to the
    /// Link MDU arrives as a packet, a larger one as a Resource.
    pub async fn run(&self) -> Result<()> {
        let mut inbound = Inbound::subscribe(&self.transport);
        loop {
            let request = inbound.next().await?;
            self.handle(request.link_id, request.request_id, &request.packed).await;
        }
    }

    async fn handle(&self, link_id: AddressHash, request_id: Vec<u8>, packed: &[u8]) {
        let Some(request) = request_data(packed, REQUEST_PATH) else { return };
        let Some((destination, peer)) = link_ends(&self.transport, &link_id).await else { return };
        if let Some(owner) = self.owner(&destination) {
            let Ok(permit) = self.in_progress.clone().acquire_owned().await else { return };
            let (policy, clock) = (self.policy.clone(), self.clock);
            let (transport, changed) = (self.transport.clone(), self.changed.clone());
            tokio::spawn(async move {
                let _permit = permit;
                // Signing and the store's disk I/O block; keep them off the runtime.
                let handled = tokio::task::spawn_blocking(move || {
                    let mut owner = lock(&owner);
                    let head = owner.head().id;
                    let result =
                        owner.handle(peer.as_ref(), &destination, &request, clock(), &*policy);
                    if owner.head().id != head {
                        changed.record(destination);
                    }
                    result
                });
                match handled.await {
                    Ok(Some(result)) => respond(&transport, link_id, request_id, result).await,
                    Ok(None) => {}
                    Err(error) => log::error!("rdo: request on link {link_id} failed: {error}"),
                }
            });
            return;
        }

        let Some(lazy) = self.lazy.clone() else { return };
        // Preserve existing drop semantics for unidentified or malformed requests.
        let Some(peer_id) = peer.as_ref() else { return };
        let Ok(decoded) = Request::decode(&request) else { return };
        // Lazy owners are always binding v2 objects. Authorize BEFORE calling store or keys.
        let allowed = match decoded.op {
            1 => self.policy.may_propose(peer_id, &destination),
            2 => self.policy.may_withdraw(peer_id, &destination),
            _ => self.policy.may_read(peer_id, &destination),
        };
        if !allowed {
            let denied = OpResult {
                id: decoded.id,
                status: Status::NotAuthorized,
                version: None,
                value: None,
            }
            .encode();
            respond(&self.transport, link_id, request_id, denied).await;
            return;
        }
        let now = (self.clock)();
        let fresh = now < decoded.expires && decoded.expires <= now.saturating_add(MAX_LIFETIME);
        if !fresh || decoded.object != destination {
            let rejected =
                OpResult { id: decoded.id, status: Status::Rejected, version: None, value: None }
                    .encode();
            respond(&self.transport, link_id, request_id, rejected).await;
            return;
        }

        let Ok(permit) = self.in_progress.clone().acquire_owned().await else { return };
        let policy = self.policy.clone();
        let (transport, changed) = (self.transport.clone(), self.changed.clone());
        let req_id = decoded.id;
        tokio::spawn(async move {
            let _permit = permit;
            // Key lookup, owner opening, signing, and store I/O block; keep them off the runtime.
            let handled = tokio::task::spawn_blocking(move || match lazy.acquire(destination) {
                AcquireOutcome::Leased(lease) => {
                    let (result, revs, bytes, head_changed) = {
                        let mut owner = lock(lease.owner());
                        let head = owner.head().id;
                        let result =
                            owner.handle(peer.as_ref(), &destination, &request, now, &*policy);
                        (
                            result,
                            owner.resident_revisions(),
                            owner.resident_revision_bytes(),
                            owner.head().id != head,
                        )
                    };
                    lease.update_residency(revs, bytes);
                    if head_changed {
                        changed.record(destination);
                    }
                    result
                }
                AcquireOutcome::NotFound => None,
                AcquireOutcome::Overloaded => Some(
                    OpResult { id: req_id, status: Status::Error, version: None, value: None }
                        .encode(),
                ),
                AcquireOutcome::Failed(error) => {
                    log::error!(
                        "rdo: lazy owner activation for {} failed: {error}",
                        AddressHash::new(destination)
                    );
                    Some(
                        OpResult { id: req_id, status: Status::Error, version: None, value: None }
                            .encode(),
                    )
                }
            });
            match handled.await {
                Ok(Some(result)) => respond(&transport, link_id, request_id, result).await,
                Ok(None) => {}
                Err(error) => log::error!("rdo: request on link {link_id} failed: {error}"),
            }
        });
    }
}

/// Starting from only the wanted Destination: requests its path and binds
/// the first signed announce for it whose token and Identity reconstruct it
/// under the legacy binding v1.
pub async fn resolve_object(
    transport: &Transport,
    wanted: &Destination,
    timeout: Duration,
) -> Result<(ObjectBinding, DestinationDesc)> {
    resolve(transport, wanted, timeout, |key, app_data| lookup::bind(key, wanted, app_data, wanted))
        .await
}

/// `bind` decides whether an announce for `wanted`, already validated by RNS,
/// satisfies the caller's binding. A binding known from an earlier announce is
/// returned at once if there is a path, and otherwise if none is found in time.
async fn resolve<B>(
    transport: &Transport,
    wanted: &Destination,
    timeout: Duration,
    bind: impl Fn(PublicIdentity, &[u8]) -> Result<B>,
) -> Result<(B, DestinationDesc)> {
    let mut announces = transport.recv_announces().await;
    // `new_from_slice` hashes its input; the Destination is used as-is.
    let hash = AddressHash::new(*wanted);
    // The announce may have arrived before the caller learned the
    // Destination (it races the reply that names it); use it if cached.
    let mut cached = None;
    if let Some(packet) = transport.cached_announce(&hash).await {
        if let Ok(info) = DestinationAnnounce::validate(&packet) {
            let desc = info.destination.desc;
            match bind(public_identity(&desc.identity), info.app_data) {
                Ok(binding) => cached = Some((binding, desc)),
                Err(error) => log::warn!("rdo: cached announce for {hash} refused: {error}"),
            }
        }
    }
    // The cache outlives the path. Without one, a Link to the object could
    // never open, and nothing else would ask for the path again.
    if transport.has_path(&hash).await {
        if let Some(found) = cached.take() {
            return Ok(found);
        }
    }
    let answered = tokio::time::timeout(timeout, async {
        // The first tick fires at once and sends the first request.
        let mut retry = tokio::time::interval(PATH_RETRY);
        loop {
            tokio::select! {
                event = announces.recv() => {
                    let event = match event {
                        Ok(event) => event,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => {
                            return Err(RdoError::Transport("announce events closed".into()));
                        }
                    };
                    let desc = event.destination.lock().await.desc;
                    if desc.address_hash != hash {
                        continue;
                    }
                    match bind(public_identity(&desc.identity), event.app_data.as_slice()) {
                        Ok(binding) => return Ok((binding, desc)),
                        Err(error) => log::warn!("rdo: announce for {hash} refused: {error}"),
                    }
                }
                _ = retry.tick() => {
                    transport.request_path(&hash, None, None).await;
                    // Mining a stamp can outlast the interval; pause after it.
                    retry.reset();
                }
            }
        }
    })
    .await;
    match (answered, cached) {
        (Ok(answer), _) => answer,
        // Still a valid binding, for a caller that only needs the key.
        (Err(_), Some(found)) => Ok(found),
        (Err(_), None) => Err(RdoError::Transport("path or announce timed out".into())),
    }
}

/// Opens a Link to a resolved object and identifies with `me`.
pub async fn open_object_link(
    transport: &Transport,
    me: &PrivateIdentity,
    object: DestinationDesc,
    timeout: Duration,
) -> Result<Arc<Mutex<Link>>> {
    let mut events = transport.out_link_events();
    let link = transport.link(object).await;
    let (link_id, active) = {
        let guard = link.lock().await;
        (*guard.id(), guard.status() == LinkStatus::Active)
    };
    // `link` reuses an already active Link to the same Destination.
    if !active {
        if let Err(error) = wait_active(&mut events, link_id, timeout).await {
            // `link` would hand out this one again until its own timeout.
            if let Err(error) = transport.teardown_link(&link).await {
                log::debug!("rdo: unanswered link {link_id} dropped without notice: {error:?}");
            }
            return Err(error);
        }
    }
    let identify = {
        let guard = link.lock().await;
        guard
            .identify_packet(&guard.identify_payload(me))
            .map_err(|e| transport_error("identify", e))?
    };
    let outcome = transport.send_link_packet_on_bound_iface(&link, identify).await;
    if !matches!(outcome, SendPacketOutcome::SentDirect | SendPacketOutcome::SentBroadcast) {
        return Err(RdoError::Transport("could not identify on link".into()));
    }
    Ok(link)
}

async fn wait_active(
    events: &mut broadcast::Receiver<rns_transport::destination::link::LinkEventData>,
    link_id: AddressHash,
    timeout: Duration,
) -> Result<()> {
    tokio::time::timeout(timeout, async {
        loop {
            match events.recv().await {
                Ok(event) if event.id == link_id && matches!(event.event, LinkEvent::Activated) => {
                    return Ok(());
                }
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => {
                    return Err(RdoError::Transport("link events closed".into()));
                }
            }
        }
    })
    .await
    .map_err(|_| RdoError::Transport("link establishment timed out".into()))?
}

/// Sends one owner operation on an identified Link and decodes the result.
pub async fn call(
    transport: &Transport,
    link: &Arc<Mutex<Link>>,
    request: &Request,
    timeout: Duration,
) -> Result<OpResult> {
    let bytes = exchange(transport, link, REQUEST_PATH, request.encode(), timeout).await?;
    let result = OpResult::decode(&bytes)?;
    if result.id != request.id {
        return Err(RdoError::Malformed("result does not echo the request ID"));
    }
    Ok(result)
}
