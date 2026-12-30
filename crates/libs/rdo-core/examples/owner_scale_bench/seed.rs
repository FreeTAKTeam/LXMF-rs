//! Writes the databases that a measurement opens.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use rdo_core::cbor::Value as Cbor;
use rdo_core::identity::sha256;
use rdo_core::revision::ONTOLOGY;
use rdo_core::{
    Destination, Digest, ObjectIdentity, Owner, Revision, SigningIdentity, SqliteStore,
};
use rusqlite::{params, Connection, OpenFlags};

use super::report::file_len;
use super::*;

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

pub fn make_body(seq: u64, payload_bytes: usize) -> BTreeMap<u64, Cbor> {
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

pub fn run_seed(args: &Args) -> Res<()> {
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
