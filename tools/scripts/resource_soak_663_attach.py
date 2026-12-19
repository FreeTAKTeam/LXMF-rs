#!/usr/bin/env python3
"""Issue #663/#709/#780 memory soak: sample an already-running reticulumd.

Unlike ``resource_soak_663.py``, this starts nothing. It reads ``GET /metrics``
from a daemon that is already running (production hub or client node) and
appends one JSON line per sample, so it can run from a systemd timer for days
or in a short loop for a 30-minute client measurement.

Subcommands:
  sample  fetch /metrics once (or --count times, --interval seconds apart) and
          append the memory fields to a JSONL file
  report  render a Markdown summary (per-owner growth rates) from that file

Each sample keeps the daemon's own memory block (smaps_rollup and cgroup v2),
``providers.heap.rust_allocated_bytes`` and every field of
``providers.transport_tables``, including the ``*_estimated_bytes`` fields
added in #794. The estimates are capacity x element-size figures, not
allocator measurements; the report compares their growth with the heap's.

Standard library only, so the file can be copied to a host on its own.
"""
from __future__ import annotations

import argparse
import hashlib
import http.client
import json
import os
import socket
import subprocess
import sys
import time
import urllib.parse
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Callable, Iterable, Optional

SAMPLE_SCHEMA = "lxmf-rs-memory-soak-attach-sample-v1"
MIB = 1024 * 1024
ESTIMATE_FIELDS = (
    "packet_cache_current_estimated_bytes",
    "packet_cache_previous_estimated_bytes",
    "announce_cache_estimated_bytes",
    "path_table_estimated_bytes",
    "single_out_destinations_estimated_bytes",
    "announce_queue_estimated_bytes",
)
COUNT_FIELDS = (
    "packet_cache_hashes",
    "announce_cache_entries",
    "path_entries",
    "single_out_destinations",
    "peer_crypto",
    "random_blob_count",
    "link_entries",
    "tunnel_entries",
    "announce_queue_entries",
)
EVENT_KEYS = ("high", "max", "oom", "oom_kill")


# ---------------------------------------------------------------- fetch


class UnixHTTPConnection(http.client.HTTPConnection):
    """HTTP over the daemon's private ``--rpc-unix`` socket."""

    def __init__(self, path: str, timeout: float):
        super().__init__("localhost", timeout=timeout)
        self._socket_path = path

    def connect(self) -> None:
        sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        sock.settimeout(self.timeout)
        sock.connect(self._socket_path)
        self.sock = sock


