#!/usr/bin/env python3
"""Turn HIL run evidence into an allowlisted, freshness-aware public summary.

Only fields this module names are published, and each value must match a
strict pattern. Free text from runners (failure reasons, logs, paths, host
names, endpoints, identities) never reaches the public summary; it stays in
the raw, short-retention run artifacts.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import re
import statistics
import tomllib
from typing import Any

PUBLIC_SCHEMA = "lxmf-rs-hil-public-summary-v1"
RESULT_SCHEMA = "lxmf-rs-hil-result-v1"
METRICS_SCHEMA = "lxmf-rs-hil-radio-metrics-v1"
RNODE_REPORT_SCHEMA = "rnode_prepared_host_smoke.v1"
DEFAULT_FRESHNESS_HOURS = 48
MAX_EVIDENCE_BYTES = 4 * 1024 * 1024

# Row states. Only PASS says "this target currently passes"; it requires
# evidence from the expected commit inside the freshness window.
PASS = "PASS"
FAIL = "FAIL"
SKIPPED = "SKIPPED"
RUNNER_UNAVAILABLE = "RUNNER_UNAVAILABLE"
STALE = "STALE"
NO_EVIDENCE = "NO_EVIDENCE"
ATTEMPT_OUTCOMES = {PASS, FAIL, SKIPPED, RUNNER_UNAVAILABLE, NO_EVIDENCE}

CASE_RESULTS = {"PASS", "FAIL_PROTOCOL", "FAIL_ASSERTION", "FAIL_DEVICE", "FAIL_LAB", "BLOCKED"}
# Publisher-only class for a case whose evidence could not be read.
PUBLIC_CASE_RESULTS = CASE_RESULTS | {"FAIL_EVIDENCE"}
EVIDENCE_CLASSES = ("physical", "emulated", "simulated")

SHA_RE = re.compile(r"^[0-9a-f]{40}$")
HASH_RE = re.compile(r"^[0-9a-f]{64}$")
VERSION_RE = re.compile(r"^v?[0-9]+(\.[0-9]+){0,2}([-+][0-9A-Za-z.]{1,32})?$")
TOKEN_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9 ._+-]{0,47}$")
ID_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{0,63}$")
REGION_RE = re.compile(r"^[A-Z]{2}[0-9]{3,4}$")
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
REF_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._/+-]{0,99}$")
TIME_RE = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$")
PREREQ_RE = re.compile(r"^[a-z][a-z-]{0,31}:[A-Za-z0-9_-]{1,63}(=true)?$")
ENV_NAME_RE = re.compile(r"^[A-Z][A-Z0-9_]{0,63}$")

# Defense in depth: the rendered summary is refused if anything that looks like
# a host detail, identity, location, or credential survives the allowlist.
LEAK_PATTERNS = {
    "ipv4-address": re.compile(r"(?<![\d.])(?:\d{1,3}\.){3}\d{1,3}(?![\d.])"),
    "mac-address": re.compile(r"\b[0-9A-Fa-f]{2}(?::[0-9A-Fa-f]{2}){5}\b"),
    "serial-device": re.compile(r"/dev/|\bCOM\d+\b|\\\\\.\\"),
    "home-directory": re.compile(r"/home/|/Users/|[A-Za-z]:\\Users\\|/root/"),
    "endpoint-url": re.compile(r"\b(?:tcp|udp|ble|serial|i2p)://", re.IGNORECASE),
    "identity-hash": re.compile(r"(?<![0-9a-fA-F])[0-9a-fA-F]{32}(?![0-9a-fA-F])"),
    "coordinates": re.compile(
        r"-?\d{1,2}\.\d{3,}\s*,\s*-?\d{1,3}\.\d{3,}|\b(?:latitude|longitude|lat|lon|lng)\b",
        re.IGNORECASE,
    ),
    "credential": re.compile(
        r"(?i)(?:password|passwd|secret|token|api[_-]?key)\s*[=:]|-----BEGIN|\bghp_|\bgithub_pat_"
    ),
}


class PublicationError(ValueError):
    """The summary cannot be published safely."""


@dataclass(frozen=True)
class Target:
    profile_id: str
    label: str
    adapter: str
    host_os: str
    evidence_class: str
    rnode_pair: bool
    order: int


@dataclass
class Lab:
    targets: dict[str, Target]
    recovery_cases: frozenset[str]


@dataclass
class Bundle:
    """Evidence found for one profile in one run."""

    cases: list[dict[str, Any]] = field(default_factory=list)
    commit_sha: str | None = None
    crate_version: str | None = None
    finished_at: datetime | None = None
    seeds: set[int] = field(default_factory=set)
    firmware: dict[str, str] = field(default_factory=dict)
    radio_profile: dict[str, Any] = field(default_factory=dict)
    device: dict[str, str] = field(default_factory=dict)
    metrics: list[dict[str, Any]] = field(default_factory=list)


def utc(value: datetime) -> str:
    return value.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def parse_time(value: Any) -> datetime | None:
    if not isinstance(value, str):
        return None
    try:
        parsed = datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError:
        return None
    return parsed.astimezone(timezone.utc) if parsed.tzinfo else None


def load_lab(root: Path) -> Lab:
    lab = tomllib.loads((root / "tests/hil/lab.toml").read_text(encoding="utf-8"))
    targets = {}
    for order, profile in enumerate(lab["profiles"]):
        capabilities = set(profile.get("capabilities", []))
        if profile.get("physical", False):
            evidence_class = "physical"
        elif "emulated" in capabilities:
            evidence_class = "emulated"
        else:
            evidence_class = "simulated"
        targets[profile["id"]] = Target(
            profile_id=profile["id"],
            label=profile["label"],
            adapter=profile["adapter"],
            host_os=profile["host"],
            evidence_class=evidence_class,
            rnode_pair="rnode-pair" in capabilities,
            order=order,
        )
    recovery = {
        case["id"]
        for path in sorted((root / "tests/hil/cases").glob("*.toml"))
        for case in tomllib.loads(path.read_text(encoding="utf-8")).get("cases", [])
        if case.get("suite") == "recovery"
    }
    return Lab(targets=targets, recovery_cases=frozenset(recovery))


def _str(value: Any, pattern: re.Pattern[str]) -> str | None:
    return value if isinstance(value, str) and pattern.fullmatch(value) else None


def _token(value: Any) -> str | None:
    """A short free-form label (device model, MCU) that does not look private."""
    text = _str(value, TOKEN_RE)
    if text is None or any(pattern.search(text) for pattern in LEAK_PATTERNS.values()):
        return None
    return text


def _int(value: Any, low: int, high: int) -> int | None:
    if isinstance(value, bool) or not isinstance(value, int):
        return None
    return value if low <= value <= high else None


def _num(value: Any, low: float, high: float) -> float | None:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    return round(float(value), 3) if low <= value <= high else None


def _compact(values: dict[str, Any]) -> dict[str, Any]:
    return {key: value for key, value in values.items() if value is not None}


def sanitize_radio_profile(raw: Any) -> dict[str, Any]:
    if not isinstance(raw, dict):
        return {}
    return _compact(
        {
            "region": _str(raw.get("region"), REGION_RE),
            "frequency_hz": _int(raw.get("frequency_hz"), 137_000_000, 3_000_000_000),
            "bandwidth_hz": _int(raw.get("bandwidth_hz"), 7_800, 1_625_000),
            "spreading_factor": _int(raw.get("spreading_factor"), 5, 12),
            "coding_rate": _int(raw.get("coding_rate"), 5, 8),
            "tx_power_dbm": _int(raw.get("tx_power_dbm"), -10, 30),
        }
    )


def sanitize_firmware(version: Any, sha256: Any) -> dict[str, str]:
    return _compact({"version": _str(version, VERSION_RE), "sha256": _str(sha256, HASH_RE)})


def sanitize_device(raw: Any) -> dict[str, str]:
    if not isinstance(raw, dict):
        return {}
    return _compact(
        {"model": _token(raw.get("model")), "mcu": _token(raw.get("mcu"))}
    )


def sanitize_metrics(raw: dict[str, Any]) -> dict[str, Any]:
    messages = raw.get("messages") if isinstance(raw.get("messages"), dict) else {}
    latency = raw.get("latency_ms") if isinstance(raw.get("latency_ms"), dict) else {}
    reconnect = raw.get("reconnect") if isinstance(raw.get("reconnect"), dict) else {}
    sent = _int(messages.get("sent"), 0, 10_000_000)
    delivered = _int(messages.get("delivered"), 0, 10_000_000)
    if sent is None or delivered is None or delivered > sent:
        sent = delivered = None
    attempts = _int(reconnect.get("attempts"), 0, 100_000)
    succeeded = _int(reconnect.get("succeeded"), 0, 100_000)
    if attempts is None or succeeded is None or succeeded > attempts:
        attempts = succeeded = None
    return _compact(
        {
            "sent": sent,
            "delivered": delivered,
            "duplicates": _int(messages.get("duplicates"), 0, 10_000_000),
            "latency_p50_ms": _num(latency.get("p50"), 0, 86_400_000),
            "latency_p95_ms": _num(latency.get("p95"), 0, 86_400_000),
            "latency_max_ms": _num(latency.get("max"), 0, 86_400_000),
            "reconnect_attempts": attempts,
            "reconnect_succeeded": succeeded,
        }
    )


def blocked_reason_codes(reason: Any) -> list[str]:
    """Map a runner's BLOCKED reason to public codes; drop anything unrecognised."""
    if not isinstance(reason, str):
        return ["blocked-unclassified"]
    if reason.startswith("profile unavailable: "):
        items = [item.strip() for item in reason.removeprefix("profile unavailable: ").split(",")]
        codes = [item for item in items if PREREQ_RE.fullmatch(item)]
        return codes if codes and len(codes) == len(items) else ["profile-unavailable"]
    if reason.startswith("missing required environment: "):
        names = [name.strip() for name in reason.split(":", 1)[1].split(",")]
        return [f"env:{name}" for name in names if ENV_NAME_RE.fullmatch(name)] or [
            "missing-environment"
        ]
    if reason == "no adapter executor is configured for this profile":
        return ["no-executor"]
    if reason == "profile reset failed; case was not attempted":
        return ["reset-failed"]
    return ["blocked-unclassified"]


