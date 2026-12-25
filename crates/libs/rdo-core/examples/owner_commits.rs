//! Measures durable owner commits:
//! `cargo run --release -p rdo-core --features sqlite --example owner_commits [DIR]`.
//! DIR selects the disk to test (default: the system's temporary directory).

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rdo_core::cbor::Value;
use rdo_core::revision::ONTOLOGY;
use rdo_core::{
    object_destination, Destination, MemoryStore, OpResult, Owner, OwnerStore, Policy,
    PublicIdentity, Request, Revision, SigningIdentity, SqliteStore, Status,
};

const RUN: Duration = Duration::from_secs(5);
const OBJECTS: u32 = 10_000;
const NOW: u64 = 1_800_000_000;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

struct Everyone;

impl Policy for Everyone {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
}

fn body(value: u64, size: usize) -> BTreeMap<u64, Value> {
    BTreeMap::from([(0, Value::Uint(value)), (1, Value::Bytes(vec![7; size]))])
}

fn key(number: u32) -> SigningIdentity {
    let mut private = [1; 64];
    private[32..36].copy_from_slice(&number.to_be_bytes());
    SigningIdentity::from_private_bytes(&private)
}

fn create(number: u32, size: usize, store: Arc<dyn OwnerStore>) -> Outcome<Owner> {
    let identity = key(number);
    let object = object_destination(&identity.public(), &[0; 16]);
    let genesis =
        Revision::sign(&identity, object, None, &format!("{ONTOLOGY}Object"), body(0, size))?;
    Ok(Owner::create(identity, vec![genesis], store)?)
}

/// Sends requests until `RUN` has passed and returns each one's latency. The
/// clock advances so that about 6 MB of replay records stay unexpired.
fn drive(owner: &mut Owner, size: Option<usize>) -> Outcome<Vec<Duration>> {
    let object = owner.object();
    // One caller per object: each caller has its own replay share.
    let caller = PublicIdentity([object[0]; 64]);
    let mut latencies = Vec::new();
    let start = Instant::now();
    for number in 1u64.. {
        if start.elapsed() > RUN {
            break;
        }
        let now = NOW + number * (size.unwrap_or(0) as u64 + 512) / 100_000;
        let mut id = [0; 16];
        id[..8].copy_from_slice(&number.to_be_bytes());
        let request = match size {
            Some(size) => {
                Request::propose(id, object, owner.head().id, body(number, size), now + 60)
            }
            None => Request::read(id, object, now + 60),
        };
        let request = request.encode();
        let sent = Instant::now();
        let result = owner.handle(Some(&caller), &object, &request, now, &Everyone);
        latencies.push(sent.elapsed());
        let status = OpResult::decode(&result.ok_or("dropped")?)?.status;
        if status != Status::Applied {
            return Err(format!("request {number}: {status:?}").into());
        }
    }
    Ok(latencies)
}

fn report(name: &str, mut latencies: Vec<Duration>) {
    let total: Duration = latencies.iter().sum();
    latencies.sort_unstable();
    let at = |percent: usize| latencies[(latencies.len() - 1) * percent / 100];
    println!(
        "{name:<34} {:>7.0}/s   p50 {:>9.1?}   p99 {:>9.1?}",
        latencies.len() as f64 / total.as_secs_f64(),
        at(50),
        at(99)
    );
}

fn database_bytes(path: &Path) -> Outcome<u64> {
    // Closing the last connection has folded the log into the database.
    Ok(std::fs::metadata(path)?.len())
}

fn main() -> Outcome<()> {
    let root = std::env::args_os().nth(1).map_or_else(std::env::temp_dir, Into::into);
    let dir = tempfile::tempdir_in(&root)?;
    println!("directory {}", root.display());

    let mut owner = create(0, 64, Arc::new(MemoryStore::default()))?;
    report("PROPOSE  64 B, memory", drive(&mut owner, Some(64))?);
    for size in [64, 4096, 40_000] {
        let path = dir.path().join(format!("propose-{size}.db"));
        let mut owner = create(0, size, Arc::new(SqliteStore::open(&path)?))?;
        report(&format!("PROPOSE {size:>5} B, SQLite"), drive(&mut owner, Some(size))?);
        let revisions = owner.history().len() as u64;
        let revision_bytes = owner.head().bytes.len();
        drop(owner);
        println!(
            "    {revisions} revisions of {revision_bytes} B: {} B of database each",
            database_bytes(&path)? / revisions
        );
    }
    let path = dir.path().join("read.db");
    let store = Arc::new(SqliteStore::open(&path)?);
    let mut owner = create(0, 64, store.clone())?;
    report("READ     64 B, SQLite", drive(&mut owner, None)?);

    // Four objects in one database, each proposing from its own thread.
    let owners =
        (1..=4).map(|number| create(number, 64, store.clone())).collect::<Outcome<Vec<_>>>()?;
    let commits: usize = std::thread::scope(|scope| {
        let threads: Vec<_> = owners
            .into_iter()
            .map(|mut owner| scope.spawn(move || drive(&mut owner, Some(64)).map(|l| l.len())))
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().map_err(|_| "worker panicked")?)
            .sum::<Outcome<usize>>()
    })?;
    println!("{:<34} {:>7.0}/s", "4 objects, one database", commits as f64 / RUN.as_secs_f64());

    let path = dir.path().join("objects.db");
    let store = Arc::new(SqliteStore::open(&path)?);
    let start = Instant::now();
    let mut objects = Vec::new();
    for number in 0..OBJECTS {
        objects.push(create(number, 64, store.clone())?.object());
    }
    println!(
        "{:<34} {:>7.0}/s",
        "publish genesis, 64 B",
        f64::from(OBJECTS) / start.elapsed().as_secs_f64()
    );
    let start = Instant::now();
    for (number, object) in (0..).zip(&objects) {
        Owner::open(key(number), object, store.clone())?;
    }
    println!(
        "{:<34} {:>7.0}/s",
        "reopen and verify",
        f64::from(OBJECTS) / start.elapsed().as_secs_f64()
    );
    drop(store);
    println!(
        "    {OBJECTS} objects at genesis: {} B of database each",
        database_bytes(&path)? / u64::from(OBJECTS)
    );
    Ok(())
}
