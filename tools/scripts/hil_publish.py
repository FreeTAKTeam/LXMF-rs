#!/usr/bin/env python3
"""Publish the sanitized hardware validation summary for HIL nightly/release runs.

`build` runs inside hil-nightly.yml and hil-release.yml after the existing
jobs and needs only read access. `collect` is for maintainers: it reads a
finished run through `gh`, then regenerates the committed page so the public
summary changes through an ordinary reviewed commit.
"""

from __future__ import annotations

import argparse
import dataclasses
from datetime import datetime, timezone
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from typing import Any

from hil_public_evidence import (
    DEFAULT_FRESHNESS_HOURS,
    EVIDENCE_CLASSES,
    PublicationError,
    RunContext,
    assert_publishable,
    build_summary,
    collect_bundles,
    load_lab,
    parse_time,
)

ROOT = Path(__file__).resolve().parents[2]
JSON_NAME = "hardware-validation.json"
MARKDOWN_NAME = "hardware-validation.md"
NOT_REPORTED = "not reported"

STATE_MEANINGS = [
    ("PASS", "Every case for the target passed, the evidence is inside the freshness "
             "window, and it was built from the commit the run validated."),
    ("FAIL", "At least one case failed, the evidence was unreadable, or the job failed or "
             "was cancelled after a runner started it."),
    ("SKIPPED", "A runner started, but at least one case was BLOCKED because a device, "
                "firmware record, reset hook or RF-enclosure confirmation was missing."),
    ("RUNNER_UNAVAILABLE", "No runner with the job's labels picked the job up, so nothing "
                           "was attempted."),
    ("STALE", "The newest evidence is older than the freshness window or came from a "
              "different commit. A stale pass is never shown as PASS."),
    ("NO_EVIDENCE", "The target was not scheduled, or its job finished without result "
                    "evidence the publisher could read."),
]

CLASS_TITLES = {
    "physical": "Physical lab targets",
    "emulated": "Emulated devices",
    "simulated": "Simulated (software-only, no radio hardware)",
}


def _short(sha: str | None, length: int = 12) -> str:
    return f"`{sha[:length]}`" if sha else NOT_REPORTED


def _attempt_cell(attempt: dict[str, Any] | None) -> str:
    if not attempt:
        return "never recorded"
    when = (attempt.get("finished_at_utc") or "time unknown").replace("T", " ").replace("Z", " UTC")
    ref = f" `{attempt['candidate_ref']}`" if attempt.get("candidate_ref") else ""
    return f"[{attempt['outcome']} {when}]({attempt['run_url']}){ref}"


def _build_cell(attempt: dict[str, Any] | None) -> str:
    build = (attempt or {}).get("build") or {}
    if build.get("mixed_commits"):
        return "mixed commits"
    parts = [_short(build.get("commit_sha"))] if build.get("commit_sha") else []
    if build.get("crate_version"):
        parts.append(build["crate_version"])
    return " ".join(parts) or NOT_REPORTED


def _firmware_cell(attempt: dict[str, Any] | None) -> str:
    firmware = (attempt or {}).get("firmware") or {}
    device = (attempt or {}).get("device") or {}
    parts = [value for value in (device.get("model"), device.get("mcu")) if value]
    if firmware.get("version"):
        parts.append(firmware["version"])
    if firmware.get("sha256"):
        parts.append(f"sha256 {_short(firmware['sha256'])}")
    return ", ".join(parts) or NOT_REPORTED


def _radio_cell(attempt: dict[str, Any] | None) -> str:
    radio = (attempt or {}).get("radio_profile") or {}
    parts = []
    if "region" in radio:
        parts.append(radio["region"])
    if "frequency_hz" in radio:
        parts.append(f"{radio['frequency_hz'] / 1_000_000:.3f} MHz")
    if "bandwidth_hz" in radio:
        parts.append(f"{radio['bandwidth_hz'] / 1000:g} kHz")
    if "spreading_factor" in radio:
        parts.append(f"SF{radio['spreading_factor']}")
    if "coding_rate" in radio:
        parts.append(f"CR 4/{radio['coding_rate']}")
    if "tx_power_dbm" in radio:
        parts.append(f"{radio['tx_power_dbm']} dBm")
    return ", ".join(parts) or NOT_REPORTED