def _read_json(path: Path) -> Any:
    if path.is_symlink() or path.stat().st_size > MAX_EVIDENCE_BYTES:
        raise ValueError(f"refusing evidence file {path.name}")
    return json.loads(path.read_text(encoding="utf-8"))


def collect_bundles(evidence: Path, lab: Lab) -> tuple[dict[str, Bundle], int]:
    """Read every result.json and its sibling evidence; return bundles and the error count."""
    bundles: dict[str, Bundle] = {}
    errors = 0
    if not evidence.is_dir():
        return bundles, errors
    for result_path in sorted(evidence.rglob("result.json")):
        try:
            report = _read_json(result_path)
            if not isinstance(report, dict) or report.get("schema") != RESULT_SCHEMA:
                raise ValueError("unknown result schema")
            cases = report.get("cases")
            if not isinstance(cases, list):
                raise ValueError("missing cases")
        except (OSError, ValueError, UnicodeDecodeError):
            errors += 1
            continue
        profiles = set()
        commit = _str(report.get("commit_sha"), SHA_RE)
        started = _int(report.get("started_at_unix_secs"), 0, 2**40)
        duration_ms = _int(report.get("duration_ms"), 0, 2**40) or 0
        finished = (
            datetime.fromtimestamp(started, timezone.utc) + timedelta(milliseconds=duration_ms)
            if started is not None
            else None
        )
        crate_version = _str((report.get("environment") or {}).get("crate_version"), VERSION_RE)
        for case in cases:
            if not isinstance(case, dict):
                errors += 1
                continue
            profile_id = case.get("profile_id")
            if profile_id not in lab.targets:
                errors += 1
                continue
            raw_case_id = case.get("case_id")
            case_id = ("profile-reset" if raw_case_id == "__profile_reset__"
                       else _str(raw_case_id, ID_RE))
            result = case.get("result")
            if case_id is None or result not in CASE_RESULTS:
                # Unreadable case evidence must never vanish into a pass.
                errors += 1
                case_id, result = case_id or "unreadable-case", "FAIL_EVIDENCE"
            bundle = bundles.setdefault(profile_id, Bundle())
            profiles.add(profile_id)
            public_case = {"case_id": case_id, "result": result}
            if result == "BLOCKED":
                public_case["blocked"] = blocked_reason_codes(case.get("reason"))
            bundle.cases.append(public_case)
            seed = _int(case.get("seed"), 0, 2**64 - 1)
            if seed is not None:
                bundle.seeds.add(seed)
        for profile_id in profiles:
            bundle = bundles[profile_id]
            if commit and bundle.commit_sha not in (None, commit):
                bundle.commit_sha = "mixed"
            elif commit:
                bundle.commit_sha = bundle.commit_sha or commit
            bundle.crate_version = bundle.crate_version or crate_version
            if finished and (bundle.finished_at is None or finished > bundle.finished_at):
                bundle.finished_at = finished
        errors += _read_side_evidence(result_path.parent, profiles, bundles)
    return bundles, errors


