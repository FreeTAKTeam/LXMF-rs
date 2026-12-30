//! Starts an owner node in one of the two modes and measures it.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use rand_core::OsRng;
use rdo_core::rns::{
    object, system_clock, KeyError, KeyProvider, LazyOwnerConfig, OwnerService,
    RdoDestinationResolver,
};
use rdo_core::{Destination, Owner, Policy, PublicIdentity, SigningIdentity, SqliteStore};
use rns_transport::identity::PrivateIdentity;
use rns_transport::transport::{LazyDestinationConfig, Transport, TransportConfig};
use rusqlite::{Connection, OpenFlags};

use super::report::{
    live_snapshot, print_markdown_summary, snapshot, BenchReport, MemSnapshot, ResidencyReport,
    Timings,
};
use super::workload::{self, Node, Outcome};
use super::{Args, Manifest, Res, KEYS_DB, MANIFEST_JSON, OWNER_DB};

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

struct Everyone;

impl Policy for Everyone {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
}

fn read_manifest(args: &Args) -> Res<Manifest> {
    Ok(serde_json::from_slice(&std::fs::read(args.dir.join(MANIFEST_JSON))?)?)
}

/// Opens and registers every object at startup.
pub async fn run_baseline(args: &Args) -> Res<()> {
    let manifest = read_manifest(args)?;
    let mut snapshots = Vec::new();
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
    for &(dest, priv_bytes) in &keys {
        let owner =
            Owner::open_object(SigningIdentity::from_private_bytes(&priv_bytes), store.clone())?;
        if owner.object() != dest {
            return Err("opened object destination mismatch".into());
        }
        service.add(owner);
    }
    let owner_open_ms = t.elapsed().as_secs_f64() * 1_000.0;
    snapshots.push(live_snapshot("after_owner_open", &args.dir, &owner_transport, &service)?);

    // 4. Register all N destinations with the transport.
    let t = Instant::now();
    for &(_dest, priv_bytes) in &keys {
        let priv_id = PrivateIdentity::from_private_key_bytes(&priv_bytes)
            .map_err(|e| format!("invalid private key: {e:?}"))?;
        object::register(&owner_transport, &priv_id).await;
    }
    let transport_register_ms = t.elapsed().as_secs_f64() * 1_000.0;
    drop(keys);
    snapshots.push(live_snapshot(
        "after_transport_register",
        &args.dir,
        &owner_transport,
        &service,
    )?);
    let timings = Timings {
        db_open_ms,
        key_load_ms,
        owner_open_ms,
        transport_register_ms,
        first_cold_read_ms: None,
        startup_ready_ms: total_start.elapsed().as_secs_f64() * 1_000.0,
    };
    let node = Node { store, transport: owner_transport, service };
    finish("baseline", args, manifest, node, timings, snapshots, total_start).await
}

/// Opens and registers nothing until it is asked for.
pub async fn run_lazy(args: &Args) -> Res<()> {
    let manifest = read_manifest(args)?;
    let mut snapshots = Vec::new();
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

    snapshots.push(live_snapshot("after_owner_open", &args.dir, &owner_transport, &service)?);
    let timings = Timings {
        db_open_ms,
        key_load_ms,
        owner_open_ms: 0.0,
        transport_register_ms: 0.0,
        first_cold_read_ms: None,
        startup_ready_ms: total_start.elapsed().as_secs_f64() * 1_000.0,
    };
    let node = Node { store, transport: owner_transport, service };
    finish("lazy", args, manifest, node, timings, snapshots, total_start).await
}

async fn finish(
    mode: &str,
    args: &Args,
    manifest: Manifest,
    node: Node,
    mut timings: Timings,
    mut snapshots: Vec<MemSnapshot>,
    total_start: Instant,
) -> Res<()> {
    let outcome = if args.skip_network {
        Outcome { startup_ready_ms: timings.startup_ready_ms, ..Outcome::default() }
    } else {
        workload::run(args, &manifest, &node, total_start).await?
    };
    timings.first_cold_read_ms = outcome.first_cold_read_ms;
    timings.startup_ready_ms = outcome.startup_ready_ms;
    snapshots.extend(outcome.snapshots);
    let residency = ResidencyReport::from_stats(
        node.transport.lazy_destination_stats(),
        node.service.memory_stats(),
    );
    let report = BenchReport {
        mode: mode.into(),
        dir: args.dir.display().to_string(),
        objects: manifest.objects,
        revisions_per_object: manifest.revisions_per_object,
        long_history_revisions: manifest.long_history_revisions,
        payload_bytes: manifest.payload_bytes,
        active_cap: args.active_cap,
        lookups: args.lookups,
        skip_network: args.skip_network,
        timings,
        snapshots,
        residency: Some(residency),
        cold_lookup: outcome.cold_lookup,
        warm_lookup: outcome.warm_lookup,
        cold_churn: outcome.cold_churn,
        propose: outcome.propose,
        replay: outcome.replay,
        propose_replay_check: outcome.propose_replay_check,
        error_samples: outcome.error_samples,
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