def fetch_metrics(unix_socket: Optional[str], url: Optional[str], token: Optional[str],
                  timeout: float) -> dict[str, Any]:
    headers = {"Accept": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    if unix_socket:
        connection: http.client.HTTPConnection = UnixHTTPConnection(unix_socket, timeout)
        path = "/metrics"
    else:
        parsed = urllib.parse.urlsplit(url or "")
        if parsed.scheme == "https":
            connection = http.client.HTTPSConnection(parsed.netloc, timeout=timeout)
        elif parsed.scheme == "http":
            connection = http.client.HTTPConnection(parsed.netloc, timeout=timeout)
        else:
            raise ValueError(f"unsupported metrics URL: {url!r}")
        path = parsed.path or "/metrics"
    try:
        connection.request("GET", path, headers=headers)
        response = connection.getresponse()
        body = response.read()
    finally:
        connection.close()
    if response.status != 200:
        raise RuntimeError(f"/metrics returned HTTP {response.status}: {body[:200]!r}")
    return json.loads(body.decode("utf-8"))


def systemd_unit_state(unit: str) -> dict[str, Any]:
    keys = ("MainPID", "NRestarts", "ActiveState", "ActiveEnterTimestamp")
    try:
        output = subprocess.run(
            ["systemctl", "show", unit, "--property=" + ",".join(keys)],
            check=True, capture_output=True, text=True, timeout=10,
        ).stdout
    except (OSError, subprocess.SubprocessError) as error:
        return {"unit": unit, "error": str(error)}
    state: dict[str, Any] = {"unit": unit}
    for line in output.splitlines():
        key, _, value = line.partition("=")
        if key in ("MainPID", "NRestarts"):
            state[key] = int(value) if value.isdigit() else None
        elif key in keys:
            state[key] = value
    return state


def executable_identity(pid: Optional[int]) -> dict[str, Any]:
    if not pid:
        return {}
    exe = Path(f"/proc/{pid}/exe")
    try:
        target = os.readlink(exe)
        digest = hashlib.sha256()
        with exe.open("rb") as handle:
            for chunk in iter(lambda: handle.read(1 << 20), b""):
                digest.update(chunk)
        return {"exe": target, "exe_sha256": digest.hexdigest()}
    except OSError as error:
        return {"exe_error": str(error)}


# ---------------------------------------------------------------- extract


def _get(mapping: Any, *path: str) -> Any:
    for key in path:
        if not isinstance(mapping, dict):
            return None
        mapping = mapping.get(key)
    return mapping


def extract_sample(metrics: dict[str, Any]) -> dict[str, Any]:
    """Keep only the memory-related parts of a /metrics snapshot."""
    memory = metrics.get("memory") or {}
    process = memory.get("process") or {}
    cgroup = memory.get("cgroup") or {}
    tables = _get(metrics, "providers", "transport_tables") or {}
    return {
        "sdk_version": _get(metrics, "meta", "sdk_version"),
        "rust_allocated_bytes": _get(metrics, "providers", "heap", "rust_allocated_bytes"),
        "process": {key: process.get(key) for key in (
            "rss_bytes", "anon_bytes", "swap_bytes", "private_dirty_bytes")},
        "cgroup": {
            "memory_current_bytes": cgroup.get("memory_current_bytes"),
            "memory_swap_current_bytes": cgroup.get("memory_swap_current_bytes"),
            "memory_high_bytes": cgroup.get("memory_high_bytes"),
            "memory_max_bytes": cgroup.get("memory_max_bytes"),
            "anon_bytes": _get(cgroup, "memory_stat", "anon"),
            "file_bytes": _get(cgroup, "memory_stat", "file"),
            "memory_events": {key: _get(cgroup, "memory_events", key) for key in EVENT_KEYS},
        },
        "transport_tables": tables if isinstance(tables, dict) else {},
    }


def take_sample(args: argparse.Namespace) -> dict[str, Any]:
    now = time.time()
    record: dict[str, Any] = {
        "schema": SAMPLE_SCHEMA,
        "unix_time": now,
        "utc": datetime.fromtimestamp(now, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    if args.label:
        record["label"] = args.label
    pid = args.pid
    if args.unit:
        record["systemd"] = systemd_unit_state(args.unit)
        pid = pid or record["systemd"].get("MainPID")
    if pid:
        record["pid"] = pid
        if args.hash_exe:
            record.update(executable_identity(pid))
    token = os.environ.get(args.token_env) if args.token_env else None
    try:
        metrics = fetch_metrics(args.unix_socket, args.url, token, args.timeout)
        record["ok"] = True
        record.update(extract_sample(metrics))
    except Exception as error:  # noqa: BLE001 - record the failure, keep sampling
        record["ok"] = False
        record["error"] = f"{type(error).__name__}: {error}"
    return record


def cmd_sample(args: argparse.Namespace) -> int:
    if not args.unix_socket and not args.url:
        print("one of --unix-socket or --url is required", file=sys.stderr)
        return 2
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    failures = 0
    for index in range(args.count):
        if index:
            time.sleep(args.interval)
        record = take_sample(args)
        failures += 0 if record["ok"] else 1
        with out.open("a", encoding="utf-8") as handle:
            handle.write(json.dumps(record, sort_keys=True) + "\n")
        status = "ok" if record["ok"] else record["error"]
        print(f"{record['utc']} sample {index + 1}/{args.count}: {status}", file=sys.stderr)
    return 1 if failures == args.count else 0


# ---------------------------------------------------------------- report


def load_samples(path: Path) -> list[dict[str, Any]]:
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError:
            continue
        if row.get("schema") == SAMPLE_SCHEMA:
            rows.append(row)
    rows.sort(key=lambda row: row["unix_time"])
    return rows


def estimate_sum(row: dict[str, Any]) -> Optional[int]:
    tables = row.get("transport_tables") or {}
    values = [tables.get(field) for field in ESTIMATE_FIELDS]
    # announce_queue_* is null while the interface manager is busy; the others
    # must be present for the sum to mean anything.
    required = [value for field, value in zip(ESTIMATE_FIELDS, values)
                if field != "announce_queue_estimated_bytes"]
    if any(not isinstance(value, (int, float)) for value in required):
        return None
    return int(sum(value for value in values if isinstance(value, (int, float))))


def split_runs(rows: list[dict[str, Any]]) -> list[list[dict[str, Any]]]:
    """Split samples where the daemon restarted (PID or binary changed)."""
    runs: list[list[dict[str, Any]]] = []
    previous_key = object()
    for row in rows:
        key = (row.get("pid"), row.get("exe_sha256"))
        if not runs or (key != previous_key and row.get("pid") is not None):
            runs.append([])
        runs[-1].append(row)
        if row.get("pid") is not None:
            previous_key = key
    return runs


def slope_per_hour(rows: Iterable[dict[str, Any]],
                   getter: Callable[[dict[str, Any]], Any]) -> Optional[float]:
    """Least-squares slope in units per hour, or None with fewer than 2 points."""
    points = [(row["unix_time"] / 3600.0, getter(row)) for row in rows]
    points = [(x, float(y)) for x, y in points if isinstance(y, (int, float))]
    if len(points) < 2:
        return None
    mean_x = sum(x for x, _ in points) / len(points)
    mean_y = sum(y for _, y in points) / len(points)
    denominator = sum((x - mean_x) ** 2 for x, _ in points)
    if denominator == 0:
        return None
    return sum((x - mean_x) * (y - mean_y) for x, y in points) / denominator


def mib(value: Any, digits: int = 1) -> str:
    return "n/a" if not isinstance(value, (int, float)) else f"{value / MIB:.{digits}f}"


def _text(value: Any) -> str:
    return "n/a" if value is None else str(value)


def rate(value: Optional[float]) -> str:
    return "n/a" if value is None else f"{value / MIB:+.2f}"


SERIES: tuple[tuple[str, Callable[[dict[str, Any]], Any]], ...] = (
    ("Rust heap (`rust_allocated_bytes`)", lambda r: r.get("rust_allocated_bytes")),
    ("Sum of `*_estimated_bytes`", estimate_sum),
    *tuple((f"`{field}`", (lambda f: lambda r: (r.get("transport_tables") or {}).get(f))(field))
           for field in ESTIMATE_FIELDS),
    ("Process anonymous", lambda r: _get(r, "process", "anon_bytes")),
    ("Process swap", lambda r: _get(r, "process", "swap_bytes")),
    ("Cgroup anon", lambda r: _get(r, "cgroup", "anon_bytes")),
    ("Cgroup file", lambda r: _get(r, "cgroup", "file_bytes")),
    ("Cgroup swap", lambda r: _get(r, "cgroup", "memory_swap_current_bytes")),
)


def render_run(run: list[dict[str, Any]], number: int, max_rows: int) -> list[str]:
    ok = [row for row in run if row.get("ok")]
    first, last = run[0], run[-1]
    hours = (last["unix_time"] - first["unix_time"]) / 3600.0
    lines = [
        f"## Run {number}: {first['utc']} to {last['utc']} ({hours:.1f} h)",
        "",
        f"- Samples: {len(run)} ({len(run) - len(ok)} failed fetches)",
        f"- PID {first.get('pid', 'n/a')}, SDK {first.get('sdk_version', 'n/a')}, "
        f"binary sha256 {str(first.get('exe_sha256', 'n/a'))[:16]}",
    ]
    if len(ok) < 2:
        return lines + ["", "Fewer than two successful samples; no rates.", ""]
    events_first = _get(ok[0], "cgroup", "memory_events") or {}
    events_last = _get(ok[-1], "cgroup", "memory_events") or {}
    deltas = []
    for key in EVENT_KEYS:
        a, b = events_first.get(key), events_last.get(key)
        deltas.append(f"{key} n/a" if a is None or b is None else f"{key} {b - a:+d}")
    lines.append(f"- Cgroup `memory.events` change: {', '.join(deltas)}")
    lines += ["", "| Series | First MiB | Last MiB | Slope MiB/h |", "|---|---:|---:|---:|"]
    slopes = {}
    for name, getter in SERIES:
        slope = slope_per_hour(ok, getter)
        slopes[name] = slope
        lines.append(f"| {name} | {mib(getter(ok[0]))} | {mib(getter(ok[-1]))} | {rate(slope)} |")
    if not any(row.get("transport_tables") for row in ok):
        lines += ["", "`providers.transport_tables` was not published: transport is off, "
                  "or the daemon predates #794 (`c1438f6`)."]
    heap = slopes[SERIES[0][0]]
    tables = slopes[SERIES[1][0]]
    lines.append("")
    if heap is None or tables is None:
        lines.append("Attribution: not computable (heap or table estimates missing).")
    elif heap <= 0:
        lines.append(f"Attribution: the heap did not grow in this run ({rate(heap)} MiB/h).")
    else:
        share = tables / heap * 100
        lines.append(
            f"Attribution: the transport-table estimates grew {rate(tables)} MiB/h against "
            f"{rate(heap)} MiB/h of heap, about {share:.0f}% of the heap growth. "
            "Estimates are capacity x element size, not allocator measurements."
        )
    if hours < 12:
        lines.append(f"This run covers {hours:.1f} h. Over less than 12 h the slopes include "
                     "warm-up and duplicate-filter rotation, so read them as indicative only.")
    lines += ["", "| UTC | Heap | Est. sum | Anon | Swap | Cg anon | Cg file | high events |",
              "|---|---:|---:|---:|---:|---:|---:|---:|"]
    step = max(1, -(-len(ok) // max_rows))
    indices = sorted(set(range(0, len(ok), step)) | {len(ok) - 1})
    for row in (ok[index] for index in indices):
        lines.append(
            f"| {row['utc'][5:16].replace('T', ' ')} | {mib(row.get('rust_allocated_bytes'))} "
            f"| {mib(estimate_sum(row))} | {mib(_get(row, 'process', 'anon_bytes'))} "
            f"| {mib(_get(row, 'process', 'swap_bytes'))} | {mib(_get(row, 'cgroup', 'anon_bytes'))} "
            f"| {mib(_get(row, 'cgroup', 'file_bytes'))} "
            f"| {_text(_get(row, 'cgroup', 'memory_events', 'high'))} |"
        )
    counts = [f"`{field}` {(_get(ok[0], 'transport_tables', field))} → "
              f"{(_get(ok[-1], 'transport_tables', field))}" for field in COUNT_FIELDS]
    lines += ["", "Table counts, first → last: " + "; ".join(counts) + ".", ""]
    return lines


def render_report(rows: list[dict[str, Any]], max_rows: int = 24) -> str:
    if not rows:
        return "# Memory soak\n\nNo samples.\n"
    runs = split_runs(rows)
    lines = ["# Memory soak (attached collector)", "",
             f"{len(rows)} samples in {len(runs)} daemon run(s). MiB = 1,048,576 bytes.", ""]
    for number, run in enumerate(runs, 1):
        lines += render_run(run, number, max_rows)
    return "\n".join(lines)


def cmd_report(args: argparse.Namespace) -> int:
    rows = load_samples(Path(args.samples))
    if args.since:
        since = datetime.strptime(args.since, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
        rows = [row for row in rows if row["unix_time"] >= since.timestamp()]
    text = render_report(rows, args.max_rows)
    if args.output:
        Path(args.output).write_text(text + "\n", encoding="utf-8")
    else:
        print(text)
    return 0


# ---------------------------------------------------------------- cli


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    sample = sub.add_parser("sample", help="append /metrics memory fields to a JSONL file")
    source = sample.add_mutually_exclusive_group()
    source.add_argument("--unix-socket", help="daemon --rpc-unix socket path")
    source.add_argument("--url", help="metrics URL, e.g. http://127.0.0.1:4242/metrics")
    sample.add_argument("--out", required=True, help="JSONL file to append to")
    sample.add_argument("--unit", help="systemd unit, to record PID and restarts")
    sample.add_argument("--pid", type=int, help="daemon PID if not using --unit")
    sample.add_argument("--no-hash-exe", dest="hash_exe", action="store_false",
                        help="skip hashing /proc/<pid>/exe")
    sample.add_argument("--token-env", help="environment variable holding a bearer token")
    sample.add_argument("--label", help="free-text label stored with each sample")
    sample.add_argument("--count", type=int, default=1)
    sample.add_argument("--interval", type=float, default=60.0, help="seconds between samples")
    sample.add_argument("--timeout", type=float, default=15.0)
    sample.set_defaults(func=cmd_sample)
    report = sub.add_parser("report", help="render Markdown from a JSONL file")
    report.add_argument("samples")
    report.add_argument("--since", help="only samples at or after this UTC time (YYYY-MM-DDTHH:MM:SSZ)")
    report.add_argument("--max-rows", type=int, default=24)
    report.add_argument("--output", help="write here instead of stdout")
    report.set_defaults(func=cmd_report)
    return parser


def main(argv: Optional[list[str]] = None) -> int:
    args = build_parser().parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
