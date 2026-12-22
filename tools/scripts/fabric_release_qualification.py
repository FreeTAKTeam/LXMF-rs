#!/usr/bin/env python3
"""Qualify a downloadable Fabric build against stamp-enforcing Python peers (#825).

The qualification runs against one exact candidate archive, identified by its
SHA-256, and against the pinned Python references RNS 1.6.2 and LXMF 1.3.2
with `[stamps] enforce_stamps = yes`. Each scenario runs on its own, so one
failure cannot hide another's outcome.

Subcommands:
  scenarios        print the runnable scenario ids as JSON (CI matrix input)
  verify-artifact  check the archive against SHA256SUMS, extract it, record provenance
  run              run one scenario against the extracted candidate binaries
  report           build the per-scenario JSON and Markdown table and the verdict

Statuses:
  pass         the scenario ran against the candidate and every assertion held
  fail         the scenario ran and failed, or its preconditions were wrong
  skipped      the scenario is declared supported but produced no result in this run
  unsupported  the target does not claim this behaviour yet; not run, tracked elsewhere
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import platform
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
from pathlib import Path
from typing import Any

SCHEMA = "fabric-release-qualification/v1"
RETICULUM_REFERENCE = {"name": "RNS", "version": "1.6.2",
                       "revision": "88bbf939a8e2a3b61f2504d011cfd685c9de290c"}
LXMF_REFERENCE = {"name": "LXMF", "version": "1.3.2",
                  "revision": "15ca16fc37e7992cbc6c18cc936479befebad91c"}
REQUIRED_BINARIES = ("lxmd", "reticulumd")
VERSIONED_BINARIES = ("lxmd", "reticulumd", "rnsd", "rnx")
CASE_TIMEOUT_SECS = 1800
SMOKE_TIMEOUT_SECS = "600"

# Behaviours #825 asks the qualification to exercise, by scenario.
REQUIREMENTS = {
    "direct": "Direct delivery",
    "opportunistic": "Opportunistic delivery",
    "propagated": "Propagated delivery",
    "receipt": "Delivery receipt",
    "integrity": "Payload integrity",
    "first_announce": "First announce heard by an enforcing peer",
    "path_discovery": "Path discovery",
    "link_setup": "Link setup",
    "restart": "Rust restart",
    "persisted_costs": "Stamp costs kept across a restart",
}

# Every scenario runs the daemon pair (lxmd + reticulumd) from the candidate
# archive against the strict Python references. `covers` lists what the case
# asserts, from tools/scripts/python-lxmd-rust-lxmd-smoke.sh.
DAEMON_SCENARIOS: list[dict[str, Any]] = [
    {"id": "direct_rust_to_python", "covers": ["direct", "receipt", "integrity", "first_announce"]},
    {"id": "direct_python_to_rust", "covers": ["direct", "receipt", "integrity", "first_announce"]},
    {"id": "opportunistic_rust_to_python", "covers": ["opportunistic", "integrity", "first_announce"]},
    {"id": "opportunistic_python_to_rust", "covers": ["opportunistic", "integrity", "first_announce"]},
    {"id": "propagated_rust_to_python", "covers": ["propagated", "integrity", "first_announce"]},
    {"id": "propagated_python_to_rust", "covers": ["propagated", "integrity", "first_announce"]},
    {"id": "propagated_static_only_rust_to_python", "covers": ["propagated", "integrity"]},
    {"id": "rns_path_request_rust_to_python", "covers": ["path_discovery"]},
    {"id": "rns_path_request_python_to_rust", "covers": ["path_discovery"]},
    {"id": "link_setup_rust_to_python", "covers": ["link_setup", "integrity"]},
    {"id": "link_setup_python_to_rust", "covers": ["link_setup"]},
    {"id": "restart_direct_rust_to_python",
     "covers": ["restart", "persisted_costs", "direct", "receipt", "integrity"]},
]

# Declared unsupported for this release line. They are not run, and the report
# says why, so an absent row is never mistaken for a pass.
UNSUPPORTED_SCENARIOS: list[dict[str, Any]] = [
    {"id": "tools_rnx_rnsd_strict_peers", "target": "tools",
     "reason": "The Rust tools do not emit the announce, path request and Link request "
               "stamps RNS 1.6.2 enforces yet.", "tracking": "#821 item 1"},
    {"id": "embedded_strict_peers", "target": "embedded",
     "reason": "rns-embedded-* have no stamp code and are not part of the downloadable "
               "archive.", "tracking": "#821 item 3"},
]

EXCLUSIONS = [
    "Link requests to a destination that announced a Link cost above 12.5 after a "
    "restart: announced Link costs are not persisted yet (#821 item 4). The restart "
    "scenario uses the reference default, which needs the 12.5 fallback only.",
    "The intermittent invalid-stamp rejection in propagated_rust_to_python is tracked "
    "in #824; a failure there is still reported as a failure.",
    "The path request scenarios read the result with a source-built rnpath-rs, which "
    "the archive does not ship; the path request itself comes from the candidate "
    "reticulumd.",
    "Only the linux-x86_64 archive is exercised; other archives share the source "
    "revision but are not qualified by this run.",
]


def utc_now() -> str:
    return dt.datetime.now(dt.timezone.utc).replace(microsecond=0).isoformat()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def expected_digest(sums_path: Path, archive_name: str) -> str | None:
    for line in sums_path.read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[1].lstrip("*") == archive_name:
            return parts[0].lower()
    return None


def binary_version(path: Path) -> str:
    try:
        completed = subprocess.run([str(path), "--version"], capture_output=True,
                                   text=True, timeout=30, check=False)
    except (OSError, subprocess.TimeoutExpired) as error:
        return f"unavailable: {error}"
    output = (completed.stdout or completed.stderr).strip().splitlines()
    return output[0] if output and completed.returncode == 0 else f"no version output (exit {completed.returncode})"


def git_revision(repo: Path) -> str | None:
    try:
        completed = subprocess.run(["git", "-C", str(repo), "rev-parse", "HEAD"],
                                   capture_output=True, text=True, check=False)
    except OSError:
        return None
    return completed.stdout.strip() if completed.returncode == 0 else None


def runnable_ids() -> list[str]:
    return [scenario["id"] for scenario in DAEMON_SCENARIOS]


def command_scenarios(_: argparse.Namespace) -> int:
    print(json.dumps(runnable_ids()))
    return 0


def command_verify_artifact(args: argparse.Namespace) -> int:
    archive = Path(args.archive)
    expected = expected_digest(Path(args.sums), archive.name)
    actual = sha256_file(archive)
    errors: list[str] = []
    if expected is None:
        errors.append(f"{archive.name} is not listed in {Path(args.sums).name}")
    elif expected != actual:
        errors.append(f"digest mismatch for {archive.name}: listed {expected}, got {actual}")

    extract_to = Path(args.extract_to)
    binaries: dict[str, str] = {}
    if not errors:
        extract_to.mkdir(parents=True, exist_ok=True)
        with tarfile.open(archive, "r:gz") as bundle:
            bundle.extractall(extract_to, filter="data")
        bin_dir = extract_to / "bin"
        for name in REQUIRED_BINARIES:
            if not (bin_dir / name).is_file():
                errors.append(f"archive has no bin/{name}")
        for name in VERSIONED_BINARIES:
            if (bin_dir / name).is_file():
                binaries[name] = binary_version(bin_dir / name)

    provenance = {
        "schema": SCHEMA,
        "recorded_at": utc_now(),
        "candidate": {
            "archive": archive.name,
            "sha256": actual,
            "listed_sha256": expected,
            "origin": args.origin,
            "release_tag": args.release_tag or None,
            "source_revision": args.source_revision or None,
            "binaries": binaries,
        },
        "references": {"reticulum": RETICULUM_REFERENCE, "lxmf": LXMF_REFERENCE},
        "errors": errors,
    }
    Path(args.output).write_text(json.dumps(provenance, indent=2) + "\n", encoding="utf-8")
    for error in errors:
        print(f"::error::{error}", file=sys.stderr)
    print(f"[qualification] {archive.name} sha256={actual} origin={args.origin}")
    return 1 if errors else 0


def command_run(args: argparse.Namespace) -> int:
    scenario = next((item for item in DAEMON_SCENARIOS if item["id"] == args.scenario), None)
    if scenario is None:
        print(f"unknown scenario: {args.scenario}", file=sys.stderr)
        return 2
    repo_root = Path(__file__).resolve().parents[2]
    output = Path(args.output).resolve()
    output.mkdir(parents=True, exist_ok=True)
    log_path = output / f"{scenario['id']}.log"
    bin_dir = Path(args.bin_dir).resolve()

    preconditions: list[str] = []
    revisions = {"reticulum": git_revision(Path(args.rns_repo)),
                 "lxmf": git_revision(Path(args.lxmf_repo))}
    for key, reference in (("reticulum", RETICULUM_REFERENCE), ("lxmf", LXMF_REFERENCE)):
        if revisions[key] != reference["revision"]:
            preconditions.append(f"{reference['name']} checkout is {revisions[key]}, "
                                 f"expected {reference['revision']}")
    for name in REQUIRED_BINARIES:
        if not os.access(bin_dir / name, os.X_OK):
            preconditions.append(f"candidate binary {bin_dir / name} is missing or not executable")

    harness = repo_root / "tools" / "scripts" / "python_compat_harness.py"
    command = [sys.executable, str(harness), scenario["id"]]
    env = os.environ.copy()
    env.update({
        "RUST_BIN_DIR": str(bin_dir),
        "RETICULUM_PY_REPO": str(Path(args.rns_repo).resolve()),
        "LXMF_PY_REPO": str(Path(args.lxmf_repo).resolve()),
        "LXMF_PYTHON_BIN": env.get("LXMF_PYTHON_BIN", sys.executable),
        "LXMF_COMPAT_ENFORCE_STAMPS": "1",
        "LXMF_COMPAT_REFERENCE_PROFILE": "lxmf-1.3.2",
        "TIMEOUT_SECS": env.get("TIMEOUT_SECS", SMOKE_TIMEOUT_SECS),
        "LXMF_PY_COMPAT_CASE_TIMEOUT_SECS": str(args.timeout),
        # Short on purpose: reticulumd binds a Unix socket under its storage
        # directory, and a socket path must fit in sun_path (108 bytes).
        "LOG_DIR": tempfile.mkdtemp(prefix="fq-"),
        "REPORT_PATH": str(output / "smoke-report.json"),
    })
    started = time.monotonic()
    exit_code: int | None = None
    if preconditions:
        log_path.write_text("\n".join(preconditions) + "\n", encoding="utf-8")
    else:
        with log_path.open("w", encoding="utf-8") as log:
            exit_code = subprocess.run(command, cwd=repo_root, env=env, stdout=log,
                                       stderr=subprocess.STDOUT, check=False).returncode
    collect_logs(Path(env["LOG_DIR"]), output / "logs")
    status = "pass" if exit_code == 0 else "fail"
    result = {
        "schema": SCHEMA,
        "scenario": scenario["id"],
        "target": "daemon",
        "status": status,
        "exit_code": exit_code,
        "duration_secs": round(time.monotonic() - started, 1),
        "finished_at": utc_now(),
        "command": " ".join(["python3", "tools/scripts/python_compat_harness.py", scenario["id"]]),
        "environment": {key: env[key] for key in (
            "LXMF_COMPAT_ENFORCE_STAMPS", "LXMF_COMPAT_REFERENCE_PROFILE", "TIMEOUT_SECS")},
        "reference_revisions": revisions,
        "preconditions": preconditions,
        "log": log_path.name,
    }
    (output / "result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(f"[qualification] {scenario['id']}: {status}")
    if status != "pass":
        print(log_path.read_text(encoding="utf-8", errors="replace")[-6000:], file=sys.stderr)
    return 0 if status == "pass" else 1


def collect_logs(source: Path, destination: Path) -> None:
    def not_regular(directory: str, names: list[str]) -> list[str]:
        skipped = []
        for name in names:
            mode = os.lstat(os.path.join(directory, name)).st_mode
            if not (stat.S_ISREG(mode) or stat.S_ISDIR(mode)):
                skipped.append(name)
        return skipped

    if source.is_dir():
        shutil.copytree(source, destination, ignore=not_regular, dirs_exist_ok=True)
        shutil.rmtree(source, ignore_errors=True)


def load_results(results_dir: Path) -> dict[str, dict[str, Any]]:
    results: dict[str, dict[str, Any]] = {}
    for path in sorted(results_dir.rglob("result.json")):
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as error:
            print(f"::warning::ignoring unreadable result {path}: {error}", file=sys.stderr)
            continue
        if data.get("schema") == SCHEMA and data.get("scenario"):
            data["log"] = str(path.parent.relative_to(results_dir) / data.get("log", ""))
            results[data["scenario"]] = data
    return results


def build_report(provenance: dict[str, Any], results: dict[str, dict[str, Any]],
                 run_url: str | None) -> dict[str, Any]:
    rows: list[dict[str, Any]] = []
    for scenario in DAEMON_SCENARIOS:
        result = results.get(scenario["id"])
        row = {"scenario": scenario["id"], "target": "daemon", "covers": scenario["covers"]}
        if result is None:
            row.update(status="skipped", note="declared supported, but this run recorded no result")
        else:
            note = "; ".join(result.get("preconditions") or [])
            row.update(status=result["status"], duration_secs=result.get("duration_secs"),
                       command=result.get("command"), log=result.get("log"), note=note)
        rows.append(row)
    for scenario in UNSUPPORTED_SCENARIOS:
        rows.append({"scenario": scenario["id"], "target": scenario["target"], "covers": [],
                     "status": "unsupported", "note": f"{scenario['reason']} ({scenario['tracking']})"})

    supported = [row for row in rows if row["status"] != "unsupported"]
    coverage = {}
    for key, label in REQUIREMENTS.items():
        covering = [row for row in supported if key in row["covers"]]
        coverage[key] = {
            "label": label,
            "scenarios": [row["scenario"] for row in covering],
            "status": "pass" if covering and all(row["status"] == "pass" for row in covering)
            else "not met",
        }
    candidate = provenance.get("candidate", {})
    all_pass = bool(supported) and all(row["status"] == "pass" for row in supported) \
        and not provenance.get("errors")
    if not all_pass:
        verdict = "not qualified"
    elif candidate.get("origin") == "release":
        verdict = "qualified"
    else:
        verdict = "passed (CI-built candidate, not release evidence)"
    return {
        "schema": SCHEMA,
        "generated_at": utc_now(),
        "verdict": verdict,
        "candidate": candidate,
        "references": provenance.get("references"),
        "provenance_errors": provenance.get("errors", []),
        "runner": {"os": platform.platform(), "python": platform.python_version()},
        "run_url": run_url,
        "coverage": coverage,
        "rows": rows,
        "exclusions": EXCLUSIONS,
    }


def render_markdown(report: dict[str, Any]) -> str:
    candidate = report["candidate"]
    refs = report["references"] or {}
    lines = [
        "# Fabric release qualification: RNS 1.6.2 / LXMF 1.3.2 (strict stamps)",
        "",
        f"**Verdict:** {report['verdict']}",
        "",
        f"- Candidate: `{candidate.get('archive')}` (origin: {candidate.get('origin')}"
        + (f", release {candidate['release_tag']}" if candidate.get("release_tag") else "") + ")",
        f"- SHA-256: `{candidate.get('sha256')}`",
        f"- Source revision: `{candidate.get('source_revision')}`",
    ]
    for name, version in sorted((candidate.get("binaries") or {}).items()):
        lines.append(f"- `{name} --version`: {version}")
    for ref in refs.values():
        lines.append(f"- Python {ref['name']} {ref['version']}: `{ref['revision']}`, "
                     "`[stamps] enforce_stamps = yes`")
    if report.get("run_url"):
        lines.append(f"- Run: {report['run_url']}")
    for error in report.get("provenance_errors", []):
        lines.append(f"- Provenance error: {error}")
    lines += ["", "| Target | Scenario | Status | Exercises | Log | Notes |",
              "| --- | --- | --- | --- | --- | --- |"]
    for row in report["rows"]:
        covers = ", ".join(REQUIREMENTS[key] for key in row["covers"])
        log = f"`{row['log']}`" if row.get("log") else ""
        lines.append(f"| {row['target']} | `{row['scenario']}` | {row['status']} | {covers} | "
                     f"{log} | {row.get('note') or ''} |")
    lines += ["", "## Coverage of the #825 behaviours", "",
              "| Behaviour | Status | Scenarios |", "| --- | --- | --- |"]
    for item in report["coverage"].values():
        lines.append(f"| {item['label']} | {item['status']} | "
                     f"{', '.join(f'`{s}`' for s in item['scenarios']) or 'none'} |")
    lines += ["", "## Commands", "",
              "Each daemon scenario runs, with the candidate's `bin/` as `RUST_BIN_DIR`:", "",
              "```", "LXMF_COMPAT_ENFORCE_STAMPS=1 LXMF_COMPAT_REFERENCE_PROFILE=lxmf-1.3.2 \\",
              "  TIMEOUT_SECS=600 RUST_BIN_DIR=<candidate>/bin \\",
              "  RETICULUM_PY_REPO=<RNS 1.6.2> LXMF_PY_REPO=<LXMF 1.3.2> \\",
              "  python3 tools/scripts/python_compat_harness.py <scenario>", "```", "",
              "## Exclusions", ""]
    lines += [f"- {item}" for item in report["exclusions"]]
    lines += ["", "Statuses: pass and fail ran against the candidate; skipped is declared "
              "supported but recorded no result; unsupported is not claimed for this release "
              "and was not run."]
    return "\n".join(lines) + "\n"


def command_report(args: argparse.Namespace) -> int:
    provenance_path = Path(args.provenance)
    provenance = json.loads(provenance_path.read_text(encoding="utf-8")) \
        if provenance_path.is_file() else {"candidate": {}, "errors": ["no provenance recorded"]}
    report = build_report(provenance, load_results(Path(args.results)), args.run_url)
    Path(args.json).write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    Path(args.markdown).write_text(render_markdown(report), encoding="utf-8")
    print(f"[qualification] verdict: {report['verdict']}")
    return 0 if report["verdict"] != "not qualified" else 1


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("scenarios").set_defaults(func=command_scenarios)

    verify = sub.add_parser("verify-artifact")
    verify.add_argument("--archive", required=True)
    verify.add_argument("--sums", required=True)
    verify.add_argument("--extract-to", required=True)
    verify.add_argument("--output", required=True)
    verify.add_argument("--origin", choices=["release", "ci-build"], required=True)
    verify.add_argument("--release-tag", default="")
    verify.add_argument("--source-revision", default="")
    verify.set_defaults(func=command_verify_artifact)

    run = sub.add_parser("run")
    run.add_argument("--scenario", required=True, choices=runnable_ids())
    run.add_argument("--bin-dir", required=True)
    run.add_argument("--rns-repo", required=True)
    run.add_argument("--lxmf-repo", required=True)
    run.add_argument("--output", required=True)
    run.add_argument("--timeout", type=int, default=CASE_TIMEOUT_SECS)
    run.set_defaults(func=command_run)

    report = sub.add_parser("report")
    report.add_argument("--provenance", required=True)
    report.add_argument("--results", required=True)
    report.add_argument("--json", required=True)
    report.add_argument("--markdown", required=True)
    report.add_argument("--run-url", default=None)
    report.set_defaults(func=command_report)
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