def _read_side_evidence(root: Path, profiles: set[str], bundles: dict[str, Bundle]) -> int:
    """Firmware manifest, radio metrics, and RNode reports next to one result.json."""
    errors = 0
    manifest_path = root / "firmware-manifest.json"
    if manifest_path.is_file():
        try:
            for entry in _read_json(manifest_path).get("profiles", []):
                if entry.get("profile_id") in profiles:
                    bundles[entry["profile_id"]].firmware.update(
                        sanitize_firmware(entry.get("firmware"), entry.get("firmware_hash"))
                    )
        except (OSError, ValueError, AttributeError, TypeError, UnicodeDecodeError):
            errors += 1
    single = next(iter(profiles)) if len(profiles) == 1 else None
    for path in sorted(root.rglob("*.json")):
        if path.name in {"result.json", "firmware-manifest.json", "environment.json",
                         "random-seeds.json"}:
            continue
        try:
            payload = _read_json(path)
        except (OSError, ValueError, UnicodeDecodeError):
            continue
        if not isinstance(payload, dict):
            continue
        if payload.get("schema") == METRICS_SCHEMA:
            profile_id = payload.get("profile_id", single)
            if profile_id not in profiles:
                errors += 1
                continue
            bundle = bundles[profile_id]
            bundle.metrics.append(sanitize_metrics(payload))
            bundle.radio_profile.update(sanitize_radio_profile(payload.get("radio_profile")))
            bundle.device.update(sanitize_device(payload.get("device")))
            firmware = payload.get("firmware") if isinstance(payload.get("firmware"), dict) else {}
            bundle.firmware.update(sanitize_firmware(firmware.get("version"), firmware.get("sha256")))
        elif payload.get("report_schema") == RNODE_REPORT_SCHEMA and single:
            bundle = bundles[single]
            bundle.radio_profile.update(sanitize_radio_profile(payload))
            bundle.device.update(
                sanitize_device({"model": payload.get("platform"), "mcu": payload.get("mcu")})
            )
            bundle.firmware.update(sanitize_firmware(payload.get("firmware_version"), None))
    return errors


