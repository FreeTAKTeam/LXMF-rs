#!/usr/bin/env python3
"""Load, validate and resolve the cross-implementation benchmark manifest (#826)."""

from __future__ import annotations

import importlib.metadata
import os
import platform
import subprocess
import tomllib
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "tools/benchmarks/cross-implementation.toml"

LAYERS = {"rns", "lxmf"}
KINDS = {"cold", "delivery", "throughput", "stability"}
STATUSES = {"supported", "unsupported", "pending"}
RUNNERS = {"rns_rs_pair", "stamps", "stability"}
PROFILE_KEYS = {
    "smoke": {"cold_runs", "local_deliveries", "throughput_runs", "recovery_runs", "stamp_runs"},
    "full": {"cold_runs", "local_deliveries", "throughput_runs", "recovery_runs", "stamp_runs"},
    "stability": {
        "duration_seconds",
        "warmup_seconds",
        "sample_interval_seconds",
        "delivery_interval_seconds",
    },
}
FULL_MINIMUMS = {"cold_runs": 30, "local_deliveries": 1000}
REVISION_LENGTH = 40


class ManifestError(ValueError):
    """The manifest is incomplete, ambiguous or inconsistent."""


def load(path: Path = MANIFEST, root: Path = ROOT) -> dict[str, Any]:
    manifest = tomllib.loads(path.read_text(encoding="utf-8"))
    pin_files = {
        key: tomllib.loads((root / relative).read_text(encoding="utf-8"))
        for key, relative in manifest.get("pin_files", {}).items()
    }
    validate(manifest, pin_files)
    manifest["resolved_implementations"] = {
        name: resolve_implementation(row, pin_files, manifest["pin_files"])
        for name, row in manifest["implementations"].items()
    }
    return manifest


def lookup(document: dict[str, Any], dotted: str) -> Any:
    value: Any = document
    for part in dotted.split("."):
        if not isinstance(value, dict) or part not in value:
            raise ManifestError(f"pin path {dotted!r} not found")
        value = value[part]
    return value


def resolve_pin(pin: str, pin_files: dict[str, dict[str, Any]]) -> tuple[str, Any]:
    if ":" not in pin:
        raise ManifestError(f"pin {pin!r} must be '<pin file>:<table path>'")
    file_key, dotted = pin.split(":", 1)
    if file_key not in pin_files:
        raise ManifestError(f"pin {pin!r} names unknown pin file {file_key!r}")
    return file_key, lookup(pin_files[file_key], dotted)


def resolve_implementation(
    row: dict[str, Any], pin_files: dict[str, dict[str, Any]], pin_paths: dict[str, str]
) -> dict[str, Any]:
    """Return one implementation with its pinned fields filled from the pin file."""
    resolved = {key: value for key, value in row.items() if key != "pin"}
    if "pin" in row:
        file_key, value = resolve_pin(row["pin"], pin_files)
        resolved["pin_source"] = f"{pin_paths[file_key]}:{row['pin'].split(':', 1)[1]}"
        if isinstance(value, str):
            resolved["revision"] = value
        else:
            for key in ("implementation", "repository", "version", "revision", "toolchain", "build"):
                if key in value:
                    resolved.setdefault(key, value[key])
    return resolved


def is_revision(value: Any) -> bool:
    return (
        isinstance(value, str)
        and len(value) == REVISION_LENGTH
        and all(character in "0123456789abcdef" for character in value)
    )


