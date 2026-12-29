//! Counts, per node, what the transport's own debug log says about relayed
//! lookups: a request that no interface could send has no other public trace.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Clone, Copy, Default)]
pub struct Seen {
    /// Requests the relay tried to send on.
    pub tried: u64,
    /// Requests refused by a cap on lookups in progress.
    pub capped: u64,
}

static SEEN: Mutex<Option<HashMap<String, Seen>>> = Mutex::new(None);

struct Counter;

pub fn install() -> Result<(), log::SetLoggerError> {
    log::set_logger(&Counter)?;
    log::set_max_level(log::LevelFilter::Debug);
    Ok(())
}

pub fn of(node: &str) -> Seen {
    lock().as_ref().and_then(|seen| seen.get(node).copied()).unwrap_or_default()
}

fn lock() -> MutexGuard<'static, Option<HashMap<String, Seen>>> {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

impl log::Log for Counter {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target().ends_with("::path_requests")
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = record.args().to_string();
        // `tp(<node>): <what happened>`
        let Some((node, event)) = line.strip_prefix("tp(").and_then(|l| l.split_once("): ")) else {
            return;
        };
        let mut guard = lock();
        let seen = guard.get_or_insert_default().entry(node.to_owned()).or_default();
        if event.starts_with("batching discovery path request") {
            seen.tried += 1;
        } else if event.starts_with("rejecting discovery") || event.starts_with("refusing path") {
            seen.capped += 1;
        }
    }

    fn flush(&self) {}
}
