//! Stamps for this node's own announces (RNS 1.6 `Destination._await_stamp`
//! and the `.dstamp` store in `RNS/Stamps.py`).
//!
//! A destination mines one stamp over its announce material, keeps it in
//! memory and on disk, and appends it to every announce. The stamp only
//! depends on the destination's keys and name, so it is mined once.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use rand_core::OsRng;
use rmpv::Value;
use rns_core::stamp::{
    generate_stamp, stamp_valid, stamp_value, AnnounceStampExtension, StampCost, StampSearch,
    StampValue, COST_FP, LINK_COST_CAP, STAMP_LENGTH,
};
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::destination::SingleInputDestination;
use crate::hash::AddressHash;

/// `RNS.Stamps.DESTINATION_STAMP_EXTENSION`.
pub const DESTINATION_STAMP_EXTENSION: &str = "dstamp";
/// `RNS.Stamps.STAMP_FILE_VERSION`.
pub const STAMP_FILE_VERSION: u64 = 1;

/// What to mine for own announces: the target value (`DESTINATION_VALUE`,
/// 25.0 upstream, which never mines below it) and the Link request cost to
/// announce (`LR_COST`, 12.5, at most [`LINK_COST_CAP`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnnounceStampEmission {
    pub value: StampCost,
    pub link_cost: StampCost,
}

impl Default for AnnounceStampEmission {
    fn default() -> Self {
        Self { value: StampCost::DESTINATION_VALUE, link_cost: StampCost::LINK_REQUEST_COST }
    }
}

impl AnnounceStampEmission {
    /// The Link cost clamped to [`LINK_COST_CAP`] (`Destination.set_link_cost`).
    pub fn capped_link_cost(&self) -> StampCost {
        StampCost::from_fp_saturating(u32::from(self.link_cost.fp()).min(LINK_COST_CAP * COST_FP))
    }
}

/// `stamps/<hex hash>.dstamp` under `dir`.
pub fn destination_stamp_file(dir: &Path, destination_hash: &AddressHash) -> PathBuf {
    dir.join(format!("{}.{DESTINATION_STAMP_EXTENSION}", hex::encode(destination_hash.as_slice())))
}

/// `store_destination_stamp`: msgpack `{v, stamp, value, generated}`,
/// written through a temporary file and renamed into place.
pub fn store_destination_stamp(
    dir: &Path,
    destination_hash: &AddressHash,
    stamp: &[u8; STAMP_LENGTH],
    value: StampValue,
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let generated = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let entry = Value::Map(vec![
        (Value::from("v"), Value::from(STAMP_FILE_VERSION)),
        (Value::from("stamp"), Value::Binary(stamp.to_vec())),
        (Value::from("value"), Value::F64(value.as_f64())),
        (Value::from("generated"), Value::F64(generated)),
    ]);
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &entry).map_err(io::Error::other)?;
    let path = destination_stamp_file(dir, destination_hash);
    let temp =
        path.with_extension(format!("{DESTINATION_STAMP_EXTENSION}.{}.tmp", std::process::id()));
    fs::write(&temp, bytes)?;
    fs::rename(&temp, &path)
}

/// `load_destination_stamp`: the stored stamp if it is a 14-byte stamp of
/// this version that still meets `required` over `material`; otherwise
/// `None`, so the caller mines a new one.
pub fn load_destination_stamp(
    dir: &Path,
    destination_hash: &AddressHash,
    material: &[u8],
    required: StampCost,
) -> Option<([u8; STAMP_LENGTH], StampValue)> {
    let path = destination_stamp_file(dir, destination_hash);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
        Err(err) => {
            log::warn!("ignoring unreadable destination stamp {}: {err}", path.display());
            return None;
        }
    };
    let entry = match rmpv::decode::read_value(&mut bytes.as_slice()) {
        Ok(entry) => entry,
        Err(err) => {
            log::warn!("ignoring malformed destination stamp {}: {err}", path.display());
            return None;
        }
    };
    let field = |name: &str| {
        entry.as_map()?.iter().find(|(key, _)| key.as_str() == Some(name)).map(|(_, v)| v)
    };
    if field("v").and_then(Value::as_u64) != Some(STAMP_FILE_VERSION) {
        return None;
    }
    let stamp: [u8; STAMP_LENGTH] = field("stamp")?.as_slice()?.try_into().ok()?;
    if !stamp_valid(&stamp, required, material) {
        log::debug!("stored stamp {} is below the required value", path.display());
        return None;
    }
    Some((stamp, stamp_value(material, &stamp)))
}

/// The cheap half of [`ensure_destination_stamp`]: keeps a stamp already
/// held that still meets `emission.value`, or loads one from `store`. `None`
/// means a stamp has to be mined.
pub async fn prepare_destination_stamp(
    destination: &Arc<Mutex<SingleInputDestination>>,
    emission: AnnounceStampEmission,
    store: Option<&Path>,
) -> Option<StampValue> {
    let link_cost = emission.capped_link_cost();
    let (hash, material) = {
        let destination = destination.lock().await;
        (destination.desc.address_hash, destination.announce_stamp_material())
    };
    if let Some(value) = keep_current(destination, &material, emission.value, link_cost).await {
        return Some(value);
    }
    let (stamp, value) = load_destination_stamp(store?, &hash, &material, emission.value)?;
    let extension = AnnounceStampExtension { flags: 0, stamp, link_cost };
    destination.lock().await.set_announce_stamp(Some(extension));
    Some(value)
}

