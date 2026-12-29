//! One case per process: build the network, drive it, report one JSON row.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand_core::{OsRng, RngCore};
use rdo_core::cbor::Value as Cbor;
use rdo_core::identity::SigningIdentity;
use rdo_core::lookup::{object_destination, Token};
use rdo_core::rns::{
    call, open_object_link, public_identity, register_object, resolve_object, system_clock,
    OwnerService,
};
use rdo_core::{Owner, Policy, PublicIdentity, Request, Revision, Status};
use rns_transport::destination::DestinationName;
use rns_transport::identity::PrivateIdentity;
use rns_transport::transport::{Transport, TransportConfig};
use serde_json::{json, Value};
use tokio::sync::{broadcast, Mutex};

use crate::network::{Network, Node};
use crate::{drops, Case, Mode, Res};

/// `resolve_object` asks again every two seconds.
const RETRY_AFTER: Duration = Duration::from_secs(2);
/// A new interface holds announces above 3 per second. The relays' repeats and
/// one-second release tick brought one a second over that now and then.
const ANNOUNCE_EVERY: Duration = Duration::from_secs(3);

pub async fn run(case: Case) -> Res<Value> {
    if case.mode == Mode::Memory {
        return memory(&case).await;
    }
    drops::install().map_err(|error| error.to_string())?;
    let network = Arc::new(Network::start(&case).await?);
    let service = Arc::new(OwnerService::new(
        network.owner.transport.clone(),
        Arc::new(Anyone),
        system_clock,
    ));
    let mut objects = Vec::with_capacity(case.objects);
    for index in 0..case.objects {
        let object = Object::create(index)?;
        register_object(&network.owner.transport, &object.identity, &object.token).await;
        if case.mode == Mode::Read {
            service.add(object.owner()?);
        }
        objects.push(object);
    }
    if case.mode == Mode::Read {
        tokio::spawn(async move { service.run().await });
    }

    let stop = Arc::new(AtomicBool::new(false));
    let announces = (case.announces > 0)
        .then(|| tokio::spawn(announce_traffic(network.clone(), case.clone(), stop.clone())));
    let cpu = cpu_seconds()?;
    let started = Instant::now();
    let done = drive(&case, &network, Arc::new(objects), stop).await?;
    let total = started.elapsed();
    let cpu = cpu_seconds()? - cpu;
    let announces = match announces {
        Some(task) => task.await??,
        None => Value::Null,
    };

    let mut errors = BTreeMap::<String, usize>::new();
    for error in done.iter().filter_map(|lookup| lookup.error.as_ref()) {
        *errors.entry(error.clone()).or_default() += 1;
    }
    let column =
        |pick: fn(&Done) -> Option<Duration>| percentiles(done.iter().filter_map(pick).collect());
    Ok(json!({
        "asked": case.objects,
        "started": done.len(),
        "ok": done.iter().filter(|lookup| lookup.error.is_none()).count(),
        "resolve": column(|lookup| lookup.resolve),
        "link": column(|lookup| lookup.link),
        "read": column(|lookup| lookup.read),
        "retried": done.iter().filter_map(|l| l.resolve).filter(|t| *t >= RETRY_AFTER).count(),
        "requests": network.client.requests_sent().await,
        "total_s": total.as_secs_f64(),
        "cpu_s": cpu,
        "near": network.near.report().await,
        "far": network.far.report().await,
        "owner": network.owner.report().await,
        "announces": announces,
        "errors": errors,
    }))
}

struct Object {
    identity: PrivateIdentity,
    token: Token,
    destination: [u8; 16],
    genesis: Revision,
}