def job_profiles(name: str, targets: dict[str, Target]) -> list[str]:
    """Map a hil-nightly/hil-release job name to the HIL profiles it runs."""
    if name.startswith("Virtual nightly"):
        return ["virtual"]
    if name.startswith("Pinned Python"):
        return ["python-reference"]
    if name.startswith("Release virtual/reference"):
        return ["virtual", "python-reference"]
    if name.endswith("Android physical"):
        return ["android"]
    match = re.search(r"physical (\S+)$", name)
    return [match.group(1)] if match and match.group(1) in targets else []


def jobs_by_profile(jobs: list[dict[str, Any]], targets: dict[str, Target]) -> dict[str, dict]:
    mapped: dict[str, dict] = {}
    for job in jobs:
        for profile_id in job_profiles(str(job.get("name", "")), targets):
            mapped[profile_id] = job
    return mapped


def _job_outcome(job: dict[str, Any] | None, jobs_recorded: bool) -> tuple[str, str]:
    if job is None:
        return NO_EVIDENCE, ("not scheduled in this run" if jobs_recorded
                             else "job outcome was not recorded for this run")
    assigned = bool(job.get("runner_name")) or bool(job.get("runner_id"))
    status, conclusion = job.get("status"), job.get("conclusion")
    if status in {"queued", "waiting", "pending", "requested"} and not assigned:
        return RUNNER_UNAVAILABLE, "waiting for a runner with the required labels"
    if not assigned and conclusion in {"cancelled", "failure", None}:
        return RUNNER_UNAVAILABLE, "no runner with the required labels picked up the job"
    if conclusion == "skipped":
        return SKIPPED, "job skipped by the workflow"
    if conclusion == "success":
        return NO_EVIDENCE, "job succeeded; no result evidence was available to the publisher"
    if conclusion == "cancelled":
        return FAIL, "job cancelled after a runner started it; no result evidence was available"
    return FAIL, "job failed; no result evidence was available to the publisher"


