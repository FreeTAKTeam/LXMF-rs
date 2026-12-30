//! Request replay records bound to (peer, Package, recipient, request ID).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::control::{Header, RequestId, MAX_CLOCK_SKEW_SECS};
use crate::error::{Result, RppError};
use crate::identity::{sha256, Destination};
use crate::store::atomic_write;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReplayKey {
    pub peer: Destination,
    pub package: Destination,
    pub recipient: Destination,
    pub request_id: RequestId,
}

impl ReplayKey {
    pub fn new(peer: Destination, header: &Header) -> Self {
        Self {
            peer,
            package: header.package_destination,
            recipient: header.recipient,
            request_id: header.request_id,
        }
    }
}

struct Entry {
    /// Request and response bytes; `None` for a request served before a restart.
    outcome: Option<(Vec<u8>, Vec<u8>)>,
    expires: u64,
}

/// One persisted record: the four 16-byte key parts and the expiry.
const RECORD: usize = 4 * 16 + 8;

/// Replay state. Requests issued before `started_at` are refused through their
/// expiry (RC1 "Preserve replay state across restart or refuse outstanding
/// requests"). A requester's clock may be ahead, so a request served before a
/// restart can be issued after `started_at`: only a cache from [`Self::open`]
/// remembers it and refuses the copy.
pub struct ReplayCache {
    entries: HashMap<ReplayKey, Entry>,
    started_at: u64,
    capacity: usize,
    path: Option<PathBuf>,
}

impl ReplayCache {
    pub fn new(started_at: u64, capacity: usize) -> Self {
        Self { entries: HashMap::new(), started_at, capacity, path: None }
    }

    /// Like [`Self::new`], but keeps the served request IDs in the file `path`,
    /// at most `capacity` of them. Use one file per cache.
    pub fn open(path: impl Into<PathBuf>, started_at: u64, capacity: usize) -> Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut cache = Self::new(started_at, capacity);
        match fs::read(&path) {
            Ok(bytes) => match decode(&bytes) {
                Some(entries) => cache.entries = entries,
                None => {
                    // Refuse everything the lost records could have covered.
                    log::warn!(
                        "rpp: replay state {} is corrupt; refusing requests issued in the next {MAX_CLOCK_SKEW_SECS} s",
                        path.display()
                    );
                    cache.started_at = started_at.saturating_add(MAX_CLOCK_SKEW_SECS + 1);
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        cache.path = Some(path);
        Ok(cache)
    }

    /// `Ok(Some(response))` for an identical retry, `Ok(None)` for new work.
    pub fn lookup(&self, key: &ReplayKey, request: &[u8], issued: u64) -> Result<Option<Vec<u8>>> {
        match self.entries.get(key) {
            Some(Entry { outcome: Some((served, response)), .. }) if served == request => {
                Ok(Some(response.clone()))
            }
            Some(Entry { outcome: Some(_), .. }) => Err(RppError::ReplayConflict),
            // Served before the restart; its Link and Resources are gone.
            Some(Entry { outcome: None, .. }) => Err(RppError::Expired),
            None if issued < self.started_at => Err(RppError::Expired),
            None => Ok(None),
        }
    }

    /// Records a served request. With a file, the record is on disk when this
    /// returns; on error nothing is recorded and the request must be refused.
    pub fn record(
        &mut self,
        key: ReplayKey,
        request: &[u8],
        response: &[u8],
        expires: u64,
        now: u64,
    ) -> Result<()> {
        self.entries.retain(|_, entry| entry.expires > now);
        if self.entries.len() >= self.capacity {
            return Err(RppError::Storage("replay cache full".into()));
        }
        let outcome = Some((request.to_vec(), response.to_vec()));
        self.entries.insert(key, Entry { outcome, expires });
        if let Some(path) = &self.path {
            if let Err(error) = save(path, &self.entries) {
                self.entries.remove(&key);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Whether this request ID was ever recorded for the key's peer/package.
    pub fn contains(&self, key: &ReplayKey) -> bool {
        self.entries.contains_key(key)
    }
}

/// Writes `SHA-256(records) ‖ records`, replacing the file atomically.
fn save(path: &Path, entries: &HashMap<ReplayKey, Entry>) -> Result<()> {
    let mut records = Vec::with_capacity(entries.len() * RECORD);
    for (key, entry) in entries {
        for part in [&key.peer, &key.package, &key.recipient, &key.request_id] {
            records.extend_from_slice(part);
        }
        records.extend_from_slice(&entry.expires.to_be_bytes());
    }
    let bytes = [&sha256(&records)[..], &records].concat();
    atomic_write(&path.with_extension("tmp"), path, &bytes)?;
    // Make the rename itself survive a power loss.
    #[cfg(unix)]
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

/// `None` when the file is truncated or altered.
fn decode(bytes: &[u8]) -> Option<HashMap<ReplayKey, Entry>> {
    let (digest, records) = bytes.split_at_checked(32)?;
    if sha256(records) != digest || records.len() % RECORD != 0 {
        return None;
    }
    records
        .as_chunks::<RECORD>()
        .0
        .iter()
        .map(|record| {
            let part = |index: usize| record[index * 16..][..16].try_into().ok();
            let key = ReplayKey {
                peer: part(0)?,
                package: part(1)?,
                recipient: part(2)?,
                request_id: part(3)?,
            };
            let expires = u64::from_be_bytes(record[64..].try_into().ok()?);
            Some((key, Entry { outcome: None, expires }))
        })
        .collect()
}
