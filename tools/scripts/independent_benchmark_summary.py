#!/usr/bin/env python3
"""Summarise raw cross-implementation benchmark samples (#826).

Raw samples are JSON lines. A sample record is one timed attempt:

    {"implementation", "operation", "mode", "run", "ok", "seconds",
     "duplicates", "error", "processes"?}

A resource record carries process accounting for a whole run:

    {"record": "resources", "implementation", "operation", "mode",
     "processes": {"<process>": {"cpu_seconds", "peak_rss_bytes"}}}

The summary is computed per (implementation, operation, mode) cell only.
It never ranks or divides one implementation's result by another's.
"""

from __future__ import annotations

import argparse
import json
import statistics
from pathlib import Path
from typing import Any, Iterable

SCHEMA = "lxmf-rs-cross-implementation-benchmark-v1"
CellKey = tuple[str, str, str]


def percentile(samples: list[float], fraction: float) -> float:
    """Nearest-rank percentile, as the existing independent harness reports it."""
    ordered = sorted(samples)
    return ordered[round((len(ordered) - 1) * fraction)]


def read_raw(path: Path) -> list[dict[str, Any]]:
    rows = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError as error:
            raise ValueError(f"{path}:{number}: {error}") from error
        validate_record(row, f"{path}:{number}")
        rows.append(row)
    return rows


def validate_record(row: Any, where: str) -> None:
    if not isinstance(row, dict):
        raise ValueError(f"{where}: record is not an object")
    for key in ("implementation", "operation", "mode"):
        if not isinstance(row.get(key), str) or not row[key]:
            raise ValueError(f"{where}: missing {key}")
    if row.get("record") == "resources":
        if not isinstance(row.get("processes"), dict) or not row["processes"]:
            raise ValueError(f"{where}: resource record without processes")
        return
    if row.get("record", "sample") != "sample":
        raise ValueError(f"{where}: unknown record type {row.get('record')!r}")
    if type(row.get("ok")) is not bool or type(row.get("run")) is not int:
        raise ValueError(f"{where}: sample needs boolean ok and integer run")
    if row["ok"] and not isinstance(row.get("seconds"), (int, float)):
        raise ValueError(f"{where}: successful sample without seconds")
    if not row["ok"] and not row.get("error"):
        raise ValueError(f"{where}: failed sample without error")
    duplicates = row.get("duplicates", 0)
    if type(duplicates) is not int or duplicates < 0:
        raise ValueError(f"{where}: duplicates must be a non-negative integer")


def _cell_key(row: dict[str, Any]) -> CellKey:
    return (row["implementation"], row["operation"], row["mode"])


def _merge_processes(target: dict[str, dict[str, Any]], processes: dict[str, Any]) -> None:
    for name, values in processes.items():
        entry = target.setdefault(name, {"cpu_seconds": 0.0, "peak_rss_bytes": 0})
        cpu = values.get("cpu_seconds")
        if isinstance(cpu, (int, float)):
            entry["cpu_seconds"] += float(cpu)
        rss = values.get("peak_rss_bytes")
        if isinstance(rss, (int, float)):
            entry["peak_rss_bytes"] = max(entry["peak_rss_bytes"], int(rss))


def summarize_cell(rows: Iterable[dict[str, Any]]) -> dict[str, Any]:
    samples = [row for row in rows if row.get("record", "sample") == "sample"]
    processes: dict[str, dict[str, Any]] = {}
    for row in rows:
        if row.get("processes"):
            _merge_processes(processes, row["processes"])
    timings = [float(row["seconds"]) for row in samples if row["ok"]]
    failures = [row for row in samples if not row["ok"]]
    summary: dict[str, Any] = {
        "status": "measured",
        "sample_size": len(samples),
        "successes": len(timings),
        "failures": len(failures),
        "duplicates": sum(int(row.get("duplicates", 0)) for row in samples),
        "p50_seconds": statistics.median(timings) if timings else None,
        "p95_seconds": percentile(timings, 0.95) if timings else None,
        "max_seconds": max(timings) if timings else None,
        "processes": processes,
        "failure_reasons": sorted({str(row["error"]) for row in failures}),
    }
    return summary


