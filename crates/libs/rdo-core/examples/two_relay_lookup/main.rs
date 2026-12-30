//! 1,000 RDO objects, each with its own key pair and never announced, resolved
//! by hash alone through two relays. Method and results:
//! `docs/performance/rdo-two-relay-lookup.md`.
//!
//! ```sh
//! cargo run --release --locked -p rdo-core --features rns,binding-v1 --example two_relay_lookup
//! ```
//!
//! With no arguments it runs a selection in about a minute, each case in a
//! process of its own, and prints one line per case. `full` runs every case and
//! takes about 25 minutes. `key=value` arguments run one case and print its JSON
//! row, for example `mode=read parallel=64 rtt=50 open=true`; [`Case`] says what
//! each means.

mod cases;
mod drops;
mod network;
mod report;

use std::time::Duration;

use rns_transport::iface::InterfaceSharedConfig;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Resolve each object.
    Lookup,
    /// Resolve it, open an identified Link of its own and READ it.
    Read,
    /// Owner memory only; no network.
    Memory,
}

#[derive(Clone)]
struct Case {
    mode: Mode,
    objects: usize,
    parallel: usize,
    /// Milliseconds between the starts of two lookups; 0 starts them at once.
    gap_ms: u64,
    /// Added to the relay-to-relay hop, half in each direction.
    rtt_ms: u64,
    /// The default stamp profile with `always_stamp_lrs = false`, instead of
    /// the private mesh profile, on every node.
    stamps: bool,
    /// `recursive_prs` on the relays.
    recursive: bool,
    /// Announces sent, one every three seconds, while the lookups run. Lookups
    /// stop with the last one.
    announces: usize,
    /// `bitrate` and `announce_cap` (percent) of every interface. The defaults
    /// are what `reticulumd` sets for TCP without either key.
    bitrate: u64,
    cap: u64,
    /// `ic_pr_burst_freq` and `ic_pr_burst_freq_new` of every interface: path
    /// requests per second above which they go to a queue of eight. `None`
    /// keeps the defaults, 8 and, for the first two hours, 3.
    burst: Option<f64>,
    /// Seconds a relay treats a lookup as on its way, and drops repeats of it.
    /// 30 in `rns-transport`; `reticulumd` has no key for it.
    relay_wait: u64,
    /// The case ends after this long, whatever is left to do.
    limit: Duration,
}

impl Case {
    fn parse(args: &[String]) -> Res<Self> {
        let mut case = Self {
            mode: Mode::Lookup,
            objects: 1_000,
            parallel: 64,
            gap_ms: 0,
            rtt_ms: 0,
            stamps: false,
            recursive: true,
            burst: None,
            relay_wait: 30,
            announces: 0,
            bitrate: 10_000_000,
            cap: 2,
            limit: Duration::from_secs(10),
        };
        for arg in args {
            let (key, value) = arg.split_once('=').ok_or("arguments are key=value")?;
            match key {
                "mode" => {
                    case.mode = match value {
                        "lookup" => Mode::Lookup,
                        "read" => Mode::Read,
                        "memory" => Mode::Memory,
                        _ => return Err(format!("unknown mode {value}").into()),
                    }
                }
                "objects" => case.objects = value.parse()?,
                "parallel" => case.parallel = value.parse()?,
                "gap" => case.gap_ms = value.parse()?,
                "rtt" => case.rtt_ms = value.parse()?,
                "stamps" => case.stamps = value.parse()?,
                "recursive" => case.recursive = value.parse()?,
                "announces" => case.announces = value.parse()?,
                "bitrate" => case.bitrate = value.parse()?,
                "cap" => case.cap = value.parse()?,
                "burst" => case.burst = Some(value.parse()?),
                "relay_wait" => case.relay_wait = value.parse()?,
                // The settings that together let every lookup through.
                "open" => {
                    if value.parse()? {
                        (case.cap, case.bitrate, case.burst) = (100, 1_000_000_000, Some(1e6));
                    }
                }
                "limit" => case.limit = Duration::from_secs(value.parse()?),
                _ => return Err(format!("unknown argument {key}").into()),
            }
        }
        Ok(case)
    }

    /// What every interface of the case has in common.
    fn shared_config(&self) -> InterfaceSharedConfig {
        InterfaceSharedConfig {
            ic_pr_burst_freq: self.burst,
            ic_pr_burst_freq_new: self.burst,
            ..Default::default()
        }
    }
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => return report::quick(),
        Some("full") => return report::full(),
        Some(_) => {}
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    println!("{}", runtime.block_on(cases::run(Case::parse(&args)?))?);
    Ok(())
}
