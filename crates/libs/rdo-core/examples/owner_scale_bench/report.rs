//! What one measurement reports, as JSON and as Markdown tables.

use std::path::Path;
use std::time::Duration;

use rdo_core::rns::{OwnerMemoryStats, OwnerService};
use rns_transport::transport::{LazyDestinationStats, Transport};
use serde::Serialize;

use super::{Res, KEYS_DB, OWNER_DB};

#[derive(Debug, Clone, Serialize)]
pub struct MemSnapshot {
    pub stage: String,
    pub vm_rss_kib: u64,
    pub rss_anon_kib: u64,
    pub vm_hwm_kib: u64,
    pub owner_db_bytes: u64,
    pub owner_wal_bytes: u64,
    pub keys_db_bytes: u64,
    pub registered_destinations: usize,
    pub active_owners: usize,
    pub resident_revisions: usize,
    pub resident_revision_bytes: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LatencyStats {
    pub count: usize,
    pub errors: usize,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub max_ms: Option<f64>,
}

impl LatencyStats {
    pub fn from_samples(mut samples: Vec<Duration>, errors: usize) -> Self {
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
pub struct ProposeReplayCheck {
    pub object: String,
    pub revisions_before: usize,
    pub bytes_before: usize,
    pub revisions_after_propose: usize,
    pub bytes_after_propose: usize,
    pub revisions_after_replay: usize,
    pub bytes_after_replay: usize,
    pub duplicate_commits: usize,
    pub exact_replay_match: bool,
    pub propose_ms: f64,
    pub replay_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Timings {
    pub db_open_ms: f64,
    pub key_load_ms: f64,
    pub owner_open_ms: f64,
    pub transport_register_ms: f64,
    pub first_cold_read_ms: Option<f64>,
    pub startup_ready_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResidencyReport {
    pub pinned_destinations: usize,
    pub lazy_active_destinations: usize,
    pub live_destination_leases: usize,
    pub in_flight_resolutions: usize,
    pub pending_packets: usize,
    pub dest_evictions: u64,
    pub dest_overload_drops: u64,
    pub dest_cold_hits: u64,
    pub dest_warm_hits: u64,
    pub dest_negative_hits: u64,
    pub in_links_len: usize,
    pub pinned_owners: usize,
    pub lazy_active_owners: usize,
    pub live_owner_leases: usize,
    pub resident_revisions: usize,
    pub resident_revision_bytes: usize,
    pub changed_queue_len: usize,
    pub changed_overflowed: bool,
    pub singleflight_coalesced: u64,
    pub owner_evictions: u64,
    pub owner_overload_drops: u64,
    pub owner_cold_hits: u64,
    pub owner_warm_hits: u64,
}

impl ResidencyReport {
    pub fn from_stats(ds: LazyDestinationStats, os: OwnerMemoryStats) -> Self {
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

#[derive(Debug, Clone, Serialize)]
pub struct BenchReport {
    pub mode: String,
    pub dir: String,
    pub objects: usize,
    pub revisions_per_object: usize,
    pub long_history_revisions: usize,
    pub payload_bytes: usize,
    pub active_cap: usize,
    pub lookups: usize,
    pub skip_network: bool,
    pub timings: Timings,
    pub snapshots: Vec<MemSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residency: Option<ResidencyReport>,
    pub cold_lookup: LatencyStats,
    pub warm_lookup: LatencyStats,
    pub cold_churn: LatencyStats,
    pub propose: LatencyStats,
    pub replay: LatencyStats,
    pub propose_replay_check: Option<ProposeReplayCheck>,
    pub error_samples: Vec<String>,
}

pub fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |meta| meta.len())
}

pub fn read_proc_status_kib() -> Res<(u64, u64, u64)> {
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

pub fn snapshot(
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

pub fn live_snapshot(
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

pub fn fmt_ms(v: Option<f64>) -> String {
    v.map_or_else(|| "-".into(), |ms| format!("{ms:.2}"))
}

pub fn print_markdown_summary(report: &BenchReport) {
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