def _bundle_outcome(bundle: Bundle) -> tuple[str, str]:
    results = [case["result"] for case in bundle.cases]
    failures = sorted({result for result in results if result.startswith("FAIL")})
    if failures:
        return FAIL, ", ".join(failures)
    if results and all(result == "PASS" for result in results):
        return PASS, f"{len(results)} cases passed"
    passed = results.count("PASS")
    return SKIPPED, f"{len(results) - passed} of {len(results)} cases blocked"


def _reconnect(bundle: Bundle, lab: Lab, metrics: dict[str, Any]) -> dict[str, Any]:
    recovery = [case for case in bundle.cases if case["case_id"] in lab.recovery_cases]
    if any(case["result"].startswith("FAIL") for case in recovery):
        outcome = FAIL
    elif recovery and all(case["result"] == "PASS" for case in recovery):
        outcome = PASS
    else:
        outcome = "NOT_RUN"
    if "reconnect_attempts" in metrics and metrics["reconnect_succeeded"] < metrics[
        "reconnect_attempts"
    ]:
        outcome = FAIL
    return _compact(
        {
            "outcome": outcome,
            "cases": [case["case_id"] for case in recovery] or None,
            "attempts": metrics.get("reconnect_attempts"),
            "succeeded": metrics.get("reconnect_succeeded"),
        }
    )


def aggregate_metrics(items: list[dict[str, Any]]) -> dict[str, Any]:
    with_counts = [item for item in items if "sent" in item]
    sent = sum(item["sent"] for item in with_counts)
    delivered = sum(item["delivered"] for item in with_counts)
    p50s = [item["latency_p50_ms"] for item in items if "latency_p50_ms" in item]
    p95s = [item["latency_p95_ms"] for item in items if "latency_p95_ms" in item]
    maxes = [item["latency_max_ms"] for item in items if "latency_max_ms" in item]
    attempts = [item for item in items if "reconnect_attempts" in item]
    duplicates = [item["duplicates"] for item in items if "duplicates" in item]
    return _compact(
        {
            "sent": sent if with_counts else None,
            "delivered": delivered if with_counts else None,
            "delivery_ratio": round(delivered / sent, 4) if with_counts and sent else None,
            "duplicates": sum(duplicates) if duplicates else None,
            "latency_p50_ms": round(statistics.median(p50s), 3) if p50s else None,
            "latency_p95_ms": max(p95s) if p95s else None,
            "latency_max_ms": max(maxes) if maxes else None,
            "reconnect_attempts": sum(i["reconnect_attempts"] for i in attempts) if attempts else None,
            "reconnect_succeeded": (
                sum(i["reconnect_succeeded"] for i in attempts) if attempts else None
            ),
        }
    )


