//! Standalone scalability benchmark harness for RDO owner nodes (LXMF-rs #912).
//!
//! Seeds a canonical schema-v4 `SqliteStore` database (`owner.db`) alongside
//! `keys.db` and `manifest.json`, then measures startup time, resident memory,
//! database file sizes, and real loopback RNS lookup/read/propose/replay
//! latencies in a fresh process.
//!
//! ```sh
//! cargo build --release -p rdo-core --example owner_scale_bench --features rns,sqlite
//!
//! # Seed 10k objects (object 0 with 5k revisions):
//! target/release/examples/owner_scale_bench --mode seed --dir /tmp/rdo-bench \
//!     --objects 10000 --revisions-per-object 1 --long-history-revisions 5000 \
//!     --payload-bytes 256
//!
//! # Measure baseline in a fresh process:
//! target/release/examples/owner_scale_bench --mode baseline --dir /tmp/rdo-bench \
//!     --active-cap 1024 --lookups 200 --out /tmp/rdo-bench/baseline.json
//! ```

use std::collections::{BTreeMap, VecDeque};
use std::error::Error;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::{Parser, ValueEnum};
use rand_core::{OsRng, RngCore};
use rdo_core::cbor::Value as Cbor;
use rdo_core::identity::sha256;
use rdo_core::revision::ONTOLOGY;
use rdo_core::rns::{
    call, object, system_clock, KeyError, KeyProvider, LazyOwnerConfig, OwnerMemoryStats,
    OwnerService, RdoDestinationResolver,
};
use rdo_core::{
    BoundedOwnerStore, Destination, Digest, ObjectIdentity, Owner, Policy, PublicIdentity, Request,
    Revision, SigningIdentity, SqliteStore, Status,
};
use rns_transport::destination::link::Link;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{
    LazyDestinationConfig, LazyDestinationStats, Transport, TransportConfig,
};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

type Res<T> = Result<T, Box<dyn Error + Send + Sync>>;

const OWNER_DB: &str = "owner.db";
const KEYS_DB: &str = "keys.db";
const MANIFEST_JSON: &str = "manifest.json";
const SEED_CHUNK_SIZE: usize = 5_000;
const MAX_ACTIVE_SET: usize = 4_096;
const MAX_COLD_SET: usize = 8_192;
const WARM_LINK_POOL_CAP: usize = 32;
const OP_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Mode {
    /// Generate and bulk-seed `owner.db`, `keys.db`, and `manifest.json`.
    Seed,
    /// Measure current eager-loading baseline in a fresh process.
    Baseline,
    /// Measure lazy/bounded-cache mode in a fresh process.
    Lazy,
}

#[derive(Debug, Parser)]
#[command(name = "owner_scale_bench")]
#[command(about = "RDO owner scalability benchmark harness (#912)")]
struct Args {
    #[arg(long, value_enum)]
    mode: Mode,

    /// Directory holding `owner.db`, `keys.db`, and `manifest.json`.
    #[arg(long)]
    dir: PathBuf,

    /// Number of objects to seed (`--mode seed`).
    #[arg(long, default_value_t = 10_000)]
    objects: usize,

    /// Revisions per ordinary object (`--mode seed`).
    #[arg(long, default_value_t = 1)]
    revisions_per_object: usize,

    /// Number of revisions for object 0; 0 disables long history (`--mode seed`).
    #[arg(long, default_value_t = 5_000)]
    long_history_revisions: usize,

    /// Byte length of the opaque payload field in each revision body (`--mode seed`).
    #[arg(long, default_value_t = 256)]
    payload_bytes: usize,

    /// Target fixed active set size (`--mode baseline`).
    #[arg(long, default_value_t = 1_024)]
    active_cap: usize,

    /// Lookup count for warm/cold phases (`--mode baseline`).
    #[arg(long, default_value_t = 200)]
    lookups: usize,

    /// Optional JSON report output path (`--mode baseline`).
    #[arg(long)]
    out: Option<PathBuf>,