impl Object {
    /// A Property with its own key pair, about 320 bytes signed.
    fn create(index: usize) -> Res<Self> {
        let identity = PrivateIdentity::new_from_rand(OsRng);
        let mut token = [0; 16];
        OsRng.fill_bytes(&mut token);
        let signer = SigningIdentity::from_private_bytes(&identity.to_private_key_bytes());
        let destination = object_destination(&signer.public(), &token);
        let literal = vec![
            Cbor::Uint(1),
            Cbor::Text("http://www.w3.org/2001/XMLSchema#string".into()),
            Cbor::Text(format!("{index:0>100}")),
        ];
        let body = BTreeMap::from([
            (0, Cbor::Bytes(destination.to_vec())),
            (1, Cbor::Text("urn:bench:text".into())),
            (2, Cbor::Array(literal)),
        ]);
        let kind = "https://freetakteam.github.io/rdo/ontology#Property";
        let genesis = Revision::sign(&signer, destination, None, kind, body)?;
        Ok(Self { identity, token, destination, genesis })
    }

    fn owner(&self) -> Res<Owner> {
        let signer = SigningIdentity::from_private_bytes(&self.identity.to_private_key_bytes());
        Ok(Owner::new(signer, vec![self.genesis.clone()])?)
    }
}

struct Anyone;

impl Policy for Anyone {
    fn may_read(&self, _: &PublicIdentity, _: &rdo_core::Destination) -> bool {
        true
    }
    fn may_propose(&self, _: &PublicIdentity, _: &rdo_core::Destination) -> bool {
        false
    }
}

#[derive(Default)]
struct Done {
    resolve: Option<Duration>,
    link: Option<Duration>,
    read: Option<Duration>,
    error: Option<String>,
}