def _metric_cells(attempt: dict[str, Any] | None) -> list[str]:
    metrics = (attempt or {}).get("metrics") or {}
    if "sent" in metrics:
        ratio = metrics.get("delivery_ratio")
        delivery = f"{metrics['delivered']}/{metrics['sent']}" + (
            f" ({ratio:.2%})" if ratio is not None else "")
    else:
        delivery = NOT_REPORTED
    duplicates = str(metrics["duplicates"]) if "duplicates" in metrics else NOT_REPORTED
    if "latency_p50_ms" in metrics or "latency_p95_ms" in metrics:
        p50, p95 = (f"{metrics[key]:g}" if key in metrics else "?"
                    for key in ("latency_p50_ms", "latency_p95_ms"))
        latency = f"{p50} / {p95} ms"
    else:
        latency = NOT_REPORTED
    return [delivery, duplicates, latency]


def _reconnect_cell(attempt: dict[str, Any] | None) -> str:
    reconnect = (attempt or {}).get("reconnect") or {}
    if not reconnect:
        return NOT_REPORTED
    text = reconnect["outcome"]
    if "attempts" in reconnect:
        text += f" ({reconnect['succeeded']}/{reconnect['attempts']} reconnects)"
    elif reconnect.get("cases"):
        text += f" ({len(reconnect['cases'])} recovery cases)"
    return text


def render_markdown(summary: dict[str, Any]) -> str:
    source = summary["source_run"]
    workflow = summary["workflow"]
    commit = f", commit {_short(source.get('commit_sha'))}" if source.get("commit_sha") else ""
    ref = f", candidate `{source['candidate_ref']}`" if source.get("candidate_ref") else ""
    lines = [
        "# Hardware validation summary",
        "",
        "<!-- GENERATED by tools/scripts/hil_publish.py; do not edit by hand. -->",
        "",
        f"Generated {summary['generated_at_utc']} from [{workflow} run "
        f"{source['run_id']}]({source['run_url']}) (attempt {source['attempt']}{commit}{ref}). "
        f"Evidence older than {summary['freshness_hours']} hours at generation time is shown "
        "as STALE, never as a pass. A row describes only the target, build and radio "
        "settings it names; it is not a claim about other hardware.",
        "",
        "## States",
        "",
        "| State | Meaning |",
        "|---|---|",
    ]
    lines += [f"| {state} | {meaning} |" for state, meaning in STATE_MEANINGS]
    header = ("| Target | State | Last attempt | Last pass | Build | Device and firmware | "
              "Radio profile | Delivered | Duplicates | Latency p50 / p95 | Reconnect |")
    for evidence_class in EVIDENCE_CLASSES:
        rows = [row for row in summary["targets"] if row["evidence_class"] == evidence_class]
        lines += ["", f"## {CLASS_TITLES[evidence_class]}", ""]
        if not rows:
            lines.append("No target of this class publishes into this summary yet.")
            continue
        lines += [header, "|" + "---|" * 11]
        for row in rows:
            attempt = row.get("last_attempt")
            label = row["label"] + (" (RNode pair)" if row.get("rnode_pair") and
                                    "pair" not in row["label"].lower() else "")
            cells = [
                f"{label} (`{row['profile_id']}`)",
                f"**{row['state']}**<br>{row.get('state_detail', '')}",
                _attempt_cell(attempt),
                _attempt_cell(row.get("last_pass")),
                _build_cell(attempt),
                _firmware_cell(attempt),
                _radio_cell(attempt),
                *_metric_cells(attempt),
                _reconnect_cell(attempt),
            ]
            lines.append("| " + " | ".join(cells) + " |")
    if summary.get("recent_runs"):
        lines += ["", f"## Recent {workflow} runs", "", "| Run | Created | Event | Status | "
                  "Conclusion |", "|---|---|---|---|---|"]
        for run in summary["recent_runs"]:
            lines.append(
                f"| [{run['run_id']}]({run['run_url']}) | {run.get('created_at_utc', '-')} | "
                f"{run.get('event', '-')} | {run.get('status', '-')} | "
                f"{run.get('conclusion') or '-'} |")
    lines += ["", "## Reproduction", ""]
    reproducible = [row for row in summary["targets"]
                    if (row.get("last_attempt") or {}).get("reproduce")]
    if not reproducible:
        lines += ["No target has case evidence to reproduce from yet.", ""]
    for row in reproducible:
        attempt = row["last_attempt"]
        failed = ", ".join(attempt.get("failed_cases", [])) or "none"
        blocked = ", ".join(attempt.get("blocked_reasons", [])) or "none"
        lines += [
            f"### {row['label']} (`{row['profile_id']}`)",
            "",
            f"Failed cases: {failed}. Blocking prerequisites: {blocked}.",
            "",
            "```sh",
            *attempt["reproduce"],
            "```",
            "",
        ]
    lines += [
        "Physical profiles need the runner environment described in "
        "[the HIL lab contract](../../tests/hil/README.md): device identity, endpoint, "
        "firmware version and hash, an executor, a reset hook or USB power mapping, and "
        "`HIL_RF_ENCLOSURE_CONFIRMED=true` for RF profiles. Without them the run reports "
        "BLOCKED cases instead of transmitting.",
        "",
        "## What is published",
        "",
        "The publisher copies only named fields whose values match strict patterns: "
        "result classes, case IDs, commit and firmware hashes, versions, LoRa region, "
        "frequency, bandwidth, spreading factor, coding rate and TX power, message counts "
        "and latencies. Runner free text, failure reasons, log lines, serial ports, "
        "endpoints, host and runner names, user names, IP addresses, device identities, "
        "coordinates and credentials are never copied, and publication fails closed if "
        "the output still looks like it contains any of them. Raw logs stay in the "
        "short-retention per-profile run artifacts; because Actions artifacts of a public "
        "repository can be downloaded by signed-in users, runner executors must also keep "
        "private material out of those artifacts and on the runner host.",
        "",
        "Delivered counts, duplicates and latency come from the optional "
        "`radio-metrics/<case>.json` file an executor writes under `HIL_EVIDENCE_DIR` "
        "(schema `lxmf-rs-hil-radio-metrics-v1`); rows without that file say "
        "\"not reported\". The reconnect column is derived from the recovery-suite cases.",
        "",
        "## Linking evidence from release notes",
        "",
        "Release notes should link two runs: the most recent `hil-nightly` run whose "
        "summary covers the release commit, and an exact `hil-release` rerun dispatched "
        "with `candidate_ref` set to the release candidate. Name the run URLs, the "
        "candidate commit, and the `hil-*-public-summary-<run id>` artifacts, and quote "
        "the state of each physical row as published here, including RUNNER_UNAVAILABLE "
        "or STALE rows.",
        "",
        "Maintainers refresh this page with "
        "`python3 tools/scripts/hil_publish.py collect` and commit the result.",
        "",
    ]
    text = "\n".join(lines)
    assert_publishable(text)
    return text


