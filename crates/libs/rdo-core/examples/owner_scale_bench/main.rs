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

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, ValueEnum};
use serde::{Deserialize, Serialize};

mod client;
mod measure;
mod report;
mod seed;
mod workload;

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

fn main() -> Res<()> {
    let args = Args::parse();
    match args.mode {
        Mode::Seed => seed::run_seed(&args),
        Mode::Baseline => {
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            rt.block_on(measure::run_baseline(&args))
        }
        Mode::Lazy => {
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            rt.block_on(measure::run_lazy(&args))
        }
    }
}
