//! The lists of cases and their one-line summaries.

use std::process::Stdio;

use serde_json::Value;

use crate::Res;

pub fn quick() -> Res<()> {
    lookups(
        "Private mesh, reticulumd's TCP defaults",
        &[
            "parallel=1 limit=5",
            "parallel=16 limit=5",
            "parallel=64 limit=5",
            "parallel=256 limit=5",
        ],
    )?;
    lookups("Default stamps, always_stamp_lrs = false", &["parallel=64 stamps=true limit=5"])?;
    lookups(
        "The three limits opened",
        &[
            "parallel=1 open=true",
            "parallel=16 open=true",
            "parallel=64 open=true",
            "parallel=256 open=true",
            "parallel=64 rtt=50 open=true",
            "parallel=64 stamps=true open=true limit=30",
            "mode=read open=true",
            "mode=read rtt=50 open=true",
        ],
    )?;
    lookups("Control: relays without recursive_prs", &["recursive=false objects=20 limit=5"])?;
    memory(&[0, 1_000, 10_000])
}

pub fn full() -> Res<()> {
    for (title, settings) in [
        ("Private mesh, reticulumd's TCP defaults", "limit=60"),
        ("Default stamps, always_stamp_lrs = false", "stamps=true limit=60"),
        ("Private mesh, the three limits opened", "open=true limit=60"),
        ("Default stamps, the three limits opened", "stamps=true open=true limit=60"),
    ] {
        let mut cases = Vec::new();
        for rtt in [0, 50] {
            for parallel in [1, 16, 64, 256] {
                cases.push(format!("parallel={parallel} rtt={rtt} {settings}"));
            }
        }
        lookups(title, &cases)?;
    }
    lookups(
        "Private mesh, TCP defaults, lookups started 5 or 10 ms apart",
        &["gap=5 limit=60", "gap=10 limit=60", "mode=read gap=5 rtt=50 limit=60"],
    )?;
    lookups(
        "Private mesh, only some of the limits opened",
        &[
            "cap=100 burst=1000000",
            "bitrate=1000000000 burst=1000000",
            "cap=100 bitrate=1000000000",
        ],
    )?;
    lookups(
        "Relays forget an unanswered lookup after 2 s instead of 30",
        &["stamps=true relay_wait=2 limit=60", "cap=100 burst=1000000 relay_wait=2 limit=60"],
    )?;
    lookups("Control: relays without recursive_prs", &["recursive=false objects=20 limit=10"])?;
    lookups(
        "One announce every three seconds in the same direction",
        &["announces=15 objects=0 limit=60", "announces=15 limit=60"],
    )?;
    lookups(
        "Resolve, open an identified Link, READ",
        &["mode=read", "mode=read rtt=50", "mode=read open=true", "mode=read rtt=50 open=true"],
    )?;
    memory(&[0, 1_000, 10_000])
}

/// Runs one case in a fresh process, so that memory, CPU time and the
/// transports' tables start from nothing.
fn spawn(args: &str) -> Res<Value> {
    let output = std::process::Command::new(std::env::current_exe()?)
        .args(args.split_whitespace())
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(format!("case `{args}` failed: {}", output.status).into());
    }
    // rns-transport prints a line to stdout for every Link it closes.
    let output = String::from_utf8(output.stdout)?;
    let row = output.lines().find(|line| line.starts_with('{')).ok_or("the case printed no row")?;
    Ok(serde_json::from_str(row)?)
}

fn millis(value: &Value) -> String {
    match value.as_f64() {
        Some(millis) if millis < 10.0 => format!("{millis:.1}"),
        Some(millis) => format!("{millis:.0}"),
        None => "-".into(),
    }
}

fn lookups(title: &str, cases: &[impl AsRef<str>]) -> Res<()> {
    println!("\n{title}");
    println!(
        "{:<44} {:>9} {:>25} {:>6} {:>8} {:>7} {:>6} {:>11} {:>14} {:>10}",
        "case",
        "ok/asked",
        "p50/p95/p99/max ms",
        ">=2 s",
        "requests",
        "total s",
        "cpu s",
        "over budget",
        "queue full",
        "violations"
    );
    for args in cases {
        let args = args.as_ref();
        let row = spawn(args)?;
        let time =
            |step: &str| ["p50", "p95", "p99", "max"].map(|key| millis(&row[step][key])).join("/");
        // Per node, in the order the request travels.
        let at = |nodes: &[&str], key: &str| {
            nodes.iter().map(|node| row[node][key].to_string()).collect::<Vec<_>>().join("/")
        };
        println!(
            "{args:<44} {:>9} {:>25} {:>6} {:>8} {:>7.2} {:>6.2} {:>11} {:>14} {:>10}",
            format!("{}/{}", row["ok"], row["asked"]),
            time("resolve"),
            row["retried"].to_string(),
            row["requests"].to_string(),
            row["total_s"].as_f64().unwrap_or(f64::NAN),
            row["cpu_s"].as_f64().unwrap_or(f64::NAN),
            at(&["near", "far"], "over_budget"),
            at(&["near", "far", "owner"], "queue_full"),
            at(&["near", "far"], "violations"),
        );
        if !row["link"]["p50"].is_null() {
            println!("    link {} ms, READ {} ms", time("link"), time("read"));
        }
        if let Some(announces) = row["announces"].as_object() {
            let delay = &announces["delay"];
            println!(
                "    announces heard {}/{}, delay p50 {} max {} ms",
                announces["heard"],
                announces["sent"],
                millis(&delay["p50"]),
                millis(&delay["max"])
            );
        }
        for (error, count) in row["errors"].as_object().into_iter().flatten() {
            println!("    {count} x {error}");
        }
    }
    Ok(())
}

fn memory(counts: &[u64]) -> Res<()> {
    println!("\nOwner memory: RSS before, registered, and served by an OwnerService");
    for &objects in counts {
        let row = spawn(&format!("mode=memory objects={objects}"))?;
        let kib = |key: &str| row[key].as_u64().ok_or("memory row has no RSS");
        let (before, registered, served) =
            (kib("before_kib")?, kib("registered_kib")?, kib("served_kib")?);
        let each = |from: u64, to: u64| {
            let bytes = to.saturating_sub(from) * 1_024;
            bytes.checked_div(objects).map_or_else(|| "-".into(), |each| each.to_string())
        };
        println!(
            "{objects:>6} objects: {before} / {registered} / {served} KiB; bytes each: {} registered, {} more served",
            each(before, registered),
            each(registered, served)
        );
    }
    Ok(())
}