    /// Skip the loopback RNS network workload and measure startup/RSS only.
    #[arg(long, default_value_t = false)]
    skip_network: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Manifest {
    objects: usize,
    revisions_per_object: usize,
    long_history_revisions: usize,
    payload_bytes: usize,
    long_history_object: String,
    active_set: Vec<String>,
    cold_set: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct MemSnapshot {
    stage: String,
    vm_rss_kib: u64,
    rss_anon_kib: u64,
    vm_hwm_kib: u64,
    owner_db_bytes: u64,
    owner_wal_bytes: u64,
    keys_db_bytes: u64,
    registered_destinations: usize,
    active_owners: usize,
    resident_revisions: usize,
    resident_revision_bytes: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
struct LatencyStats {
    count: usize,
    errors: usize,
    p50_ms: Option<f64>,
    p95_ms: Option<f64>,
    p99_ms: Option<f64>,
    max_ms: Option<f64>,
}

impl LatencyStats {
    fn from_samples(mut samples: Vec<Duration>, errors: usize) -> Self {
        let count = samples.len();
        if count == 0 {
            return Self { count: 0, errors, ..Self::default() };
        }
        samples.sort_unstable();
        let at = |pct: usize| -> f64 {
            let rank = (count * pct).div_ceil(100).max(1);
            samples[rank - 1].as_secs_f64() * 1_000.0
        };
        Self {
            count,
            errors,
            p50_ms: Some(at(50)),
            p95_ms: Some(at(95)),
            p99_ms: Some(at(99)),
            max_ms: Some(at(100)),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct ProposeReplayCheck {
    object: String,
    revisions_before: usize,
    bytes_before: usize,
    revisions_after_propose: usize,
    bytes_after_propose: usize,
    revisions_after_replay: usize,
    bytes_after_replay: usize,
    duplicate_commits: usize,
    exact_replay_match: bool,
    propose_ms: f64,
    replay_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
struct Timings {
    db_open_ms: f64,
    key_load_ms: f64,
    owner_open_ms: f64,
    transport_register_ms: f64,
    first_cold_read_ms: Option<f64>,
    startup_ready_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
struct ResidencyReport {
    pinned_destinations: usize,
    lazy_active_destinations: usize,
    live_destination_leases: usize,
    in_flight_resolutions: usize,
    pending_packets: usize,
    dest_evictions: u64,
    dest_overload_drops: u64,
    dest_cold_hits: u64,
    dest_warm_hits: u64,
    dest_negative_hits: u64,
    in_links_len: usize,
    pinned_owners: usize,
    lazy_active_owners: usize,
    live_owner_leases: usize,
    resident_revisions: usize,
    resident_revision_bytes: usize,
    changed_queue_len: usize,
    changed_overflowed: bool,
    singleflight_coalesced: u64,
    owner_evictions: u64,
    owner_overload_drops: u64,
    owner_cold_hits: u64,
    owner_warm_hits: u64,
}

impl ResidencyReport {
    fn from_stats(ds: LazyDestinationStats, os: OwnerMemoryStats) -> Self {
        Self {
            pinned_destinations: ds.pinned_destinations,
            lazy_active_destinations: ds.lazy_active_destinations,
            live_destination_leases: ds.live_destination_leases,
            in_flight_resolutions: ds.in_flight_resolutions,
            pending_packets: ds.pending_packets,
            dest_evictions: ds.evictions,
            dest_overload_drops: ds.overload_drops,
            dest_cold_hits: ds.cold_hits,
            dest_warm_hits: ds.warm_hits,
            dest_negative_hits: ds.negative_hits,
            in_links_len: ds.in_links_len,
            pinned_owners: os.pinned_owners,
            lazy_active_owners: os.lazy_active_owners,
            live_owner_leases: os.live_owner_leases,
            resident_revisions: os.resident_revisions,
            resident_revision_bytes: os.resident_revision_bytes,
            changed_queue_len: os.changed_queue_len,
            changed_overflowed: os.changed_overflowed,
            singleflight_coalesced: os.singleflight_coalesced,
            owner_evictions: os.owner_evictions,
            owner_overload_drops: os.overload_drops,
            owner_cold_hits: os.cold_hits,
            owner_warm_hits: os.warm_hits,
        }
    }
}

/// Real SQLite point-lookup key provider (never preloads keys into RAM).
struct SqliteKeyProvider {
    conn: std::sync::Mutex<Connection>,
}

impl SqliteKeyProvider {
    fn open(path: &Path) -> Res<Self> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.set_prepared_statement_cache_capacity(8);
        Ok(Self { conn: std::sync::Mutex::new(conn) })
    }
}

impl KeyProvider for SqliteKeyProvider {
    fn object_key(
        &self,
        object: &Destination,
    ) -> std::result::Result<Option<PrivateIdentity>, KeyError> {
        let conn = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        let mut stmt = conn
            .prepare_cached("SELECT private_key FROM object_keys WHERE object = ?1")
            .map_err(|e| KeyError(e.to_string()))?;
        let raw: Option<[u8; 64]> = match stmt.query_row([object], |row| row.get(0)) {
            Ok(bytes) => Some(bytes),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(KeyError(e.to_string())),
        };
        match raw {
            Some(bytes) => PrivateIdentity::from_private_key_bytes(&bytes)
                .map(Some)
                .map_err(|e| KeyError(format!("{e:?}"))),
            None => Ok(None),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct BenchReport {
    mode: String,
    dir: String,
    objects: usize,
    revisions_per_object: usize,
    long_history_revisions: usize,
    payload_bytes: usize,
    active_cap: usize,
    lookups: usize,
    skip_network: bool,
    timings: Timings,
    snapshots: Vec<MemSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    residency: Option<ResidencyReport>,
    cold_lookup: LatencyStats,
    warm_lookup: LatencyStats,
    cold_churn: LatencyStats,
    propose: LatencyStats,
    replay: LatencyStats,
    propose_replay_check: Option<ProposeReplayCheck>,
    error_samples: Vec<String>,
}

struct Everyone;

impl Policy for Everyone {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
}

struct SeededObject {
    index: usize,
    destination: Destination,
    private_key: [u8; 64],
    public_key: [u8; 64],
    head: Digest,
    revisions: Vec<(i64, Digest, Vec<u8>)>,
}

fn derive_private_key(index: usize) -> [u8; 64] {
    let mut private = [0u8; 64];
    private[..32].copy_from_slice(&sha256(format!("rdo-scale-bench:{index}:x25519").as_bytes()));
    private[32..].copy_from_slice(&sha256(format!("rdo-scale-bench:{index}:ed25519").as_bytes()));
    private
}

fn make_body(seq: u64, payload_bytes: usize) -> BTreeMap<u64, Cbor> {
    BTreeMap::from([(0, Cbor::Uint(seq)), (1, Cbor::Bytes(vec![0x5a; payload_bytes]))])
}

fn generate_object(index: usize, rev_count: usize, payload_bytes: usize) -> Res<SeededObject> {
    let private_key = derive_private_key(index);
    let signer = SigningIdentity::from_private_bytes(&private_key);
    let public_key = signer.public().0;
    let destination = ObjectIdentity::new(signer.public()).destination();
    let kind = format!("{ONTOLOGY}Object");
    let mut revisions = Vec::with_capacity(rev_count);
    let mut current =
        Revision::sign(&signer, destination, None, &kind, make_body(0, payload_bytes))?;
    revisions.push((0i64, current.id, current.bytes.clone()));
    for seq in 1..rev_count {
        current = current.successor(&signer, make_body(seq as u64, payload_bytes))?;
        revisions.push((seq as i64, current.id, current.bytes.clone()));
    }
    Ok(SeededObject { index, destination, private_key, public_key, head: current.id, revisions })
}

fn revision_count_for(index: usize, args: &Args) -> usize {
    if index == 0 && args.long_history_revisions > 0 {
        args.long_history_revisions
    } else {
        args.revisions_per_object
    }
}

fn select_sets(destinations: &[Destination]) -> (Destination, Vec<String>, Vec<String>) {
    let long_history_object = destinations[0];
    let pool = if destinations.len() > 2 { &destinations[1..] } else { destinations };
    let (active_len, cold_len) = if pool.len() >= MAX_ACTIVE_SET + MAX_COLD_SET {
        (MAX_ACTIVE_SET, MAX_COLD_SET)
    } else if pool.len() >= MAX_ACTIVE_SET + 1_024 {
        (MAX_ACTIVE_SET, pool.len() - MAX_ACTIVE_SET)
    } else {
        let active = (pool.len() / 2).max(1.min(pool.len()));
        (active, pool.len().saturating_sub(active))
    };
    let active_set = pool[..active_len].iter().map(hex::encode).collect();
    let cold_set = if destinations.len() > 2 {
        pool[active_len..active_len + cold_len].iter().map(hex::encode).collect()
    } else {
        Vec::new()
    };
    (long_history_object, active_set, cold_set)
}

fn run_seed(args: &Args) -> Res<()> {
    if args.objects == 0 {
        return Err("--objects must be at least 1".into());
    }
    if args.revisions_per_object == 0 {
        return Err("--revisions-per-object must be at least 1".into());
    }

    let started = Instant::now();
    std::fs::create_dir_all(&args.dir)?;
    let owner_db_path = args.dir.join(OWNER_DB);
    let keys_db_path = args.dir.join(KEYS_DB);
    let manifest_path = args.dir.join(MANIFEST_JSON);

    for path in [
        &owner_db_path,
        &args.dir.join("owner.db-wal"),
        &args.dir.join("owner.db-shm"),
        &keys_db_path,
        &args.dir.join("keys.db-wal"),
        &args.dir.join("keys.db-shm"),
        &manifest_path,
    ] {
        if path.exists() {
            std::fs::remove_file(path)?;
        }
    }

    // Initialize schema v4 canonically via SqliteStore::open.
    let store = SqliteStore::open(&owner_db_path)?;
    drop(store);

    let mut owner_conn = Connection::open(&owner_db_path)?;
    owner_conn.execute_batch(
        "PRAGMA synchronous = OFF;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -65536;",
    )?;

    let mut keys_conn = Connection::open(&keys_db_path)?;
    keys_conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = OFF;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -32768;
         CREATE TABLE object_keys (
             object BLOB PRIMARY KEY CHECK(length(object)=16),
             private_key BLOB NOT NULL CHECK(length(private_key)=64)
         ) WITHOUT ROWID;",
    )?;

    let workers = std::thread::available_parallelism().map_or(1, usize::from).max(1);
    let mut destinations = vec![[0u8; 16]; args.objects];
    let mut total_revisions: u64 = 0;

    for chunk_start in (0..args.objects).step_by(SEED_CHUNK_SIZE) {
        let chunk_end = (chunk_start + SEED_CHUNK_SIZE).min(args.objects);
        let chunk_len = chunk_end - chunk_start;
        let active_workers = workers.min(chunk_len);

        // Object 0 can have thousands of revisions; generate it on its own thread
        // so the remaining workers stay balanced.
        let mut generated: Vec<SeededObject> = std::thread::scope(|scope| {
            let mut handles = Vec::new();
            let parallel_start = if chunk_start == 0 {
                handles.push(scope.spawn(move || {
                    let rev_count = revision_count_for(0, args);
                    generate_object(0, rev_count, args.payload_bytes).map(|o| vec![o])
                }));
                1
            } else {
                chunk_start
            };
            let rem = chunk_end.saturating_sub(parallel_start);
            if rem > 0 {
                let per_worker = rem.div_ceil(active_workers);
                let mut cur = parallel_start;
                while cur < chunk_end {
                    let end = (cur + per_worker).min(chunk_end);
                    handles.push(scope.spawn(move || {
                        let mut out = Vec::with_capacity(end - cur);
                        for idx in cur..end {
                            let rev_count = revision_count_for(idx, args);
                            out.push(generate_object(idx, rev_count, args.payload_bytes)?);
                        }
                        Ok::<Vec<SeededObject>, Box<dyn Error + Send + Sync>>(out)
                    }));
                    cur = end;
                }
            }
            let mut all = Vec::with_capacity(chunk_len);
            for handle in handles {
                let batch = handle.join().map_err(|_| "seed worker panicked")??;
                all.extend(batch);
            }
            Ok::<Vec<SeededObject>, Box<dyn Error + Send + Sync>>(all)
        })?;

        generated.sort_unstable_by_key(|obj| obj.index);

        let owner_tx = owner_conn.transaction()?;
        let keys_tx = keys_conn.transaction()?;
        {
            let mut ins_obj = owner_tx
                .prepare_cached("INSERT INTO rdo_objects(object, head, key) VALUES (?1, ?2, ?3)")?;
            let mut ins_rev = owner_tx.prepare_cached(
                "INSERT INTO rdo_revisions(object, seq, bytes, revision_id) VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut ins_key = keys_tx
                .prepare_cached("INSERT INTO object_keys(object, private_key) VALUES (?1, ?2)")?;
            for obj in &generated {
                destinations[obj.index] = obj.destination;
                ins_obj.execute(params![obj.destination, obj.head, obj.public_key])?;
                for (seq, revision_id, bytes) in &obj.revisions {
                    ins_rev.execute(params![obj.destination, seq, bytes, revision_id])?;
                }
                ins_key.execute(params![obj.destination, obj.private_key])?;
                total_revisions += obj.revisions.len() as u64;
            }
        }
        owner_tx.commit()?;
        keys_tx.commit()?;

        if args.objects >= 20_000 && (chunk_end.is_multiple_of(50_000) || chunk_end == args.objects)
        {
            eprintln!(
                "seeded {chunk_end}/{} objects ({:.1}s)",
                args.objects,
                started.elapsed().as_secs_f64()
            );
        }
    }

    owner_conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA synchronous = FULL;")?;
    keys_conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA synchronous = FULL;")?;
    drop(owner_conn);
    drop(keys_conn);

    // Integrity check: reopen object 0 and up to 5 pseudo-random objects via SqliteStore + Owner.
    let store = Arc::new(SqliteStore::open(&owner_db_path)?);
    let keys_ro = Connection::open_with_flags(&keys_db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut check_indices = vec![0usize];
    let mut seed_state: u64 = 0x9e37_79b9_7f4a_7c15 ^ (args.objects as u64);
    for _ in 0..5.min(args.objects.saturating_sub(1)) {
        seed_state = seed_state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let idx = 1 + ((seed_state >> 33) as usize) % (args.objects - 1);
        if !check_indices.contains(&idx) {
            check_indices.push(idx);
        }
    }
    for idx in check_indices {
        let dest = destinations[idx];
        let priv_bytes: [u8; 64] = keys_ro.query_row(
            "SELECT private_key FROM object_keys WHERE object = ?1",
            [dest],
            |row| row.get(0),
        )?;
        let owner =
            Owner::open_object(SigningIdentity::from_private_bytes(&priv_bytes), store.clone())?;
        let expected_revs = revision_count_for(idx, args);
        if owner.object() != dest || owner.history().len() != expected_revs {
            return Err(format!(
                "integrity check failed for object {idx}: got {} revs, expected {expected_revs}",
                owner.history().len()
            )
            .into());
        }
    }
    drop(keys_ro);
    drop(store);

    let (long_history_object, active_set, cold_set) = select_sets(&destinations);
    let manifest = Manifest {
        objects: args.objects,
        revisions_per_object: args.revisions_per_object,
        long_history_revisions: args.long_history_revisions,
        payload_bytes: args.payload_bytes,
        long_history_object: hex::encode(long_history_object),
        active_set,
        cold_set,
    };
    std::fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest)?)?;

    let owner_db_bytes = file_len(&owner_db_path);
    let keys_db_bytes = file_len(&keys_db_path);
    println!(
        "Seeded {} objects ({total_revisions} revisions, object 0 = {} revs, payload = {} B) in {:.2}s",
        args.objects,
        revision_count_for(0, args),
        args.payload_bytes,
        started.elapsed().as_secs_f64()
    );
    println!(
        "  owner.db: {:.2} MiB | keys.db: {:.2} MiB | active_set: {} | cold_set: {} | integrity: OK",
        owner_db_bytes as f64 / (1024.0 * 1024.0),
        keys_db_bytes as f64 / (1024.0 * 1024.0),
        manifest.active_set.len(),
        manifest.cold_set.len(),
    );
    Ok(())
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |meta| meta.len())
}

fn read_proc_status_kib() -> Res<(u64, u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let parse_field = |prefix: &str| -> u64 {
        status
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    Ok((parse_field("VmRSS:"), parse_field("RssAnon:"), parse_field("VmHWM:")))
}

fn snapshot(
    stage: &str,
    dir: &Path,
    registered_destinations: usize,
    active_owners: usize,
    resident_revisions: usize,
    resident_revision_bytes: usize,
) -> Res<MemSnapshot> {
    let (vm_rss_kib, rss_anon_kib, vm_hwm_kib) = read_proc_status_kib()?;
    Ok(MemSnapshot {
        stage: stage.to_owned(),
        vm_rss_kib,
        rss_anon_kib,
        vm_hwm_kib,
        owner_db_bytes: file_len(&dir.join(OWNER_DB)),
        owner_wal_bytes: file_len(&dir.join("owner.db-wal")),
        keys_db_bytes: file_len(&dir.join(KEYS_DB)),
        registered_destinations,
        active_owners,
        resident_revisions,
        resident_revision_bytes,
    })
}

fn decode_dest(hex_str: &str) -> Res<Destination> {
    let bytes = hex::decode(hex_str)?;
    bytes.try_into().map_err(|_| "destination must be 16 bytes".into())
}

fn random_req_id() -> [u8; 16] {
    let mut id = [0u8; 16];
    OsRng.fill_bytes(&mut id);
    id
}

/// Bounded LRU-style link pool so client outbound Links never accumulate (#859).
struct LinkPool {
    cap: usize,
    entries: VecDeque<(Destination, ObjectIdentity, Arc<Mutex<Link>>)>,
}

impl LinkPool {
    fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), entries: VecDeque::new() }
    }

    async fn get_or_open(
        &mut self,
        client: &Transport,
        client_id: &PrivateIdentity,
        dest: Destination,
        timeout: Duration,
    ) -> Res<(ObjectIdentity, Arc<Mutex<Link>>)> {
        if let Some(pos) = self.entries.iter().position(|(d, _, _)| *d == dest) {
            let entry = self.entries.remove(pos).ok_or("link pool position missing")?;
            let out = (entry.1, entry.2.clone());
            self.entries.push_back(entry);
            return Ok(out);
        }
        let resolved = object::resolve(client, &dest, timeout).await?;
        let link = object::open_link(client, client_id, &resolved, timeout).await?;
        if self.entries.len() >= self.cap {
            if let Some((_, _, old_link)) = self.entries.pop_front() {
                let _ = client.teardown_link(&old_link).await;
            }
        }
        self.entries.push_back((dest, resolved, link.clone()));
        Ok((resolved, link))
    }

    async fn close_all(&mut self, client: &Transport) {
        while let Some((_, _, link)) = self.entries.pop_front() {
            let _ = client.teardown_link(&link).await;
        }
    }
}

async fn cold_read_once(
    client: &Transport,
    client_id: &PrivateIdentity,
    dest: Destination,
    timeout: Duration,
) -> Res<()> {
    let resolved = object::resolve(client, &dest, timeout).await?;
    let link = object::open_link(client, client_id, &resolved, timeout).await?;
    let req = Request::read(random_req_id(), dest, system_clock() + 60);
    let call_res = call(client, &link, &req, timeout).await;
    let _ = client.teardown_link(&link).await;
    let result = call_res?;
    if result.status != Status::Applied {
        return Err(format!("READ status {:?}", result.status).into());
    }
    let value = result.value.as_deref().ok_or("READ returned no value")?;
    let rev = resolved.verify_revision(value)?;
    if Some(rev.id) != result.version {
        return Err("READ version mismatch".into());
    }
    Ok(())
}

async fn run_baseline(args: &Args) -> Res<()> {
    let manifest_bytes = std::fs::read(args.dir.join(MANIFEST_JSON))?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)?;
    let long_history_dest = decode_dest(&manifest.long_history_object)?;
    let active_set: Vec<Destination> =
        manifest.active_set.iter().map(|s| decode_dest(s)).collect::<Res<_>>()?;
    let cold_set: Vec<Destination> =
        manifest.cold_set.iter().map(|s| decode_dest(s)).collect::<Res<_>>()?;

    let mut snapshots = Vec::new();
    let mut error_samples = Vec::new();
    let mut push_err = |label: &str, err: String| {
        if error_samples.len() < 16 {
            error_samples.push(format!("{label}: {err}"));
        }
    };

    let total_start = Instant::now();

    // 1. Open SQLite owner store.
    let t = Instant::now();
    let store = Arc::new(SqliteStore::open(args.dir.join(OWNER_DB))?);
    let db_open_ms = t.elapsed().as_secs_f64() * 1_000.0;
    snapshots.push(snapshot("after_db_open", &args.dir, 0, 0, 0, 0)?);

    // 2. Load object private keys from keys.db.
    let t = Instant::now();
    let mut keys: Vec<(Destination, [u8; 64])> = Vec::with_capacity(manifest.objects);
    {
        let keys_conn =
            Connection::open_with_flags(args.dir.join(KEYS_DB), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut stmt = keys_conn.prepare("SELECT object, private_key FROM object_keys")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let dest: Destination = row.get(0)?;
            let key: [u8; 64] = row.get(1)?;
            keys.push((dest, key));
        }
    }
    let key_load_ms = t.elapsed().as_secs_f64() * 1_000.0;

    // 3. Create owner Transport & OwnerService, then open all N objects eagerly.
    let owner_node_id = PrivateIdentity::new_from_rand(OsRng);
    let owner_transport =
        Arc::new(Transport::new(TransportConfig::new("scale-owner", &owner_node_id, false)));
    let service =
        Arc::new(OwnerService::new(owner_transport.clone(), Arc::new(Everyone), system_clock));

    let t = Instant::now();
    let mut active_owners = 0usize;
    let mut resident_revisions = 0usize;
    let mut resident_revision_bytes = 0usize;
    for &(dest, priv_bytes) in &keys {
        let owner =
            Owner::open_object(SigningIdentity::from_private_bytes(&priv_bytes), store.clone())?;
        if owner.object() != dest {
            return Err("opened object destination mismatch".into());
        }
        resident_revisions += owner.history().len();
        resident_revision_bytes += owner.history().iter().map(|r| r.bytes.len()).sum::<usize>();
        service.add(owner);
        active_owners += 1;
    }
    let owner_open_ms = t.elapsed().as_secs_f64() * 1_000.0;
    snapshots.push(snapshot(
        "after_owner_open",
        &args.dir,
        0,
        active_owners,
        resident_revisions,
        resident_revision_bytes,
    )?);

    // 4. Register all N destinations with the transport.
    let t = Instant::now();
    let mut registered_destinations = 0usize;
    for &(_dest, priv_bytes) in &keys {
        let priv_id = PrivateIdentity::from_private_key_bytes(&priv_bytes)
            .map_err(|e| format!("invalid private key: {e:?}"))?;
        object::register(&owner_transport, &priv_id).await;
        registered_destinations += 1;
    }
    let transport_register_ms = t.elapsed().as_secs_f64() * 1_000.0;
    drop(keys);
    snapshots.push(snapshot(
        "after_transport_register",
        &args.dir,
        registered_destinations,
        active_owners,
        resident_revisions,
        resident_revision_bytes,
    )?);

    let mut first_cold_read_ms = None;
    let mut startup_ready_ms = total_start.elapsed().as_secs_f64() * 1_000.0;
    let mut cold_samples = Vec::new();
    let mut cold_errors = 0usize;
    let mut warm_samples = Vec::new();
    let mut warm_errors = 0usize;
    let mut churn_samples = Vec::new();
    let mut churn_errors = 0usize;
    let mut propose_samples = Vec::new();
    let mut propose_errors = 0usize;
    let mut replay_samples = Vec::new();
    let mut replay_errors = 0usize;
    let mut propose_replay_check = None;

    if !args.skip_network {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
        let addr = format!("127.0.0.1:{port}");
        let manager = owner_transport.iface_manager();
        let (server, started) = TcpServer::new(addr.clone(), manager.clone()).with_startup_result();
        manager.lock().await.spawn(server, TcpServer::spawn);
        started.await??;

        let runner = service.clone();
        let service_task = tokio::spawn(async move {
            let _ = runner.run().await;
        });

        let client_id = PrivateIdentity::new_from_rand(OsRng);
        let client_transport =
            Arc::new(Transport::new(TransportConfig::new("scale-client", &client_id, false)));
        client_transport.iface_manager().lock().await.spawn(TcpClient::new(addr), TcpClient::spawn);
        tokio::time::sleep(Duration::from_millis(250)).await;

        // 5a. Cold lookups on a sample from active_set.
        let active_target = args.active_cap.min(active_set.len());
        let cold_active_count = args.lookups.min(active_target);
        let mut touched_active = Vec::with_capacity(cold_active_count);
        for &dest in active_set.iter().take(cold_active_count) {
            let t = Instant::now();
            match cold_read_once(&client_transport, &client_id, dest, OP_TIMEOUT).await {
                Ok(()) => {
                    let elapsed = t.elapsed();
                    if first_cold_read_ms.is_none() {
                        first_cold_read_ms = Some(elapsed.as_secs_f64() * 1_000.0);
                        startup_ready_ms = total_start.elapsed().as_secs_f64() * 1_000.0;
                    }
                    cold_samples.push(elapsed);
                    touched_active.push(dest);
                }
                Err(err) => {
                    cold_errors += 1;
                    push_err("cold_lookup", err.to_string());
                }
            }
        }

        // 5b. Warm lookups (repeated READs on touched active_set with bounded link pool).
        let mut pool = LinkPool::new(WARM_LINK_POOL_CAP.min(touched_active.len().max(1)));
        if !touched_active.is_empty() {
            for i in 0..args.lookups {
                let dest = touched_active[i % touched_active.len()];
                let t = Instant::now();
                match pool.get_or_open(&client_transport, &client_id, dest, OP_TIMEOUT).await {
                    Ok((resolved, link)) => {
                        let req = Request::read(random_req_id(), dest, system_clock() + 60);
                        match call(&client_transport, &link, &req, OP_TIMEOUT).await {
                            Ok(result) => {
                                let ok = result.status == Status::Applied
                                    && result
                                        .value
                                        .as_deref()
                                        .and_then(|v| resolved.verify_revision(v).ok())
                                        .is_some_and(|r| Some(r.id) == result.version);
                                if ok {
                                    warm_samples.push(t.elapsed());
                                } else {
                                    warm_errors += 1;
                                    push_err(
                                        "warm_lookup",
                                        format!("unexpected status/version {:?}", result.status),
                                    );
                                }
                            }
                            Err(err) => {
                                warm_errors += 1;
                                push_err("warm_lookup", err.to_string());
                            }
                        }
                    }
                    Err(err) => {
                        warm_errors += 1;
                        push_err("warm_lookup", err.to_string());
                    }
                }
            }
        }
        pool.close_all(&client_transport).await;
        snapshots.push(snapshot(
            "after_warm_set",
            &args.dir,
            registered_destinations,
            active_owners,
            resident_revisions,
            resident_revision_bytes,
        )?);

        // 5c. Cold churn on distinct hashes from cold_set.
        let churn_count = args.lookups.min(cold_set.len());
        for &dest in cold_set.iter().take(churn_count) {
            let t = Instant::now();
            match cold_read_once(&client_transport, &client_id, dest, OP_TIMEOUT).await {
                Ok(()) => churn_samples.push(t.elapsed()),
                Err(err) => {
                    churn_errors += 1;
                    push_err("cold_churn", err.to_string());
                }
            }
        }
        snapshots.push(snapshot(
            "after_cold_churn",
            &args.dir,
            registered_destinations,
            active_owners,
            resident_revisions,
            resident_revision_bytes,
        )?);

        // 5d. PROPOSE + exact RequestId REPLAY on the long-history object.
        let (revs_before, bytes_before) = owner_stats(&service, &long_history_dest)?;
        let resolved = object::resolve(&client_transport, &long_history_dest, OP_TIMEOUT).await?;
        let link = object::open_link(&client_transport, &client_id, &resolved, OP_TIMEOUT).await?;
        let read_req = Request::read(random_req_id(), long_history_dest, system_clock() + 60);
        let head_res = call(&client_transport, &link, &read_req, OP_TIMEOUT).await?;
        let head_id = head_res.version.ok_or("long-history READ returned no head version")?;

        let propose_req = Request::propose(
            random_req_id(),
            long_history_dest,
            head_id,
            make_body(999_999, manifest.payload_bytes),
            system_clock() + 120,
        );
        let t = Instant::now();
        let prop_res = call(&client_transport, &link, &propose_req, OP_TIMEOUT).await;
        let propose_elapsed = t.elapsed();
        let prop_res = match prop_res {
            Ok(res) if res.status == Status::Applied => {
                propose_samples.push(propose_elapsed);
                res
            }
            Ok(res) => {
                propose_errors += 1;
                push_err("propose", format!("status {:?}", res.status));
                res
            }
            Err(err) => {
                let _ = client_transport.teardown_link(&link).await;
                return Err(format!("propose failed: {err}").into());
            }
        };
        let prop_bytes = prop_res.value.as_deref().ok_or("PROPOSE returned no value")?;
        let prop_rev = resolved.verify_revision(prop_bytes)?;
        if Some(prop_rev.id) != prop_res.version {
            return Err("PROPOSE version mismatch".into());
        }
        let (revs_after_propose, bytes_after_propose) = owner_stats(&service, &long_history_dest)?;
        resident_revisions += revs_after_propose.saturating_sub(revs_before);
        resident_revision_bytes += bytes_after_propose.saturating_sub(bytes_before);

        // Exact RequestId replay.
        let t = Instant::now();
        let replay_res = call(&client_transport, &link, &propose_req, OP_TIMEOUT).await;
        let replay_elapsed = t.elapsed();
        let replay_res = match replay_res {
            Ok(res) if res.status == Status::Applied => {
                replay_samples.push(replay_elapsed);
                res
            }
            Ok(res) => {
                replay_errors += 1;
                push_err("replay", format!("status {:?}", res.status));
                res
            }
            Err(err) => {
                let _ = client_transport.teardown_link(&link).await;
                return Err(format!("replay failed: {err}").into());
            }
        };
        let (revs_after_replay, bytes_after_replay) = owner_stats(&service, &long_history_dest)?;
        let exact_replay_match = replay_res.status == prop_res.status
            && replay_res.version == prop_res.version
            && replay_res.value == prop_res.value;
        let duplicate_commits = revs_after_replay.saturating_sub(revs_after_propose);
        if duplicate_commits != 0 || !exact_replay_match {
            replay_errors += 1;
            push_err(
                "replay_verify",
                format!(
                    "duplicate_commits={duplicate_commits} exact_replay_match={exact_replay_match}"
                ),
            );
        }

        propose_replay_check = Some(ProposeReplayCheck {
            object: manifest.long_history_object.clone(),
            revisions_before: revs_before,
            bytes_before,
            revisions_after_propose: revs_after_propose,
            bytes_after_propose,
            revisions_after_replay: revs_after_replay,
            bytes_after_replay,
            duplicate_commits,
            exact_replay_match,
            propose_ms: propose_elapsed.as_secs_f64() * 1_000.0,
            replay_ms: replay_elapsed.as_secs_f64() * 1_000.0,
        });

        let _ = client_transport.teardown_link(&link).await;
        drop(client_transport);
        tokio::time::sleep(Duration::from_millis(200)).await;
        snapshots.push(snapshot(
            "after_client_teardown",
            &args.dir,
            registered_destinations,
            active_owners,
            resident_revisions,
            resident_revision_bytes,
        )?);
        service_task.abort();
    }

    let report = BenchReport {
        mode: "baseline".into(),
        dir: args.dir.display().to_string(),
        objects: manifest.objects,
        revisions_per_object: manifest.revisions_per_object,
        long_history_revisions: manifest.long_history_revisions,
        payload_bytes: manifest.payload_bytes,
        active_cap: args.active_cap,
        lookups: args.lookups,
        skip_network: args.skip_network,
        timings: Timings {
            db_open_ms,
            key_load_ms,
            owner_open_ms,
            transport_register_ms,
            first_cold_read_ms,
            startup_ready_ms,
        },
        snapshots,
        residency: None,
        cold_lookup: LatencyStats::from_samples(cold_samples, cold_errors),
        warm_lookup: LatencyStats::from_samples(warm_samples, warm_errors),
        cold_churn: LatencyStats::from_samples(churn_samples, churn_errors),
        propose: LatencyStats::from_samples(propose_samples, propose_errors),
        replay: LatencyStats::from_samples(replay_samples, replay_errors),
        propose_replay_check,
        error_samples,
    };

    print_markdown_summary(&report);
    if let Some(out) = &args.out {
        if let Some(parent) = out.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(out, serde_json::to_vec_pretty(&report)?)?;
        eprintln!("wrote JSON report to {}", out.display());
    }
    Ok(())
}

fn stored_object_stats(store: &SqliteStore, dest: &Destination) -> Res<(usize, usize)> {
    let mut from_seq = 0u64;
    let mut total_revs = 0usize;
    let mut total_bytes = 0usize;
    loop {
        let page = store.load_records_page(dest, from_seq, 512)?;
        if page.is_empty() {
            break;
        }
        let len = page.len();
        total_revs += len;
        total_bytes += page.iter().map(|(_, b)| b.len()).sum::<usize>();
        let last_seq = page.last().map(|(seq, _)| *seq).unwrap_or(from_seq);
        if len < 512 {
            break;
        }
        from_seq = last_seq.saturating_add(1);
    }
    Ok((total_revs, total_bytes))
}

fn live_snapshot(
    stage: &str,
    dir: &Path,
    transport: &Transport,
    service: &OwnerService,
) -> Res<MemSnapshot> {
    let ds = transport.lazy_destination_stats();
    let os = service.memory_stats();
    snapshot(
        stage,
        dir,
        ds.pinned_destinations + ds.lazy_active_destinations,
        os.pinned_owners + os.lazy_active_owners,
        os.resident_revisions,
        os.resident_revision_bytes,
    )
}

async fn run_lazy(args: &Args) -> Res<()> {
    let manifest_bytes = std::fs::read(args.dir.join(MANIFEST_JSON))?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)?;
    let long_history_dest = decode_dest(&manifest.long_history_object)?;
    let active_set: Vec<Destination> =
        manifest.active_set.iter().map(|s| decode_dest(s)).collect::<Res<_>>()?;
    let cold_set: Vec<Destination> =
        manifest.cold_set.iter().map(|s| decode_dest(s)).collect::<Res<_>>()?;

    let mut snapshots = Vec::new();
    let mut error_samples = Vec::new();
    let mut push_err = |label: &str, err: String| {
        if error_samples.len() < 16 {
            error_samples.push(format!("{label}: {err}"));
        }
    };

    let total_start = Instant::now();

    // 1. Open SQLite owner store.
    let t = Instant::now();
    let store = Arc::new(SqliteStore::open(args.dir.join(OWNER_DB))?);
    let db_open_ms = t.elapsed().as_secs_f64() * 1_000.0;
    snapshots.push(snapshot("after_db_open", &args.dir, 0, 0, 0, 0)?);

    // 2. Open SQLite key provider (no preloading in RAM).
    let t = Instant::now();
    let keys = Arc::new(SqliteKeyProvider::open(&args.dir.join(KEYS_DB))?);
    let key_load_ms = t.elapsed().as_secs_f64() * 1_000.0;

    // 3. Create Transport with RdoDestinationResolver + OwnerService::with_lazy.
    let owner_node_id = PrivateIdentity::new_from_rand(OsRng);
    let owner_transport =
        Arc::new(Transport::new(TransportConfig::new("scale-owner-lazy", &owner_node_id, false)));
    let resolver = Arc::new(RdoDestinationResolver::new(store.clone(), keys.clone()));
    owner_transport.set_destination_resolver(
        resolver,
        LazyDestinationConfig {
            max_active_destinations: args.active_cap,
            ..LazyDestinationConfig::default()
        },
    );
    let mut cfg = LazyOwnerConfig::new(store.clone(), keys);
    cfg.max_active_owners = args.active_cap;
    cfg.history_window = 2;
    let service = Arc::new(OwnerService::with_lazy(
        owner_transport.clone(),
        Arc::new(Everyone),
        system_clock,
        cfg,
    ));

    let owner_open_ms = 0.0;
    let transport_register_ms = 0.0;
    snapshots.push(live_snapshot("after_owner_open", &args.dir, &owner_transport, &service)?);
    snapshots.push(live_snapshot(
        "after_transport_register",
        &args.dir,
        &owner_transport,
        &service,
    )?);

    let mut first_cold_read_ms = None;
    let mut startup_ready_ms = total_start.elapsed().as_secs_f64() * 1_000.0;
    let mut cold_samples = Vec::new();
    let mut cold_errors = 0usize;
    let mut warm_samples = Vec::new();
    let mut warm_errors = 0usize;
    let mut churn_samples = Vec::new();
    let mut churn_errors = 0usize;
    let mut propose_samples = Vec::new();
    let mut propose_errors = 0usize;
    let mut replay_samples = Vec::new();
    let mut replay_errors = 0usize;
    let mut propose_replay_check = None;

    if !args.skip_network {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
        let addr = format!("127.0.0.1:{port}");
        let manager = owner_transport.iface_manager();
        let (server, started) = TcpServer::new(addr.clone(), manager.clone()).with_startup_result();
        manager.lock().await.spawn(server, TcpServer::spawn);
        started.await??;

        let runner = service.clone();
        let service_task = tokio::spawn(async move {
            let _ = runner.run().await;
        });

        let client_id = PrivateIdentity::new_from_rand(OsRng);
        let client_transport =
            Arc::new(Transport::new(TransportConfig::new("scale-client", &client_id, false)));
        client_transport.iface_manager().lock().await.spawn(TcpClient::new(addr), TcpClient::spawn);
        tokio::time::sleep(Duration::from_millis(250)).await;

        // 5a. Cold lookups on a sample from active_set.
        let active_target = args.active_cap.min(active_set.len());
        let cold_active_count = args.lookups.min(active_target);
        let mut touched_active = Vec::with_capacity(cold_active_count);
        for &dest in active_set.iter().take(cold_active_count) {
            let t = Instant::now();
            match cold_read_once(&client_transport, &client_id, dest, OP_TIMEOUT).await {
                Ok(()) => {
                    let elapsed = t.elapsed();
                    if first_cold_read_ms.is_none() {
                        first_cold_read_ms = Some(elapsed.as_secs_f64() * 1_000.0);
                        startup_ready_ms = total_start.elapsed().as_secs_f64() * 1_000.0;
                    }
                    cold_samples.push(elapsed);
                    touched_active.push(dest);
                }
                Err(err) => {
                    cold_errors += 1;
                    push_err("cold_lookup", err.to_string());
                }
            }
        }

        // 5b. Warm lookups.
        let mut pool = LinkPool::new(WARM_LINK_POOL_CAP.min(touched_active.len().max(1)));
        if !touched_active.is_empty() {
            for i in 0..args.lookups {
                let dest = touched_active[i % touched_active.len()];
                let t = Instant::now();
                match pool.get_or_open(&client_transport, &client_id, dest, OP_TIMEOUT).await {
                    Ok((resolved, link)) => {
                        let req = Request::read(random_req_id(), dest, system_clock() + 60);
                        match call(&client_transport, &link, &req, OP_TIMEOUT).await {
                            Ok(result) => {
                                let ok = result.status == Status::Applied
                                    && result
                                        .value
                                        .as_deref()
                                        .and_then(|v| resolved.verify_revision(v).ok())
                                        .is_some_and(|r| Some(r.id) == result.version);
                                if ok {
                                    warm_samples.push(t.elapsed());
                                } else {
                                    warm_errors += 1;
                                    push_err(
                                        "warm_lookup",
                                        format!("unexpected status/version {:?}", result.status),
                                    );
                                }
                            }
                            Err(err) => {
                                warm_errors += 1;
                                push_err("warm_lookup", err.to_string());
                            }
                        }
                    }
                    Err(err) => {
                        warm_errors += 1;
                        push_err("warm_lookup", err.to_string());
                    }
                }
            }
        }
        pool.close_all(&client_transport).await;
        snapshots.push(live_snapshot("after_warm_set", &args.dir, &owner_transport, &service)?);

        // 5c. Cold churn on distinct hashes from cold_set.
        let churn_count = args.lookups.min(cold_set.len());
        for &dest in cold_set.iter().take(churn_count) {
            let t = Instant::now();
            match cold_read_once(&client_transport, &client_id, dest, OP_TIMEOUT).await {
                Ok(()) => churn_samples.push(t.elapsed()),
                Err(err) => {
                    churn_errors += 1;
                    push_err("cold_churn", err.to_string());
                }
            }
        }
        snapshots.push(live_snapshot("after_cold_churn", &args.dir, &owner_transport, &service)?);

        // 5d. PROPOSE + exact RequestId REPLAY on the long-history object.
        let (revs_before, bytes_before) = stored_object_stats(&store, &long_history_dest)?;
        let resolved = object::resolve(&client_transport, &long_history_dest, OP_TIMEOUT).await?;
        let link = object::open_link(&client_transport, &client_id, &resolved, OP_TIMEOUT).await?;
        let read_req = Request::read(random_req_id(), long_history_dest, system_clock() + 60);
        let head_res = call(&client_transport, &link, &read_req, OP_TIMEOUT).await?;
        let head_id = head_res.version.ok_or("long-history READ returned no head version")?;

        let propose_req = Request::propose(
            random_req_id(),
            long_history_dest,
            head_id,
            make_body(999_999, manifest.payload_bytes),
            system_clock() + 120,
        );
        let t = Instant::now();
        let prop_res = call(&client_transport, &link, &propose_req, OP_TIMEOUT).await;
        let propose_elapsed = t.elapsed();
        let prop_res = match prop_res {
            Ok(res) if res.status == Status::Applied => {
                propose_samples.push(propose_elapsed);
                res
            }
            Ok(res) => {
                propose_errors += 1;
                push_err("propose", format!("status {:?}", res.status));
                res
            }
            Err(err) => {
                let _ = client_transport.teardown_link(&link).await;
                return Err(format!("propose failed: {err}").into());
            }
        };
        let prop_bytes = prop_res.value.as_deref().ok_or("PROPOSE returned no value")?;
        let prop_rev = resolved.verify_revision(prop_bytes)?;
        if Some(prop_rev.id) != prop_res.version {
            return Err("PROPOSE version mismatch".into());
        }
        let (revs_after_propose, bytes_after_propose) =
            stored_object_stats(&store, &long_history_dest)?;

        let t = Instant::now();
        let replay_res = call(&client_transport, &link, &propose_req, OP_TIMEOUT).await;
        let replay_elapsed = t.elapsed();
        let replay_res = match replay_res {
            Ok(res) if res.status == Status::Applied => {
                replay_samples.push(replay_elapsed);
                res
            }
            Ok(res) => {
                replay_errors += 1;
                push_err("replay", format!("status {:?}", res.status));
                res
            }
            Err(err) => {
                let _ = client_transport.teardown_link(&link).await;
                return Err(format!("replay failed: {err}").into());
            }
        };
        let (revs_after_replay, bytes_after_replay) =
            stored_object_stats(&store, &long_history_dest)?;
        let exact_replay_match = replay_res.status == prop_res.status
            && replay_res.version == prop_res.version
            && replay_res.value == prop_res.value;
        let duplicate_commits = revs_after_replay.saturating_sub(revs_after_propose);
        if duplicate_commits != 0 || !exact_replay_match {
            replay_errors += 1;
            push_err(
                "replay_verify",
                format!(
                    "duplicate_commits={duplicate_commits} exact_replay_match={exact_replay_match}"
                ),
            );
        }

        propose_replay_check = Some(ProposeReplayCheck {
            object: manifest.long_history_object.clone(),
            revisions_before: revs_before,
            bytes_before,
            revisions_after_propose: revs_after_propose,
            bytes_after_propose,
            revisions_after_replay: revs_after_replay,
            bytes_after_replay,
            duplicate_commits,
            exact_replay_match,
            propose_ms: propose_elapsed.as_secs_f64() * 1_000.0,
            replay_ms: replay_elapsed.as_secs_f64() * 1_000.0,
        });

        let _ = client_transport.teardown_link(&link).await;
        drop(client_transport);
        tokio::time::sleep(Duration::from_millis(200)).await;
        snapshots.push(live_snapshot(
            "after_client_teardown",
            &args.dir,
            &owner_transport,
            &service,
        )?);
        service_task.abort();
    }

    let residency = Some(ResidencyReport::from_stats(
        owner_transport.lazy_destination_stats(),
        service.memory_stats(),
    ));

    let report = BenchReport {
        mode: "lazy".into(),
        dir: args.dir.display().to_string(),
        objects: manifest.objects,
        revisions_per_object: manifest.revisions_per_object,
        long_history_revisions: manifest.long_history_revisions,
        payload_bytes: manifest.payload_bytes,
        active_cap: args.active_cap,
        lookups: args.lookups,
        skip_network: args.skip_network,
        timings: Timings {
            db_open_ms,
            key_load_ms,
            owner_open_ms,
            transport_register_ms,
            first_cold_read_ms,
            startup_ready_ms,
        },
        snapshots,
        residency,
        cold_lookup: LatencyStats::from_samples(cold_samples, cold_errors),
        warm_lookup: LatencyStats::from_samples(warm_samples, warm_errors),
        cold_churn: LatencyStats::from_samples(churn_samples, churn_errors),
        propose: LatencyStats::from_samples(propose_samples, propose_errors),
        replay: LatencyStats::from_samples(replay_samples, replay_errors),
        propose_replay_check,
        error_samples,
    };

    print_markdown_summary(&report);
    if let Some(out) = &args.out {
        if let Some(parent) = out.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(out, serde_json::to_vec_pretty(&report)?)?;
        eprintln!("wrote JSON report to {}", out.display());
    }
    Ok(())
}

fn owner_stats(service: &OwnerService, dest: &Destination) -> Res<(usize, usize)> {
    let owner = service.owner(dest).ok_or("long-history owner missing from service")?;
    let guard = owner.lock().unwrap_or_else(|p| p.into_inner());
    let rev_count = guard.history().len();
    let rev_bytes = guard.history().iter().map(|r| r.bytes.len()).sum();
    Ok((rev_count, rev_bytes))
}

fn fmt_ms(v: Option<f64>) -> String {
    v.map_or_else(|| "-".into(), |ms| format!("{ms:.2}"))
}

fn print_markdown_summary(report: &BenchReport) {
    println!(
        "\n### RDO Owner Scale Benchmark ({}) — {} objects (long history = {} revs, payload = {} B)\n",
        report.mode, report.objects, report.long_history_revisions, report.payload_bytes
    );

    println!("#### Startup Timings (ms)\n");
    println!("| Metric | Value (ms) |");
    println!("| --- | ---: |");
    println!("| db_open_ms | {:.2} |", report.timings.db_open_ms);
    println!("| key_load_ms | {:.2} |", report.timings.key_load_ms);
    println!("| owner_open_ms | {:.2} |", report.timings.owner_open_ms);
    println!("| transport_register_ms | {:.2} |", report.timings.transport_register_ms);
    println!("| first_cold_read_ms | {} |", fmt_ms(report.timings.first_cold_read_ms));
    println!("| startup_ready_ms | {:.2} |", report.timings.startup_ready_ms);

    println!("\n#### Memory & Residency Snapshots\n");
    println!("| Stage | VmRSS (MiB) | RssAnon (MiB) | VmHWM (MiB) | owner.db (MiB) | WAL (MiB) | Reg Dests | Active Owners | Res Revs | Res Rev MiB |");
    println!("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
    for s in &report.snapshots {
        println!(
            "| {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {} | {} | {} | {:.2} |",
            s.stage,
            s.vm_rss_kib as f64 / 1024.0,
            s.rss_anon_kib as f64 / 1024.0,
            s.vm_hwm_kib as f64 / 1024.0,
            s.owner_db_bytes as f64 / (1024.0 * 1024.0),
            s.owner_wal_bytes as f64 / (1024.0 * 1024.0),
            s.registered_destinations,
            s.active_owners,
            s.resident_revisions,
            s.resident_revision_bytes as f64 / (1024.0 * 1024.0),
        );
    }

    if !report.skip_network {
        println!("\n#### Network Operation Latencies (ms)\n");
        println!("| Operation | OK | Errors | p50 | p95 | p99 | max |");
        println!("| --- | ---: | ---: | ---: | ---: | ---: | ---: |");
        for (name, stats) in [
            ("cold_lookup", &report.cold_lookup),
            ("warm_lookup", &report.warm_lookup),
            ("cold_churn", &report.cold_churn),
            ("propose", &report.propose),
            ("replay", &report.replay),
        ] {
            println!(
                "| {name} | {} | {} | {} | {} | {} | {} |",
                stats.count,
                stats.errors,
                fmt_ms(stats.p50_ms),
                fmt_ms(stats.p95_ms),
                fmt_ms(stats.p99_ms),
                fmt_ms(stats.max_ms),
            );
        }

        if let Some(r) = &report.residency {
            println!("\n#### Lazy Residency Counters\n");
            println!(
                "- destinations: pinned = {}, active = {}, leases = {}, cold_hits = {}, warm_hits = {}, evictions = {}, overload_drops = {}, negative_hits = {}, in_links = {}",
                r.pinned_destinations,
                r.lazy_active_destinations,
                r.live_destination_leases,
                r.dest_cold_hits,
                r.dest_warm_hits,
                r.dest_evictions,
                r.dest_overload_drops,
                r.dest_negative_hits,
                r.in_links_len,
            );
            println!(
                "- owners: pinned = {}, active = {}, leases = {}, resident_revs = {}, resident_rev_bytes = {}, cold_hits = {}, warm_hits = {}, singleflight_coalesced = {}, evictions = {}, overload_drops = {}, changed_queue = {} (overflowed = {})",
                r.pinned_owners,
                r.lazy_active_owners,
                r.live_owner_leases,
                r.resident_revisions,
                r.resident_revision_bytes,
                r.owner_cold_hits,
                r.owner_warm_hits,
                r.singleflight_coalesced,
                r.owner_evictions,
                r.owner_overload_drops,
                r.changed_queue_len,
                r.changed_overflowed,
            );
        }

        if let Some(check) = &report.propose_replay_check {
            println!(
                "\nLong-history PROPOSE+REPLAY check (`{}`): revs {} -> {} -> {} (duplicate_commits = {}, exact_replay_match = {}, bytes {} -> {} -> {})",
                check.object,
                check.revisions_before,
                check.revisions_after_propose,
                check.revisions_after_replay,
                check.duplicate_commits,
                check.exact_replay_match,
                check.bytes_before,
                check.bytes_after_propose,
                check.bytes_after_replay,
            );
        }
    }

    if !report.error_samples.is_empty() {
        println!("\nErrors (first {}):", report.error_samples.len());
        for err in &report.error_samples {
            println!("- {err}");
        }
    }
}

fn main() -> Res<()> {
    let args = Args::parse();
    match args.mode {
        Mode::Seed => run_seed(&args),
        Mode::Baseline => {
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            rt.block_on(run_baseline(&args))
        }
        Mode::Lazy => {
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            rt.block_on(run_lazy(&args))
        }
    }
}
