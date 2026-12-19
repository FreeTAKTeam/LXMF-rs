//! Stamps for this node's own announces (RNS 1.6 `Destination._await_stamp`
//! and the `.dstamp` store in `RNS/Stamps.py`).
//!
//! A destination mines one stamp over its announce material, keeps it in
//! memory and on disk, and appends it to every announce. The stamp only
//! depends on the destination's keys and name, so it is mined once.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rand_core::OsRng;
use rmpv::Value;
use rns_core::stamp::{
    generate_stamp, stamp_valid, stamp_value, AnnounceStampExtension, StampCost, StampValue,
    COST_FP, LINK_COST_CAP, STAMP_LENGTH,
};
use tokio::sync::Mutex;

use crate::destination::SingleInputDestination;
use crate::error::RnsError;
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

/// `Destination._await_stamp`: makes sure `destination` carries a stamp of at
/// least `emission.value`, loading it from `store` or mining it on a blocking
/// thread (which can take seconds at the default 25.0), then storing it.
/// The announced Link cost is refreshed either way.
pub async fn ensure_destination_stamp(
    destination: &Arc<Mutex<SingleInputDestination>>,
    emission: AnnounceStampEmission,
    store: Option<&Path>,
) -> Result<StampValue, RnsError> {
    let link_cost = emission.capped_link_cost();
    let (hash, material) = {
        let mut destination = destination.lock().await;
        let material = destination.announce_stamp_material();
        if let Some(mut current) = destination.announce_stamp().copied() {
            if stamp_valid(&current.stamp, emission.value, &material) {
                current.link_cost = link_cost;
                destination.set_announce_stamp(Some(current));
                return Ok(stamp_value(&material, &current.stamp));
            }
        }
        (destination.desc.address_hash, material)
    };

    let loaded =
        store.and_then(|dir| load_destination_stamp(dir, &hash, &material, emission.value));
    let (stamp, value) = match loaded {
        Some(found) => found,
        None => {
            let target = emission.value;
            let search = tokio::task::spawn_blocking(move || {
                generate_stamp(&material, target, &mut OsRng, None, || false).found()
            });
            let found = search.await.map_err(|_| RnsError::CryptoError)?;
            let (stamp, value) = found.ok_or(RnsError::CryptoError)?;
            if let Some(dir) = store {
                if let Err(err) = store_destination_stamp(dir, &hash, &stamp, value) {
                    log::warn!("destination stamp for {hash} not persisted: {err}");
                }
            }
            log::debug!("mined announce stamp for {hash} with value {}", value.as_f64());
            (stamp, value)
        }
    };
    let extension = AnnounceStampExtension { flags: 0, stamp, link_cost };
    destination.lock().await.set_announce_stamp(Some(extension));
    Ok(value)
}

#[cfg(test)]
#[path = "destination_stamp_tests.rs"]
mod tests;
