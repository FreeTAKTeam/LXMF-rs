//! Times one LXMF delivery-stamp generation in a fresh process (#826).
//!
//! Usage: `stamp_generation_benchmark <message-id-hex> <cost>`. Prints one JSON
//! object: the timed boundary is `generate_stamp_with_value_until_cancelled`,
//! which includes expanding the workblock; process start-up is excluded.
//! `peak_rss_bytes` is this process's `VmHWM` on Linux and `null` elsewhere;
//! a parent's `wait4` maximum would include the parent's pre-exec memory.
use lxmf_core::stamp::{generate_stamp_with_value_until_cancelled, validate_stamp};
use serde_json::json;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 2 {
        return Err("usage: stamp_generation_benchmark <message-id-hex> <cost>".into());
    }
    let message_id: [u8; 32] =
        hex::decode(&args[0])?.try_into().map_err(|_| "message id must be 32 bytes of hex")?;
    let cost = args[1].parse::<u32>()?;
    let started = Instant::now();
    let (stamp, value) = generate_stamp_with_value_until_cancelled(&message_id, cost, || false)
        .ok_or("stamp cost is not mineable")?;
    let seconds = started.elapsed().as_secs_f64();
    if validate_stamp(Some(&stamp), &message_id, cost, &[]).is_none() {
        return Err("generated stamp does not validate".into());
    }
    println!(
        "{}",
        json!({
            "seconds": seconds,
            "value": value,
            "stamp_bytes": stamp.len(),
            "cost": cost,
            "peak_rss_bytes": peak_rss_bytes(),
        })
    );
    Ok(())
}

fn peak_rss_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    let kib = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    Some(kib * 1024)
}