@dataclass(frozen=True)
class RunContext:
    repository: str
    run_id: int
    level: str
    workflow: str
    commit_sha: str | None
    run_finished_at: datetime | None
    candidate_ref: str | None = None
    attempt: int = 1

    @property
    def run_url(self) -> str:
        return f"https://github.com/{self.repository}/actions/runs/{self.run_id}"


def reproduce_commands(context: RunContext, profile_id: str, commit: str | None,
                       seeds: set[int]) -> list[str]:
    commands = []
    if commit and SHA_RE.fullmatch(commit):
        commands.append(f"git checkout {commit}")
    seed = f" --seed {min(seeds)}" if len(seeds) == 1 else ""
    commands.append(f"cargo xtask hil run --level {context.level} --profile {profile_id}{seed}")
    return commands


def build_attempt(target: Target, bundle: Bundle | None, job: dict | None, lab: Lab,
                  context: RunContext, jobs_recorded: bool) -> dict[str, Any] | None:
    if bundle and bundle.cases:
        outcome, detail = _bundle_outcome(bundle)
        finished = bundle.finished_at or context.run_finished_at
    else:
        outcome, detail = _job_outcome(job, jobs_recorded)
        if job is None and jobs_recorded:
            return None
        finished = (parse_time(job.get("completed_at")) if job else None) or context.run_finished_at
    bundle = bundle or Bundle()
    counts: dict[str, int] = {}
    blocked: set[str] = set()
    for case in bundle.cases:
        counts[case["result"]] = counts.get(case["result"], 0) + 1
        blocked.update(case.get("blocked", []))
    metrics = aggregate_metrics(bundle.metrics)
    commit = bundle.commit_sha if bundle.commit_sha != "mixed" else None
    return _compact(
        {
            "run_id": context.run_id,
            "run_url": context.run_url,
            "level": context.level,
            "candidate_ref": context.candidate_ref,
            "finished_at_utc": utc(finished) if finished else None,
            "outcome": outcome,
            "detail": detail,
            "case_counts": counts or None,
            "failed_cases": sorted(
                c["case_id"] for c in bundle.cases if c["result"].startswith("FAIL")
            ) or None,
            "blocked_reasons": sorted(blocked) or None,
            "build": _compact({"commit_sha": commit or None,
                               "mixed_commits": True if bundle.commit_sha == "mixed" else None,
                               "crate_version": bundle.crate_version}) or None,
            "firmware": bundle.firmware or None,
            "radio_profile": bundle.radio_profile or None,
            "device": bundle.device or None,
            "metrics": metrics or None,
            "reconnect": _reconnect(bundle, lab, metrics) if bundle.cases else None,
            "reproduce": reproduce_commands(context, target.profile_id, commit, bundle.seeds)
            if bundle.cases else None,
        }
    )


