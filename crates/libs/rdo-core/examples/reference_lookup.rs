//! Measures lookups and offers of Relationships:
//! `cargo run --release -p rdo-core --features rns,sqlite --example reference_lookup [DIR]`.
//! DIR selects the disk for the databases (default: the system's temporary
//! directory). Node and client share one process and talk over loopback TCP.

use std::collections::BTreeMap;
use std::error::Error;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand_core::OsRng;
use rdo_core::identity::sha256;
use rdo_core::references::{answer, check_result, Query, MAX_REFERENCES};
use rdo_core::relation::RELATIONSHIP;
use rdo_core::revision::ONTOLOGY;
use rdo_core::rns::offers::offer;
use rdo_core::rns::references::{ReferenceLookup, ReferenceService};
use rdo_core::rns::{object, system_clock, OwnerService};
use rdo_core::store::{ReplicaLimits, Scope, Terms};
use rdo_core::{
    Destination, MemoryStore, ObjectIdentity, Owner, OwnerStore, Policy, PublicIdentity, Record,
    RecordStore, Relationship, Revision, SigningIdentity, SqliteStore,
};
use rns_transport::destination::link::Link;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{Transport, TransportConfig};
use tokio::sync::Mutex;

type Res<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// Relationships that name one object.
const COUNTS: [usize; 3] = [1, 100, 10_000];
/// For the size of a store.
const STORED: usize = 20_000;
/// Offered one to a request.
const SINGLE: usize = 500;
const TIMEOUT: Duration = Duration::from_secs(60);

struct Everyone;

impl Policy for Everyone {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
    fn may_offer(&self, _sender: &PublicIdentity) -> bool {
        true
    }
}

fn key(label: &str) -> [u8; 64] {
    let mut private = [0; 64];
    private[..32].copy_from_slice(&sha256(format!("{label} x25519").as_bytes()));
    private[32..].copy_from_slice(&sha256(format!("{label} ed25519").as_bytes()));
    private
}

fn id(private: &[u8; 64]) -> Destination {
    ObjectIdentity::new(SigningIdentity::from_private_bytes(private).public()).destination()
}

/// A Relationship with two roles between `target` and an object of its own, or
/// an object of another type with the same body, which no index lists.
fn record(number: usize, target: Destination, listed: bool) -> Res<Record> {
    let private = key(&format!("relationship {number} {listed}"));
    let body = Relationship {
        source: id(&key(&format!("source {number}"))),
        kind: "urn:example:reportsTo".into(),
        destination: target,
        source_role: Some("report".into()),
        destination_role: Some("manager".into()),
    }
    .into_body();
    let kind =
        if listed { RELATIONSHIP } else { "urn:example:type-as-long-as-the-base-type-of-it-all" };
    let signer = SigningIdentity::from_private_bytes(&private);
    let genesis = Revision::sign(&signer, id(&private), None, kind, body)?;
    Ok(Owner::for_object(signer, vec![genesis])?.record()?)
}

fn terms() -> Terms {
    let limits = ReplicaLimits { per_sender: usize::MAX, total: usize::MAX };
    Terms { sender: [1; 16], now: 1, scope: Scope::Any, limits }
}

fn resident() -> Res<usize> {
    let status = std::fs::read_to_string("/proc/self/statm")?;
    Ok(status.split(' ').nth(1).ok_or("statm")?.parse::<usize>()? * 4096)
}

fn database_bytes(path: &Path, records: &[Record]) -> Res<u64> {
    let store = SqliteStore::open(path)?;
    let empty = std::fs::metadata(path)?.len();
    store.keep(records, &terms())?;
    // Closing the last connection moves the log into the database file.
    drop(store);
    Ok((std::fs::metadata(path)?.len() - empty) / records.len() as u64)
}

fn store_sizes(dir: &Path) -> Res<()> {
    let target = id(&key("size target"));
    let make = |listed| (0..STORED).map(|n| record(n, target, listed)).collect::<Res<Vec<_>>>();
    let (plain, listed) = (make(false)?, make(true)?);
    let mut per_record = Vec::new();
    let mut stores = Vec::new();
    for records in [&plain, &listed] {
        let before = resident()?;
        let store = MemoryStore::default();
        store.keep(records, &terms())?;
        per_record.push((resident()? - before) / STORED);
        stores.push(store);
    }
    let file = |name: &str, records| database_bytes(&dir.join(name), records);
    let (plain_file, listed_file) = (file("plain.db", &plain)?, file("listed.db", &listed)?);
    println!("record {} bytes, {STORED} in a store", listed[0].encode().len());
    println!("bytes per relationship   total   of which two index entries");
    println!("  memory (resident)     {:>6}  {:>6}", per_record[1], per_record[1] - per_record[0]);
    println!("  database file         {listed_file:>6}  {:>6}", listed_file - plain_file);
    Ok(())
}

struct Peers {
    client: Arc<Transport>,
    link: Arc<Mutex<Link>>,
    _server: Arc<Transport>,
}