/// `Destination._await_stamp`: makes sure `destination` carries a stamp of at
/// least `emission.value`, loading it from `store` or mining it on a blocking
/// thread (which can take seconds at the default 25.0), then storing it.
/// The announced Link cost is refreshed either way. Mining stops when
/// `cancel` fires (upstream `cancel_all_work` at shutdown) and returns
/// [`StampMiningError::Cancelled`].
///
/// One search runs per destination, as upstream keys its stamp queue by
/// destination: a call made while another is mining for the same
/// destination returns [`StampMiningError::Pending`] at once instead of
/// mining again.
pub async fn ensure_destination_stamp(
    destination: &Arc<Mutex<SingleInputDestination>>,
    emission: AnnounceStampEmission,
    store: Option<&Path>,
    cancel: &CancellationToken,
) -> Result<StampValue, StampMiningError> {
    if let Some(value) = prepare_destination_stamp(destination, emission, store).await {
        return Ok(value);
    }
    let link_cost = emission.capped_link_cost();
    let (hash, material) = {
        let destination = destination.lock().await;
        (destination.desc.address_hash, destination.announce_stamp_material())
    };
    let gate = mining_gate(&hash);
    let Ok(_mining) = gate.try_lock() else {
        return Err(StampMiningError::Pending);
    };
    // One search at a time across all destinations, so several destinations
    // announced together never take every core at once.
    let _search = tokio::select! {
        permit = mining_slot().acquire() => permit.map_err(|_| StampMiningError::Failed)?,
        () = cancel.cancelled() => return Err(StampMiningError::Cancelled),
    };
    // Another call may have finished mining just before this one.
    if let Some(value) = keep_current(destination, &material, emission.value, link_cost).await {
        return Ok(value);
    }

    let (stamp, value) = mine_in_parallel(material, emission.value, cancel).await?;
    if let Some(dir) = store {
        if let Err(err) = store_destination_stamp(dir, &hash, &stamp, value) {
            log::warn!("destination stamp for {hash} not persisted: {err}");
        }
    }
    log::debug!("mined announce stamp for {hash} with value {}", value.as_f64());
    let extension = AnnounceStampExtension { flags: 0, stamp, link_cost };
    destination.lock().await.set_announce_stamp(Some(extension));
    Ok(value)
}

/// Why [`ensure_destination_stamp`] has no stamp to offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StampMiningError {
    /// Another call is mining for this destination right now.
    Pending,
    /// The cancellation token fired.
    Cancelled,
    /// A search thread failed.
    Failed,
}

/// Keeps the destination's current stamp if it still meets `target`,
/// refreshing only the announced Link cost.
async fn keep_current(
    destination: &Arc<Mutex<SingleInputDestination>>,
    material: &[u8],
    target: StampCost,
    link_cost: StampCost,
) -> Option<StampValue> {
    let mut destination = destination.lock().await;
    let mut current = destination.announce_stamp().copied()?;
    if !stamp_valid(&current.stamp, target, material) {
        return None;
    }
    current.link_cost = link_cost;
    destination.set_announce_stamp(Some(current));
    Some(stamp_value(material, &current.stamp))
}

fn mining_slot() -> &'static Semaphore {
    static SLOT: Semaphore = Semaphore::const_new(1);
    &SLOT
}

fn mining_gate(hash: &AddressHash) -> Arc<Mutex<()>> {
    static GATES: OnceLock<std::sync::Mutex<HashMap<AddressHash, Arc<Mutex<()>>>>> =
        OnceLock::new();
    let gates = GATES.get_or_init(Default::default);
    let mut gates = gates.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    gates.entry(*hash).or_default().clone()
}

/// Searches on half the cores, at least one, at a lowered priority.
/// Upstream uses one worker per core (half above 12) at niceness 16; a
/// daemon keeps the other half so links and keepalives stay on time while
/// it mines. The first stamp found stops the
/// rest. Plain threads, not the runtime's blocking pool, so a shutdown never
/// waits on a search.
async fn mine_in_parallel(
    material: Vec<u8>,
    target: StampCost,
    cancel: &CancellationToken,
) -> Result<([u8; STAMP_LENGTH], StampValue), StampMiningError> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let workers = (cores / 2).max(1);
    let material = Arc::new(material);
    let done = CancellationToken::new();
    let (results, mut found_rx) = tokio::sync::mpsc::channel(workers);
    for _ in 0..workers {
        let (material, stop, found) = (material.clone(), cancel.clone(), done.clone());
        let results = results.clone();
        let spawned = std::thread::Builder::new().name("stamp-miner".into()).spawn(move || {
            lower_thread_priority();
            let stopped = || stop.is_cancelled() || found.is_cancelled();
            let search = generate_stamp(&material, target, &mut OsRng, None, stopped);
            found.cancel();
            // The receiver is gone only if the caller stopped waiting.
            let _ = results.blocking_send(search);
        });
        if spawned.is_err() {
            done.cancel();
            return Err(StampMiningError::Failed);
        }
    }
    drop(results);
    let mut found = None;
    while let Some(search) = found_rx.recv().await {
        if let StampSearch::Found { result, value, .. } = search {
            found.get_or_insert((result, value));
        }
    }
    found.ok_or(if cancel.is_cancelled() {
        StampMiningError::Cancelled
    } else {
        StampMiningError::Failed
    })
}

/// Upstream runs its stamp workers at niceness 16.
const MINER_NICENESS: i32 = 16;

/// Lowers the calling search thread's priority. On Linux a thread has its own
/// nice value, so the daemon's other threads keep theirs.
fn lower_thread_priority() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if let Err(err) = rustix::process::nice(MINER_NICENESS) {
        log::debug!("stamp search thread priority unchanged: {err}");
    }
}

#[cfg(test)]
#[path = "destination_stamp_tests.rs"]
mod tests;