def read_jobs(path: Path | None) -> list[dict[str, Any]]:
    """Read jobs from the GitHub API: a response object, a list, or JSON lines."""
    if path is None or not path.is_file():
        return []
    text = path.read_text(encoding="utf-8").strip()
    if not text:
        return []
    try:
        payload: Any = json.loads(text)
    except json.JSONDecodeError:
        payload = [json.loads(line) for line in text.splitlines() if line.strip()]
    if isinstance(payload, dict):
        payload = payload.get("jobs", [])
    return [job for job in payload if isinstance(job, dict)]


def read_runs(path: Path | None) -> list[dict[str, Any]]:
    if path is None or not path.is_file():
        return []
    payload = json.loads(path.read_text(encoding="utf-8"))
    runs = payload.get("workflow_runs", []) if isinstance(payload, dict) else payload
    return [run for run in runs if isinstance(run, dict)]


def write_outputs(summary: dict[str, Any], output_dir: Path) -> None:
    markdown = render_markdown(summary)
    output_dir.mkdir(parents=True, exist_ok=True)
    (output_dir / JSON_NAME).write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n",
                                        encoding="utf-8")
    (output_dir / MARKDOWN_NAME).write_text(markdown, encoding="utf-8")


def publish(evidence: Path | None, jobs: list[dict], runs: list[dict], context: RunContext,
            previous_path: Path | None, freshness: int, now: datetime,
            output_dir: Path) -> dict[str, Any]:
    lab = load_lab(ROOT)
    bundles, unreadable = collect_bundles(evidence, lab) if evidence else ({}, 0)
    previous = None
    if previous_path and previous_path.is_file():
        previous = json.loads(previous_path.read_text(encoding="utf-8"))
    finished = max((parse_time(job.get("completed_at")) for job in jobs
                    if parse_time(job.get("completed_at"))), default=None)
    context = dataclasses.replace(context, run_finished_at=finished or now)
    summary = build_summary(lab, bundles, jobs, context, now, freshness, previous, runs,
                            unreadable)
    write_outputs(summary, output_dir)
    return summary


def _gh_json(*args: str) -> Any:
    output = subprocess.run(["gh", "api", *args], check=True, capture_output=True, text=True)
    return json.loads(output.stdout)