/// A node that owns `target` in `store`, and a client with a Link to it.
async fn connect<S>(target: &[u8; 64], store: Arc<S>) -> Res<Peers>
where
    S: OwnerStore + RecordStore + 'static,
{
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
    let address = format!("127.0.0.1:{port}");
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let server = Arc::new(Transport::new(TransportConfig::new("node", &identity, false)));
    let manager = server.iface_manager();
    let tcp = TcpServer::new(address.clone(), manager.clone());
    manager.lock().await.spawn(tcp, TcpServer::spawn);
    tokio::time::sleep(Duration::from_millis(300)).await;

    let signer = SigningIdentity::from_private_bytes(target);
    let kind = format!("{ONTOLOGY}Object");
    let genesis = Revision::sign(&signer, id(target), None, &kind, BTreeMap::new())?;
    let owners = Arc::new(OwnerService::new(server.clone(), Arc::new(Everyone), system_clock));
    owners.add(Owner::create_object(signer, vec![genesis], store.clone())?);
    let registered = PrivateIdentity::from_private_key_bytes(target).map_err(|_| "key")?;
    object::register(&server, &registered).await;
    let limits = terms().limits;
    let service = ReferenceService::for_owner(owners, store).with_limits(limits);
    tokio::spawn(async move { service.run().await });

    let me = PrivateIdentity::new_from_rand(OsRng);
    let client = Arc::new(Transport::new(TransportConfig::new("client", &me, false)));
    client.iface_manager().lock().await.spawn(TcpClient::new(address), TcpClient::spawn);
    let resolved = object::resolve(&client, &id(target), TIMEOUT).await?;
    let link = object::open_link(&client, &me, &resolved, TIMEOUT).await?;
    Ok(Peers { client, link, _server: server })
}

fn milliseconds(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// The median of several runs.
fn median(mut runs: Vec<f64>) -> f64 {
    runs.sort_by(f64::total_cmp);
    runs[runs.len() / 2]
}

/// Offers the records over the network, then looks them up.
async fn measure<S>(name: &str, count: usize, store: Arc<S>) -> Res<()>
where
    S: OwnerStore + RecordStore + 'static,
{
    let target = key("target");
    let query = Query::new(id(&target));
    let records =
        (0..count).map(|number| record(number, query.object, true)).collect::<Res<Vec<_>>>()?;
    let peers = connect(&target, store.clone()).await?;
    let start = Instant::now();
    let kept = offer(&peers.client, &peers.link, &records, TIMEOUT).await?;
    let offers = count as f64 / start.elapsed().as_secs_f64();
    if !kept.into_iter().all(|kept| kept) {
        return Err("an offer was not kept".into());
    }

    let runs = if count > 1000 { 5 } else { 21 };
    let (mut first, mut all, mut node, mut check, mut pages) = (vec![], vec![], vec![], vec![], 0);
    let peer = PublicIdentity([1; 64]);
    for _ in 0..runs {
        let mut lookup = ReferenceLookup::new(query.clone());
        let (mut found, start) = (0, Instant::now());
        pages = 0;
        while let Some(page) = lookup.next(&peers.client, &peers.link, TIMEOUT).await? {
            if pages == 0 {
                first.push(milliseconds(start));
            }
            pages += 1;
            found += page.records.len();
        }
        all.push(milliseconds(start));
        if found != count {
            return Err(format!("found {found} of {count}").into());
        }
        // The first page without the network.
        let start = Instant::now();
        let page = answer(Some(&peer), &query.encode()?, &Everyone, &*store, MAX_REFERENCES)?;
        node.push(milliseconds(start));
        let start = Instant::now();
        check_result(&query, &page.ok_or("dropped")?)?;
        check.push(milliseconds(start));
    }
    println!(
        "{name:<7} {count:>6} {pages:>6} {:>11.2} {:>10.1} {:>10.2} {:>11.2} {offers:>9.0}",
        median(first),
        median(all),
        median(node),
        median(check),
    );
    Ok(())
}

async fn single_offers<S>(name: &str, store: Arc<S>) -> Res<()>
where
    S: OwnerStore + RecordStore + 'static,
{
    let target = key("target");
    let records =
        (0..SINGLE).map(|number| record(number, id(&target), true)).collect::<Res<Vec<_>>>()?;
    let peers = connect(&target, store).await?;
    let start = Instant::now();
    for record in &records {
        offer(&peers.client, &peers.link, std::slice::from_ref(record), TIMEOUT).await?;
    }
    println!("  {name:<7} {:>6.0} per second", SINGLE as f64 / start.elapsed().as_secs_f64());
    Ok(())
}

#[tokio::main]
async fn main() -> Res<()> {
    let parent = std::env::args_os().nth(1).map_or_else(std::env::temp_dir, PathBuf::from);
    let dir = tempfile::tempdir_in(parent)?;
    let sqlite =
        |name: String| -> Res<_> { Ok(Arc::new(SqliteStore::open(dir.path().join(name))?)) };
    store_sizes(dir.path())?;
    println!("\nmedian ms of a lookup, every record verified by the client");
    println!("store    names  pages  first page  all pages   node only  check only  offers/s");
    for count in COUNTS {
        measure("memory", count, Arc::new(MemoryStore::default())).await?;
        measure("sqlite", count, sqlite(format!("{count}.db"))?).await?;
    }
    println!("\none offer in each request, one request at a time");
    single_offers("memory", Arc::new(MemoryStore::default())).await?;
    single_offers("sqlite", sqlite("single.db".into())?).await?;
    Ok(())
}
