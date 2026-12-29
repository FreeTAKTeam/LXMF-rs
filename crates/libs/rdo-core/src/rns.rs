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
use crate::owner::{OpResult, Owner, Policy, Request, MAX_MESSAGE, REQUEST_PATH};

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

pub mod object;
pub mod offers;
pub mod records;
pub mod references;
mod requests;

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
    in_progress: Arc<Semaphore>,
    changed: Arc<Changed>,
    policy: Arc<dyn Policy + Send + Sync>,
    clock: Clock,
}

/// Objects with a new head since an [`offers::Outbox`] last looked. At most one
/// entry per owned object, also if nothing ever takes them.
#[derive(Default)]
struct Changed {
    objects: StdMutex<BTreeSet<Destination>>,
    added: Notify,
}

impl OwnerService {
    pub fn new(
        transport: Arc<Transport>,
        policy: Arc<dyn Policy + Send + Sync>,
        clock: Clock,
    ) -> Self {
        let in_progress = Arc::new(Semaphore::new(MAX_IN_PROGRESS));
        let (owners, changed) = (StdMutex::default(), Arc::default());
        Self { transport, owners, in_progress, changed, policy, clock }
    }

    pub fn add(&self, owner: Owner) {
        lock(&self.owners).insert(owner.object(), Arc::new(StdMutex::new(owner)));
    }

    /// The owner of `object`, e.g. to inspect its committed history. It stays
    /// locked while a request on that object waits for the disk.
    pub fn owner(&self, object: &Destination) -> Option<Arc<StdMutex<Owner>>> {
        lock(&self.owners).get(object).cloned()
    }

    /// Waits until a request has changed an object since the last
    /// [`offers::Outbox::deliver`].
    pub async fn changed(&self) {
        while lock(&self.changed.objects).is_empty() {
            self.changed.added.notified().await;
        }
    }

    fn take_changed(&self) -> BTreeSet<Destination> {
        std::mem::take(&mut lock(&self.changed.objects))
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
        let Some(owner) = self.owner(&destination) else { return };
        let Ok(permit) = self.in_progress.clone().acquire_owned().await else { return };
        let (policy, clock) = (self.policy.clone(), self.clock);
        let (transport, changed) = (self.transport.clone(), self.changed.clone());
        tokio::spawn(async move {
            let _permit = permit;
            // Signing and the store's disk I/O block; keep them off the runtime.
            let handled = tokio::task::spawn_blocking(move || {
                let mut owner = lock(&owner);
                let head = owner.head().id;
                let result = owner.handle(peer.as_ref(), &destination, &request, clock(), &*policy);
                if owner.head().id != head {
                    lock(&changed.objects).insert(destination);
                    changed.added.notify_one();
                }
                result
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
