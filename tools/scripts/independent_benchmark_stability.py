#!/usr/bin/env python3
"""Fixed-rate Fabric and rns-rs traffic for a long stability run (#826).

Deliveries go both ways at a fixed rate for the whole duration. Each
delivery is a raw sample; RSS and CPU of both processes are sampled every
interval into a time series. The memory trend is a least-squares slope over
the samples taken after the warm-up.
"""

from __future__ import annotations

import time
from collections import Counter
from pathlib import Path
from typing import Any, Callable

from independent_benchmark_rns_rs import (
    POLL_SECONDS,
    Pair,
    count_duplicates,
    delivery_payload,
    describe,
    resources,
    sample,
)
from independent_interop_rns_rs import ensure_rns_outbound, exchange_announces

Sink = Callable[[dict[str, Any]], None]
MODE = "rns_rs<->fabric"


def current_rss_bytes(pid: int) -> int:
    for line in Path(f"/proc/{pid}/status").read_text(encoding="utf-8").splitlines():
        if line.startswith("VmRSS:"):
            return int(line.split()[1]) * 1024
    raise RuntimeError(f"/proc/{pid}/status has no VmRSS")


def slope_per_hour(points: list[tuple[float, float]]) -> float | None:
    """Least-squares slope of (seconds, value) points, in value per hour."""
    if len(points) < 2:
        return None
    count = len(points)
    mean_x = sum(x for x, _ in points) / count
    mean_y = sum(y for _, y in points) / count
    variance = sum((x - mean_x) ** 2 for x, _ in points)
    if variance == 0:
        return None
    covariance = sum((x - mean_x) * (y - mean_y) for x, y in points)
    return covariance / variance * 3600.0


def trend(series: list[dict[str, Any]], warmup_seconds: float) -> dict[str, Any]:
    result: dict[str, Any] = {}
    for name in ("fabric", "rns_rs"):
        points = [
            (row["elapsed_seconds"], row["processes"][name]["rss_bytes"] / 1_048_576)
            for row in series
            if row["elapsed_seconds"] >= warmup_seconds and name in row["processes"]
        ]
        result[name] = {
            "samples_after_warmup": len(points),
            "rss_slope_mib_per_hour": slope_per_hour(points),
            "rss_first_mib": points[0][1] if points else None,
            "rss_last_mib": points[-1][1] if points else None,
        }
    return result


def snapshot(pair: Pair, started: float) -> dict[str, Any]:
    processes = {}
    for name, process in (("fabric", pair.fabric), ("rns_rs", pair.peer)):
        if process is None or process.process.poll() is not None:
            continue
        stats = pair.stats()[name]
        processes[name] = {
            "rss_bytes": current_rss_bytes(process.process.pid),
            "peak_rss_bytes": int(stats["peak_rss_bytes"]),
            "cpu_seconds": stats["cpu_seconds"],
        }
    return {"elapsed_seconds": time.monotonic() - started, "processes": processes}


def run(context: dict[str, Any], profile: dict[str, Any], workload: dict[str, Any], emit: Sink) -> dict[str, Any]:
    duration = float(profile["duration_seconds"])
    interval = float(profile["sample_interval_seconds"])
    pace = float(profile["delivery_interval_seconds"])
    timeout = float(workload["delivery_timeout_seconds"])
    size = int(workload["delivery_payload_bytes"])
    series: list[dict[str, Any]] = []
    with Pair(**context, label="stability") as pair:
        pair.start_fabric()
        pair.start_peer()
        exchange_announces(pair.rust, pair.rns, pair.fabric_destination, pair.rns_destination)
        ensure_rns_outbound(pair.rns, pair.fabric_destination)
        pair.rust.events(clear=True)
        pair.rns.get("/api/packets?clear=true")
        before = pair.stats()
        started = time.monotonic()
        series.append(snapshot(pair, started))
        next_sample = started + interval
        observed: dict[str, Counter[Any]] = {"rns_rs->fabric": Counter(), "fabric->rns_rs": Counter()}
        sent: dict[str, list[Any]] = {mode: [] for mode in observed}
        outcomes: list[tuple[str, int, float | None, str | None]] = []
        index = 0
        while time.monotonic() - started < duration:
            cycle = time.monotonic()
            for direction in observed:
                payload = delivery_payload(direction.replace(">", ""), 1, index, size)
                send, drain = (
                    (pair.send_to_fabric, pair.drain_fabric_data)
                    if direction == "rns_rs->fabric"
                    else (pair.send_to_rns, pair.drain_rns_data)
                )
                attempt = time.monotonic()
                key: Any = payload
                try:
                    key = send(payload)
                    while not observed[direction][key]:
                        drain(observed[direction])
                        if time.monotonic() - attempt > timeout:
                            raise TimeoutError(f"payload {index} not observed within {timeout:.0f} s")
                        time.sleep(POLL_SECONDS)
                    outcomes.append((direction, len(sent[direction]), time.monotonic() - attempt, None))
                except Exception as error:  # Each failure is a recorded sample.
                    outcomes.append((direction, len(sent[direction]), None, describe(error)))
                sent[direction].append(key)
            index += 1
            if time.monotonic() >= next_sample:
                series.append(snapshot(pair, started))
                next_sample += interval
            time.sleep(max(0.0, pace - (time.monotonic() - cycle)))
        time.sleep(float(workload["duplicate_settle_seconds"]))
        pair.drain_fabric_data(observed["rns_rs->fabric"])
        pair.drain_rns_data(observed["fabric->rns_rs"])
        series.append(snapshot(pair, started))
        duplicates = {mode: count_duplicates(observed[mode], sent[mode]) for mode in observed}
        for sequence, (direction, run, seconds, error) in enumerate(outcomes):
            emit(sample("rns_rs", "memory_stability", MODE, sequence, seconds, error=error,
                        duplicates=duplicates[direction][sent[direction][run]],
                        details={"direction": direction}))
        after = pair.stats()
        emit(resources("rns_rs", "memory_stability", MODE, {
            name: {
                "cpu_seconds": after[name]["cpu_seconds"] - before[name]["cpu_seconds"],
                "peak_rss_bytes": int(after[name]["peak_rss_bytes"]),
            }
            for name in after
        }))
    return {
        "duration_seconds": duration,
        "warmup_seconds": float(profile["warmup_seconds"]),
        "sample_interval_seconds": interval,
        "delivery_interval_seconds": pace,
        "series": series,
        "trend": trend(series, float(profile["warmup_seconds"])),
    }