def validate(manifest: dict[str, Any], pin_files: dict[str, dict[str, Any]]) -> None:
    if manifest.get("schema_version") != 1:
        raise ManifestError("unsupported manifest schema_version")
    for profile, keys in PROFILE_KEYS.items():
        values = manifest.get("profiles", {}).get(profile)
        if not isinstance(values, dict) or not keys <= set(values):
            raise ManifestError(f"profile {profile!r} must define {sorted(keys)}")
        for key in keys:
            if not isinstance(values[key], (int, float)) or values[key] <= 0:
                raise ManifestError(f"profile {profile}.{key} must be positive")
    for key, minimum in FULL_MINIMUMS.items():
        if manifest["profiles"]["full"][key] < minimum:
            raise ManifestError(f"full profile {key} must be at least {minimum}")
    for section in ("workload", "stamp_policy"):
        if not isinstance(manifest.get(section), dict) or not manifest[section]:
            raise ManifestError(f"missing [{section}]")

    implementations = manifest.get("implementations", {})
    if "fabric" not in implementations:
        raise ManifestError("the manifest must describe Fabric itself")
    for name, row in implementations.items():
        layers = row.get("layers")
        if not layers or not set(layers) <= LAYERS:
            raise ManifestError(f"implementation {name!r} has invalid layers")
        resolved = resolve_implementation(row, pin_files, manifest.get("pin_files", {}))
        revision = resolved.get("revision")
        if name == "fabric":
            if revision != "checkout":
                raise ManifestError("Fabric is measured at the checked-out revision")
        elif not is_revision(revision) and not is_revision(resolved.get("candidate_revision")):
            raise ManifestError(f"implementation {name!r} has no full commit revision")
        if not resolved.get("repository"):
            raise ManifestError(f"implementation {name!r} has no repository")

    operations = {}
    for row in manifest.get("operations", []):
        if row.get("id") in operations:
            raise ManifestError(f"duplicate operation {row.get('id')!r}")
        if row.get("layer") not in LAYERS or row.get("kind") not in KINDS or not row.get("boundary"):
            raise ManifestError(f"operation {row.get('id')!r} needs layer, kind and boundary")
        operations[row["id"]] = row

    seen = set()
    for cell in manifest.get("cells", []):
        key = (cell.get("implementation"), cell.get("operation"), cell.get("mode"))
        if key in seen:
            raise ManifestError(f"duplicate cell {key}")
        seen.add(key)
        implementation, operation, mode = key
        if implementation not in implementations:
            raise ManifestError(f"cell {key} names an unknown implementation")
        if operation not in operations:
            raise ManifestError(f"cell {key} names an unknown operation")
        if not isinstance(mode, str) or not mode:
            raise ManifestError(f"cell {key} has no mode")
        status = cell.get("status")
        if status not in STATUSES:
            raise ManifestError(f"cell {key} has invalid status {status!r}")
        if status == "supported":
            if cell.get("runner") not in RUNNERS:
                raise ManifestError(f"supported cell {key} needs a known runner")
            if "candidate_revision" in implementations[implementation]:
                raise ManifestError(f"supported cell {key} uses an implementation that is only a candidate")
        elif not cell.get("reason"):
            raise ManifestError(f"{status} cell {key} needs a reason")
        layer = operations[operation]["layer"]
        if status == "supported" and layer not in implementations[implementation]["layers"]:
            raise ManifestError(f"cell {key} measures {layer} on an implementation without it")


def cells(manifest: dict[str, Any], runner: str | None = None) -> list[dict[str, Any]]:
    rows = manifest["cells"]
    if runner is not None:
        rows = [row for row in rows if row.get("runner") == runner and row["status"] == "supported"]
    return rows


def operation_layer(manifest: dict[str, Any], operation: str) -> str:
    return next(row["layer"] for row in manifest["operations"] if row["id"] == operation)


def _first_line(command: list[str], cwd: Path | None = None) -> str | None:
    try:
        output = subprocess.run(
            command, cwd=cwd, check=True, capture_output=True, text=True, timeout=30
        ).stdout
    except (OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired):
        return None
    return output.strip().splitlines()[0] if output.strip() else None


def _distribution_version(name: str) -> str | None:
    try:
        return importlib.metadata.version(name)
    except importlib.metadata.PackageNotFoundError:
        return None


def _cpu_info() -> dict[str, Any]:
    info: dict[str, Any] = {"logical_cpus": os.cpu_count()}
    cpuinfo = Path("/proc/cpuinfo")
    if cpuinfo.is_file():
        for line in cpuinfo.read_text(encoding="utf-8").splitlines():
            if line.lower().startswith("model name") and ":" in line:
                info["model"] = line.split(":", 1)[1].strip()
                break
    governor = Path("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
    if governor.is_file():
        info["governor"] = governor.read_text(encoding="utf-8").strip()
    return info


def _memory_bytes() -> int | None:
    meminfo = Path("/proc/meminfo")
    if not meminfo.is_file():
        return None
    for line in meminfo.read_text(encoding="utf-8").splitlines():
        if line.startswith("MemTotal:"):
            return int(line.split()[1]) * 1024
    return None


def host_record(root: Path = ROOT) -> dict[str, Any]:
    """Hardware and toolchain of the host running the benchmark, read now."""
    return {
        "os": platform.platform(),
        "kernel": platform.release(),
        "architecture": platform.machine(),
        "cpu": _cpu_info(),
        "memory_total_bytes": _memory_bytes(),
        "virtualization": _first_line(["systemd-detect-virt"]),
        "github_runner": {
            key: os.environ[key]
            for key in ("RUNNER_NAME", "RUNNER_OS", "RUNNER_ARCH", "ImageOS", "ImageVersion")
            if key in os.environ
        },
        "toolchains": {
            "rustc": _first_line(["rustc", "--version"], root),
            "cargo": _first_line(["cargo", "--version"], root),
            "python": platform.python_version(),
            "python_cryptography": _distribution_version("cryptography"),
            "go": _first_line(["go", "version"]),
        },
        "fabric_revision": _first_line(["git", "rev-parse", "HEAD"], root),
        "fabric_dirty": bool(_first_line(["git", "status", "--porcelain"], root)),
    }
