//! Log lines go to standard error. The transport's debug log is also the only
//! trace of a relayed lookup that no interface could send, so it is counted.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use log::{Level, LevelFilter, Log, Metadata, Record};

static TRIED: AtomicU64 = AtomicU64::new(0);
static START: OnceLock<Instant> = OnceLock::new();
static LEVEL: OnceLock<LevelFilter> = OnceLock::new();

struct Logger;

pub fn install(level: LevelFilter) -> Result<(), log::SetLoggerError> {
    START.get_or_init(Instant::now);
    LEVEL.get_or_init(|| level);
    log::set_logger(&Logger)?;
    log::set_max_level(LevelFilter::Debug.max(level));
    Ok(())
}

/// The level given on the command line.
pub fn level() -> LevelFilter {
    LEVEL.get().copied().unwrap_or(LevelFilter::Warn)
}

/// Lookups for unknown objects that this relay wanted to send on.
pub fn lookups_tried() -> u64 {
    TRIED.load(Ordering::Relaxed)
}

fn counts(metadata: &Metadata) -> bool {
    metadata.level() == Level::Debug && metadata.target().ends_with("::path_requests")
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= level() || counts(metadata)
    }

    fn log(&self, record: &Record) {
        if counts(record.metadata())
            && record.args().to_string().contains("batching discovery path request")
        {
            TRIED.fetch_add(1, Ordering::Relaxed);
        }
        // The transport warns about every Link that closes, also on purpose.
        let closed = record.target() == "rns_transport::destination::link";
        if record.level() <= level() && !(closed && level() <= LevelFilter::Warn) {
            let at = START.get().map_or(0.0, |start| start.elapsed().as_secs_f64());
            eprintln!("{at:9.3} {} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}