def row_state(attempt: dict[str, Any] | None, now: datetime, freshness: timedelta,
              expected_commit: str | None) -> tuple[str, str]:
    """The published state; a pass is only current when fresh and from the expected build."""
    if attempt is None:
        return NO_EVIDENCE, "no attempt recorded"
    finished = parse_time(attempt.get("finished_at_utc"))
    if finished is None:
        return STALE, f"last attempt {attempt['outcome']} has no completion time"
    if now - finished > freshness:
        hours = int((now - finished).total_seconds() // 3600)
        age = f"{hours // 24} days" if hours >= 72 else f"{hours} hours"
        return STALE, f"last attempt {attempt['outcome']} finished {age} before generation"
    commit = (attempt.get("build") or {}).get("commit_sha")
    if attempt["outcome"] == PASS and expected_commit and commit != expected_commit:
        return STALE, "passing evidence was built from a different commit than this run"
    return attempt["outcome"], attempt.get("detail", "")


def sanitize_previous(previous: Any, lab: Lab) -> dict[str, dict[str, Any]]:
    """Accept history from an earlier summary only through the same allowlist."""
    history: dict[str, dict[str, Any]] = {}
    if not isinstance(previous, dict) or previous.get("schema") != PUBLIC_SCHEMA:
        return history
    for row in previous.get("targets", []):
        if not isinstance(row, dict) or row.get("profile_id") not in lab.targets:
            continue
        kept = {}
        for key in ("last_attempt", "last_pass"):
            attempt = _sanitize_attempt(row.get(key))
            if attempt:
                kept[key] = attempt
        history[row["profile_id"]] = kept
    return history


def _sanitize_attempt(raw: Any) -> dict[str, Any] | None:
    if not isinstance(raw, dict) or raw.get("outcome") not in ATTEMPT_OUTCOMES:
        return None
    run_id = _int(raw.get("run_id"), 1, 2**63)
    url = raw.get("run_url")
    if run_id is None or not (isinstance(url, str) and re.fullmatch(
            rf"https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/actions/runs/{run_id}", url)):
        return None
    build = raw.get("build") if isinstance(raw.get("build"), dict) else {}
    reconnect = raw.get("reconnect") if isinstance(raw.get("reconnect"), dict) else {}
    counts = raw.get("case_counts") if isinstance(raw.get("case_counts"), dict) else {}
    return _compact(
        {
            "run_id": run_id,
            "run_url": url,
            "level": raw.get("level") if raw.get("level") in {"nightly", "release"} else None,
            "candidate_ref": _str(raw.get("candidate_ref"), REF_RE),
            "finished_at_utc": _str(raw.get("finished_at_utc"), TIME_RE),
            "outcome": raw["outcome"],
            "detail": _str(raw.get("detail"), re.compile(r"^[A-Za-z0-9 ,;_:()-]{0,120}$")),
            "case_counts": {k: v for k, v in counts.items()
                            if k in PUBLIC_CASE_RESULTS and _int(v, 0, 10_000) is not None} or None,
            "failed_cases": [c for c in raw.get("failed_cases", []) if _str(c, ID_RE)] or None,
            "blocked_reasons": [c for c in raw.get("blocked_reasons", [])
                                if isinstance(c, str) and (PREREQ_RE.fullmatch(c) or
                                                           re.fullmatch(r"[a-z-]{1,40}", c))]
            or None,
            "build": _compact({"commit_sha": _str(build.get("commit_sha"), SHA_RE),
                               "crate_version": _str(build.get("crate_version"), VERSION_RE)})
            or None,
            "firmware": sanitize_firmware((raw.get("firmware") or {}).get("version"),
                                          (raw.get("firmware") or {}).get("sha256")) or None,
            "radio_profile": sanitize_radio_profile(raw.get("radio_profile")) or None,
            "device": sanitize_device(raw.get("device")) or None,
            "metrics": _sanitize_public_metrics(raw.get("metrics")) or None,
            "reconnect": _compact({
                "outcome": reconnect.get("outcome")
                if reconnect.get("outcome") in {PASS, FAIL, "NOT_RUN"} else None,
                "cases": [c for c in reconnect.get("cases", []) if _str(c, ID_RE)] or None,
                "attempts": _int(reconnect.get("attempts"), 0, 100_000),
                "succeeded": _int(reconnect.get("succeeded"), 0, 100_000),
            }) or None,
            "reproduce": [c for c in raw.get("reproduce", []) if isinstance(c, str) and re.fullmatch(
                r"(git checkout [0-9a-f]{40}|cargo xtask hil run --level (nightly|release) "
                r"--profile [a-z0-9-]+( --seed \d+)?)", c)] or None,
        }
    )


def _sanitize_public_metrics(raw: Any) -> dict[str, Any]:
    if not isinstance(raw, dict):
        return {}
    counts = {key: _int(raw.get(key), 0, 10_000_000)
              for key in ("sent", "delivered", "duplicates", "reconnect_attempts",
                          "reconnect_succeeded")}
    floats = {key: _num(raw.get(key), 0, 86_400_000)
              for key in ("latency_p50_ms", "latency_p95_ms", "latency_max_ms")}
    ratio = _num(raw.get("delivery_ratio"), 0, 1)
    return _compact({**counts, **floats, "delivery_ratio": ratio})


def build_summary(lab: Lab, bundles: dict[str, Bundle], jobs: list[dict[str, Any]],
                  context: RunContext, now: datetime, freshness_hours: int,
                  previous: Any = None, recent_runs: list[dict[str, Any]] | None = None,
                  unreadable: int = 0) -> dict[str, Any]:
    if not REPO_RE.fullmatch(context.repository):
        raise PublicationError("repository name is not publishable")
    if context.level not in {"nightly", "release"}:
        raise PublicationError("level must be nightly or release")
    if context.commit_sha is not None and not SHA_RE.fullmatch(context.commit_sha):
        raise PublicationError("commit must be a full lowercase SHA")
    if context.candidate_ref is not None and not REF_RE.fullmatch(context.candidate_ref):
        raise PublicationError("candidate ref is not a plain branch, tag or commit name")
    if not ID_RE.fullmatch(context.workflow):
        raise PublicationError("workflow name is not publishable")
    freshness = timedelta(hours=freshness_hours)
    history = sanitize_previous(previous, lab)
    mapped_jobs = jobs_by_profile(jobs, lab.targets)
    rows = []
    for target in sorted(lab.targets.values(), key=lambda t: (
            EVIDENCE_CLASSES.index(t.evidence_class), not t.rnode_pair, t.order)):
        attempt = build_attempt(target, bundles.get(target.profile_id),
                                mapped_jobs.get(target.profile_id), lab, context, bool(jobs))
        earlier = history.get(target.profile_id, {})
        if attempt is None:
            attempt = earlier.get("last_attempt")
        last_pass = attempt if attempt and attempt["outcome"] == PASS else earlier.get("last_pass")
        expected = context.commit_sha if attempt and attempt.get("run_id") == context.run_id else None
        state, detail = row_state(attempt, now, freshness, expected)
        rows.append(_compact({
            "profile_id": target.profile_id,
            "label": target.label,
            "evidence_class": target.evidence_class,
            "adapter": target.adapter,
            "host_os": target.host_os,
            "rnode_pair": target.rnode_pair,
            "state": state,
            "state_detail": detail,
            "last_attempt": attempt,
            "last_pass": last_pass,
        }))
    summary = _compact({
        "schema": PUBLIC_SCHEMA,
        "generated_at_utc": utc(now),
        "level": context.level,
        "freshness_hours": freshness_hours,
        "workflow": context.workflow,
        "source_run": _compact({
            "run_id": context.run_id,
            "run_url": context.run_url,
            "attempt": context.attempt,
            "commit_sha": context.commit_sha,
            "candidate_ref": context.candidate_ref,
        }),
        "recent_runs": [_public_run(run, context.repository) for run in recent_runs or []] or None,
        "unreadable_evidence_files": unreadable,
        "targets": rows,
    })
    assert_publishable(json.dumps(summary, sort_keys=True))
    return summary


def _public_run(run: dict[str, Any], repository: str) -> dict[str, Any]:
    run_id = _int(run.get("id"), 1, 2**63)
    if run_id is None:
        raise PublicationError("recent run without a numeric id")
    created = parse_time(run.get("created_at"))
    return _compact({
        "run_id": run_id,
        "run_url": f"https://github.com/{repository}/actions/runs/{run_id}",
        "created_at_utc": utc(created) if created else None,
        "event": _str(run.get("event"), ID_RE),
        "status": _str(run.get("status"), ID_RE),
        "conclusion": _str(run.get("conclusion"), ID_RE),
    })


def assert_publishable(text: str) -> None:
    """Refuse output that still contains anything resembling private details."""
    found = sorted(name for name, pattern in LEAK_PATTERNS.items() if pattern.search(text))
    if found:
        raise PublicationError("summary contains non-public details: " + ", ".join(found))