def collect(args: argparse.Namespace, now: datetime) -> dict[str, Any]:
    repo = args.repository
    runs = _gh_json(f"repos/{repo}/actions/workflows/{args.workflow}/runs?per_page=10")
    recent = runs.get("workflow_runs", [])
    run_id = args.run_id
    if run_id is None:
        page = _gh_json(f"repos/{repo}/actions/workflows/{args.workflow}/runs?per_page=50"
                        "&status=completed")
        for run in page.get("workflow_runs", []):
            if _gh_json(f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=1")["total_count"]:
                run_id = run["id"]
                break
        if run_id is None:
            raise PublicationError(f"no completed {args.workflow} run with jobs was found")
    run = _gh_json(f"repos/{repo}/actions/runs/{run_id}")
    jobs = _gh_json(f"repos/{repo}/actions/runs/{run_id}/attempts/{run['run_attempt']}/jobs"
                    "?per_page=100")["jobs"]
    level = "release" if "release" in args.workflow else "nightly"
    commit = args.commit or (run["head_sha"] if level == "nightly" else None)
    context = RunContext(repository=repo, run_id=int(run_id), level=level,
                         workflow=args.workflow.removesuffix(".yml"), commit_sha=commit,
                         run_finished_at=None, candidate_ref=args.candidate_ref,
                         attempt=int(run["run_attempt"]))
    with tempfile.TemporaryDirectory(prefix="hil-collect-") as temp:
        evidence = None
        if args.download:
            download = subprocess.run(["gh", "run", "download", str(run_id), "-R", repo, "-D",
                                       temp], capture_output=True, text=True)
            if download.returncode == 0:
                evidence = Path(temp)
            else:
                print(f"warning: could not download run {run_id} artifacts; rows without "
                      "readable evidence are published as such", file=sys.stderr)
        return publish(evidence, jobs, recent, context, args.previous, args.freshness_hours,
                       now, args.output_dir)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("build", "collect"):
        command = sub.add_parser(name)
        command.add_argument("--repository", default="FreeTAKTeam/LXMF-rs")
        command.add_argument("--previous", type=Path)
        command.add_argument("--freshness-hours", type=int, default=DEFAULT_FRESHNESS_HOURS)
        command.add_argument("--now", help="generation time (ISO 8601 UTC); default now")
        command.add_argument("--commit")
        command.add_argument("--candidate-ref")
        command.add_argument("--output-dir", type=Path, required=name == "build",
                             default=None if name == "build" else ROOT / "docs/status")
    build = sub.choices["build"]
    build.add_argument("--evidence", type=Path)
    build.add_argument("--jobs", type=Path)
    build.add_argument("--recent-runs", type=Path)
    build.add_argument("--run-id", type=int, required=True)
    build.add_argument("--run-attempt", type=int, default=1)
    build.add_argument("--level", choices=["nightly", "release"], required=True)
    build.add_argument("--workflow", required=True)
    collect_parser = sub.choices["collect"]
    collect_parser.add_argument("--workflow", default="hil-nightly.yml")
    collect_parser.add_argument("--run-id", type=int)
    collect_parser.add_argument("--no-download", dest="download", action="store_false")
    args = parser.parse_args(argv)
    now = parse_time(args.now) if args.now else datetime.now(timezone.utc)
    if now is None:
        parser.error("--now must be an ISO 8601 time with a time zone")
    try:
        if args.command == "collect":
            if args.previous is None:
                args.previous = args.output_dir / JSON_NAME
            summary = collect(args, now)
        else:
            context = RunContext(repository=args.repository, run_id=args.run_id,
                                 level=args.level, workflow=args.workflow,
                                 commit_sha=args.commit, run_finished_at=None,
                                 candidate_ref=args.candidate_ref, attempt=args.run_attempt)
            summary = publish(args.evidence, read_jobs(args.jobs), read_runs(args.recent_runs),
                              context, args.previous, args.freshness_hours, now,
                              args.output_dir)
    except (PublicationError, subprocess.CalledProcessError, json.JSONDecodeError) as error:
        print(f"HIL publication: FAIL: {error}", file=sys.stderr)
        return 1
    states: dict[str, int] = {}
    for row in summary["targets"]:
        states[row["state"]] = states.get(row["state"], 0) + 1
    print("HIL publication: " + ", ".join(f"{k}={v}" for k, v in sorted(states.items())))
    return 0


if __name__ == "__main__":
    sys.exit(main())