/// `case.parallel` workers take objects off one list until it is empty, `stop`
/// is set or `case.limit` is over.
async fn drive(
    case: &Case,
    network: &Arc<Network>,
    objects: Arc<Vec<Object>>,
    stop: Arc<AtomicBool>,
) -> Res<Vec<Done>> {
    let next = Arc::new(AtomicUsize::new(0));
    let end = tokio::time::Instant::now() + case.limit;
    let gap = (case.gap_ms > 0)
        .then(|| Arc::new(Mutex::new(tokio::time::interval(Duration::from_millis(case.gap_ms)))));
    let mut workers = Vec::with_capacity(case.parallel);
    for _ in 0..case.parallel {
        let (next, objects, network) = (next.clone(), objects.clone(), network.clone());
        let (case, stop, gap) = (case.clone(), stop.clone(), gap.clone());
        workers.push(tokio::spawn(async move {
            let mut done = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                if let Some(gap) = &gap {
                    gap.lock().await.tick().await;
                }
                let Some(object) = objects.get(next.fetch_add(1, Ordering::Relaxed)) else {
                    break;
                };
                let mut lookup = Done::default();
                let fetched = fetch(&case, &network.client, object, &mut lookup);
                match tokio::time::timeout_at(end, fetched).await {
                    Ok(result) => lookup.error = result.err().map(|error| error.to_string()),
                    Err(_) => {
                        lookup.error = Some("still waiting when the case ended".into());
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                done.push(lookup);
            }
            done
        }));
    }
    let mut all = Vec::with_capacity(objects.len());
    for worker in workers {
        all.extend(worker.await?);
    }
    Ok(all)
}

async fn fetch(case: &Case, client: &Node, object: &Object, done: &mut Done) -> Res<()> {
    let clock = Instant::now();
    let (binding, desc) =
        resolve_object(&client.transport, &object.destination, case.limit).await?;
    done.resolve = Some(clock.elapsed());
    if binding.owner != public_identity(object.identity.as_identity()) {
        return Err("resolved to another owner".into());
    }
    if case.mode != Mode::Read {
        return Ok(());
    }
    let clock = Instant::now();
    let link = open_object_link(&client.transport, &client.identity, desc, case.limit).await?;
    done.link = Some(clock.elapsed());
    let clock = Instant::now();
    let mut id = [0; 16];
    OsRng.fill_bytes(&mut id);
    let request = Request::read(id, object.destination, system_clock() + 60);
    let result = call(&client.transport, &link, &request, case.limit).await?;
    done.read = Some(clock.elapsed());
    let value = result.value.as_deref().ok_or("READ returned no value")?;
    let revision = Revision::verify(value, &binding.owner)?;
    if result.status != Status::Applied || revision.id != object.genesis.id {
        return Err("READ returned another revision".into());
    }
    Ok(())
}

/// A fifth node behind `relay-near` announces a new destination every three
/// seconds; the owner listens. The announces cross both relays in the same direction as
/// the lookups, so the two share each relay's announce budget.
async fn announce_traffic(network: Arc<Network>, case: Case, stop: Arc<AtomicBool>) -> Res<Value> {
    let mut announcer = Node::new("announcer", &case, false);
    announcer.dial(network.near_port, &case.shared_config()).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut heard = network.owner.transport.recv_announces().await;
    let arrivals = Arc::new(Mutex::new(HashMap::new()));
    let sink = arrivals.clone();
    let listener = tokio::spawn(async move {
        loop {
            match heard.recv().await {
                Ok(event) => {
                    let hash = event.destination.lock().await.desc.address_hash;
                    sink.lock().await.entry(hash).or_insert_with(Instant::now);
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    let mut sent = Vec::with_capacity(case.announces);
    let mut tick = tokio::time::interval(ANNOUNCE_EVERY);
    for _ in 0..case.announces {
        tick.tick().await;
        let name = DestinationName::new("bench", "announce");
        let identity = PrivateIdentity::new_from_rand(OsRng);
        let destination = announcer.transport.add_destination(identity, name).await;
        let hash = destination.lock().await.desc.address_hash;
        sent.push((hash, Instant::now()));
        announcer.transport.send_announce(&destination, None).await;
    }
    stop.store(true, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_secs(5)).await;
    listener.abort();
    let arrivals = arrivals.lock().await;
    let delays: Vec<Duration> = sent
        .iter()
        .filter_map(|(hash, at)| Some(arrivals.get(hash)?.duration_since(*at)))
        .collect();
    Ok(json!({ "sent": sent.len(), "heard": delays.len(), "delay": percentiles(delays) }))
}

/// Resident memory of an owner process before and after it registers
/// `case.objects` objects, then after an [`OwnerService`] also holds as many
/// keys with a signed first revision. Nothing else runs in this process.
async fn memory(case: &Case) -> Res<Value> {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let owner = Arc::new(Transport::new(TransportConfig::new("owner", &identity, true)));
    let service = OwnerService::new(owner.clone(), Arc::new(Anyone), system_clock);
    // Touch every code path once, so its one-off allocations are not counted.
    let first = Object::create(0)?;
    register_object(&owner, &first.identity, &first.token).await;
    service.add(first.owner()?);
    let before = rss_kib()?;
    for index in 0..case.objects {
        let object = Object::create(index)?;
        register_object(&owner, &object.identity, &object.token).await;
    }
    let registered = rss_kib()?;
    for index in 0..case.objects {
        service.add(Object::create(index)?.owner()?);
    }
    Ok(json!({ "before_kib": before, "registered_kib": registered, "served_kib": rss_kib()? }))
}

fn rss_kib() -> Res<u64> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let value = line.and_then(|line| line.split_whitespace().next());
    Ok(value.ok_or("no VmRSS in /proc/self/status")?.parse()?)
}

/// User and system time of this process, which holds all the nodes. Fields 14
/// and 15 of `/proc/self/stat`, in the 100 Hz ticks Linux reports there.
fn cpu_seconds() -> Res<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat")?;
    let (_, fields) = stat.rsplit_once(')').ok_or("malformed /proc/self/stat")?;
    let ticks: Result<Vec<u64>, _> =
        fields.split_whitespace().skip(11).take(2).map(str::parse).collect();
    Ok(ticks?.iter().sum::<u64>() as f64 / 100.0)
}

/// Nearest-rank percentiles in milliseconds.
fn percentiles(mut times: Vec<Duration>) -> Value {
    times.sort_unstable();
    let at = |percent: usize| {
        let rank = (times.len() * percent).div_ceil(100).max(1);
        times.get(rank - 1).map(|time| time.as_secs_f64() * 1e3)
    };
    json!({ "min": at(0), "p50": at(50), "p95": at(95), "p99": at(99), "max": at(100) })
}