def summarize(
    raw: list[dict[str, Any]], manifest: dict[str, Any], metadata: dict[str, Any]
) -> dict[str, Any]:
    grouped: dict[CellKey, list[dict[str, Any]]] = {}
    for row in raw:
        grouped.setdefault(_cell_key(row), []).append(row)
    layers = {row["id"]: row["layer"] for row in manifest["operations"]}
    declared = {_cell_key(cell): cell for cell in manifest["cells"]}
    undeclared = sorted(set(grouped) - set(declared))
    if undeclared:
        raise ValueError(f"raw samples for cells the manifest does not declare: {undeclared}")
    rows = []
    for key, cell in declared.items():
        row = {
            "implementation": key[0],
            "operation": key[1],
            "mode": key[2],
            "layer": layers[key[1]],
        }
        if cell["status"] != "supported":
            row.update({"status": cell["status"], "reason": cell["reason"]})
        elif key not in grouped:
            row.update({"status": "not_run", "reason": "selected profile or filter did not run this cell"})
        else:
            row.update(summarize_cell(grouped[key]))
        rows.append(row)
    rows.sort(key=lambda row: (row["layer"], row["operation"], row["implementation"], row["mode"]))
    return {
        "schema": SCHEMA,
        "metadata": metadata,
        "cells": rows,
        "totals": {
            "measured_cells": sum(row["status"] == "measured" for row in rows),
            "cells_with_failures": sum(row.get("failures", 0) > 0 for row in rows),
            "cells_with_duplicates": sum(row.get("duplicates", 0) > 0 for row in rows),
        },
    }


def _seconds(value: float | None) -> str:
    if value is None:
        return "-"
    if value < 0.001:
        return f"{value * 1_000_000:.0f} us"
    if value < 1:
        return f"{value * 1000:.2f} ms"
    return f"{value:.3f} s"


def _processes(row: dict[str, Any]) -> tuple[str, str]:
    processes = row.get("processes") or {}
    if not processes:
        return "-", "-"
    names = sorted(processes)
    cpu = ", ".join(f"{name} {processes[name]['cpu_seconds']:.3f} s" for name in names)
    rss = ", ".join(
        f"{name} {processes[name]['peak_rss_bytes'] / 1_048_576:.1f} MiB" for name in names
    )
    return cpu, rss


def render_markdown(summary: dict[str, Any]) -> str:
    metadata = summary["metadata"]
    lines = [
        "# Cross-implementation benchmark summary",
        "",
        f"Profile `{metadata.get('profile')}`, Fabric revision `{metadata.get('host', {}).get('fabric_revision')}`, "
        f"generated `{metadata.get('generated_at_utc')}`.",
        "Each row is one implementation, operation and mode. Rows are not ranked and are not comparable "
        "across operations or modes; see the manifest for each boundary.",
        "",
    ]
    for layer in ("rns", "lxmf"):
        measured = [
            row for row in summary["cells"] if row["layer"] == layer and row["status"] == "measured"
        ]
        lines += [f"## {layer.upper()} measured cells", ""]
        if measured:
            lines += [
                "| Operation | Implementation | Mode | n | Failures | Duplicates | p50 | p95 | CPU time | Peak RSS |",
                "|---|---|---|---:|---:|---:|---:|---:|---|---|",
            ]
            for row in measured:
                cpu, rss = _processes(row)
                lines.append(
                    f"| {row['operation']} | {row['implementation']} | {row['mode']} | "
                    f"{row['sample_size']} | {row['failures']} | {row['duplicates']} | "
                    f"{_seconds(row['p50_seconds'])} | {_seconds(row['p95_seconds'])} | {cpu} | {rss} |"
                )
        else:
            lines.append("No measured cells.")
        lines.append("")
    other = [row for row in summary["cells"] if row["status"] != "measured"]
    if other:
        lines += [
            "## Unsupported, pending and not-run cells",
            "",
            "| Layer | Operation | Implementation | Mode | Status | Reason |",
            "|---|---|---|---|---|---|",
        ]
        for row in other:
            lines.append(
                f"| {row['layer']} | {row['operation']} | {row['implementation']} | {row['mode']} | "
                f"{row['status'].upper()} | {row['reason']} |"
            )
        lines.append("")
    return "\n".join(lines)


def write_outputs(summary: dict[str, Any], output_dir: Path) -> tuple[Path, Path]:
    output_dir.mkdir(parents=True, exist_ok=True)
    json_path = output_dir / "summary.json"
    markdown_path = output_dir / "summary.md"
    json_path.write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    markdown_path.write_text(render_markdown(summary), encoding="utf-8")
    return json_path, markdown_path


def main() -> int:
    parser = argparse.ArgumentParser(description="Recompute summary.json and summary.md from a run directory")
    parser.add_argument("run_dir", type=Path, help="directory holding raw.jsonl and run.json")
    args = parser.parse_args()
    metadata = json.loads((args.run_dir / "run.json").read_text(encoding="utf-8"))
    manifest = metadata.pop("manifest")
    summary = summarize(read_raw(args.run_dir / "raw.jsonl"), manifest, metadata)
    for path in write_outputs(summary, args.run_dir):
        print(path)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
