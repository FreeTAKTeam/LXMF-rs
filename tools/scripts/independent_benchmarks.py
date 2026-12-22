#!/usr/bin/env python3
"""Run the cross-implementation Reticulum benchmark (#826).

Writes, under --output:
  run.json      pinned manifest, profile, host hardware and toolchains
  raw.jsonl     every attempt, successful or failed, one JSON object per line
  summary.json  per-cell sample size, p50/p95, failures, duplicates, CPU, peak RSS
  summary.md    the same, as tables; no cross-implementation ranking
  stability.json  RSS/CPU time series and trend (stability profile only)
  logs/, config/  process logs and generated configuration
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

import independent_benchmark_manifest as manifest_module
import independent_benchmark_rns_rs as rns_rs
import independent_benchmark_stability as stability
import independent_benchmark_stamps as stamps
from independent_benchmark_summary import read_raw, summarize, write_outputs
from independent_interop import build_lxmf_probe, build_peer, build_rns_rs_control, load_pins, prepare_peer
from independent_interop_support import command_output

ROOT = manifest_module.ROOT
RUNNERS = ("rns_rs_pair", "stamps", "stability")
PROFILE_RUNNERS = {"smoke": ("rns_rs_pair", "stamps"), "full": ("rns_rs_pair", "stamps"), "stability": ("stability",)}


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--profile", choices=tuple(PROFILE_RUNNERS), default="smoke")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--only", choices=RUNNERS, action="append", help="limit to these runners")
    parser.add_argument("--peer-root", type=Path, help="existing rns-rs checkout")
    parser.add_argument("--skip-build", action="store_true", help="reuse binaries built by an earlier step")
    parser.add_argument("--duration-seconds", type=float, help="override the stability duration")
    parser.add_argument("--warmup-seconds", type=float, help="override the stability warm-up")
    parser.add_argument("--sample-interval-seconds", type=float, help="override the stability sample interval")
    parser.add_argument(
        "--strict",
        action="store_true",
        help="exit 1 when any sample failed or a selected supported cell did not run (PR smoke)",
    )
    return parser.parse_args(argv)


def prepare_python_references(root: Path, implementations: dict[str, Any]) -> Path:
    """Clone or verify the pinned Python RNS and LXMF checkouts used by the stamp runner."""
    references = root / "target/python-references"
    for directory, name in (("Reticulum", "python_rns"), ("LXMF", "python_lxmf")):
        pinned = implementations[name]
        path = references / directory
        if not path.exists():
            references.mkdir(parents=True, exist_ok=True)
            subprocess.run(["git", "clone", "--filter=blob:none", pinned["repository"], str(path)], check=True)
        if command_output(["git", "rev-parse", "HEAD"], path) != pinned["revision"]:
            if command_output(["git", "status", "--porcelain"], path):
                raise RuntimeError(f"{path} is dirty and not at the pinned revision")
            subprocess.run(["git", "fetch", "origin", pinned["revision"]], cwd=path, check=True)
            subprocess.run(["git", "checkout", "--detach", pinned["revision"]], cwd=path, check=True)
        actual = command_output(["git", "rev-parse", "HEAD"], path)
        if actual != pinned["revision"]:
            raise RuntimeError(f"{path} is at {actual}, manifest pins {pinned['revision']}")
    return references


def prepare_rns_rs(args: argparse.Namespace) -> dict[str, Any]:
    peer = load_pins()["peers"]["rns_rs"]
    peer_root = prepare_peer(peer, ROOT / "target/interop/independent/external", args.peer_root)
    control_binary = ROOT / "target/release/lxmf-rs-rns-rs-control"
    if args.skip_build:
        required = (peer_root / peer["binary"], control_binary, ROOT / "target/release/independent-interop-node")
        missing = [str(path) for path in required if not path.is_file()]
        if missing:
            raise RuntimeError(f"--skip-build requires existing binaries: {missing}")
    else:
        build_peer(peer, peer_root)
        build_lxmf_probe()
        control_binary = build_rns_rs_control()
    return {"peer_root": peer_root, "control_binary": control_binary, "peer_revision": peer["revision"]}


def selected_cells(manifest: dict[str, Any], runners: tuple[str, ...]) -> list[tuple[str, str, str]]:
    return [
        (cell["implementation"], cell["operation"], cell["mode"])
        for cell in manifest["cells"]
        if cell["status"] == "supported" and cell.get("runner") in runners
    ]


def strict_problems(summary: dict[str, Any], expected: list[tuple[str, str, str]]) -> list[str]:
    rows = {(row["implementation"], row["operation"], row["mode"]): row for row in summary["cells"]}
    problems = []
    for key in expected:
        row = rows[key]
        if row["status"] != "measured":
            problems.append(f"{key} did not run")
        elif row["failures"]:
            problems.append(f"{key} had {row['failures']} failed samples: {row['failure_reasons'][:3]}")
    return problems


def manifest_record(manifest: dict[str, Any]) -> dict[str, Any]:
    keys = ("schema_version", "issue", "profiles", "workload", "stamp_policy", "operations", "cells")
    record = {key: manifest[key] for key in keys}
    record["implementations"] = manifest["resolved_implementations"]
    return record


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    manifest = manifest_module.load()
    profile = dict(manifest["profiles"][args.profile])
    if args.duration_seconds is not None:
        profile["duration_seconds"] = args.duration_seconds
    if args.warmup_seconds is not None:
        profile["warmup_seconds"] = args.warmup_seconds
    if args.sample_interval_seconds is not None:
        profile["sample_interval_seconds"] = args.sample_interval_seconds
    runners = tuple(args.only) if args.only else PROFILE_RUNNERS[args.profile]
    stamp = time.strftime("%Y%m%dT%H%M%SZ", time.gmtime())
    output = (args.output or ROOT / "target/benchmarks/cross-implementation" / f"{args.profile}-{stamp}").resolve()
    output.mkdir(parents=True, exist_ok=True)
    metadata: dict[str, Any] = {
        "generated_at_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "profile": args.profile,
        "profile_values": profile,
        "runners": list(runners),
        "command": [Path(sys.argv[0]).name, *(argv if argv is not None else sys.argv[1:])],
        "host": manifest_module.host_record(ROOT),
        "manifest": manifest_record(manifest),
    }
    raw_path = output / "raw.jsonl"
    with raw_path.open("w", encoding="utf-8") as raw:

        def emit(record: dict[str, Any]) -> None:
            raw.write(json.dumps(record, sort_keys=True) + "\n")
            raw.flush()

        if "rns_rs_pair" in runners or "stability" in runners:
            prepared = prepare_rns_rs(args)
            metadata["rns_rs_checkout"] = command_output(["git", "rev-parse", "HEAD"], prepared["peer_root"])
            context = {
                "root": output,
                "repository_root": ROOT,
                "peer_root": prepared["peer_root"],
                "control_binary": prepared["control_binary"],
            }
        (output / "run.json").write_text(json.dumps(metadata, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        if "rns_rs_pair" in runners:
            workload = manifest["workload"]
            rns_rs.measure_cold(context, int(profile["cold_runs"]), emit)
            rns_rs.measure_throughput(context, int(profile["throughput_runs"]), int(workload["throughput_payload_bytes"]), emit)
            rns_rs.measure_deliveries(context, int(profile["local_deliveries"]), workload, emit)
            rns_rs.measure_recovery(context, int(profile["recovery_runs"]), workload, emit)
        if "stamps" in runners:
            implementations = {cell["implementation"] for cell in manifest_module.cells(manifest, "stamps")}
            if "python_lxmf" in implementations:
                metadata["python_references"] = str(prepare_python_references(ROOT, manifest["resolved_implementations"]))
            stamps.run(ROOT, manifest, int(profile["stamp_runs"]), implementations, args.skip_build, emit)
        if "stability" in runners:
            result = stability.run(context, profile, manifest["workload"], emit)
            (output / "stability.json").write_text(json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8")
            metadata["stability_trend"] = result["trend"]
    (output / "run.json").write_text(json.dumps(metadata, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    summary = summarize(
        read_raw(raw_path),
        metadata["manifest"],
        {key: value for key, value in metadata.items() if key != "manifest"},
    )
    json_path, markdown_path = write_outputs(summary, output)
    print(f"Cross-implementation benchmark summary: {json_path}")
    print(f"Cross-implementation benchmark table: {markdown_path}")
    if args.strict:
        problems = strict_problems(summary, selected_cells(manifest, runners))
        for problem in problems:
            print(f"independent_benchmarks: {problem}", file=sys.stderr)
        return 1 if problems else 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
