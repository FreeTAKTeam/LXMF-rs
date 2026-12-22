#!/usr/bin/env python3
"""LXMF delivery-stamp generation: Fabric and pinned Python LXMF, one fresh process per run (#826)."""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Callable

from independent_benchmark_rns_rs import describe, sample

Sink = Callable[[dict[str, Any]], None]
MODE = "lxmf-delivery-cost-8"


def message_id(run: int) -> str:
    return hashlib.sha256(f"lxmf-rs-826-stamp-{run}".encode("ascii")).hexdigest()


def run_child(command: list[str], env: dict[str, str] | None, timeout: float) -> tuple[dict[str, Any], dict[str, Any]]:
    """Run one child to completion; return its JSON line and its CPU time.

    `os.wait4` CPU time covers the child and every descendant it waited for,
    including Python's stamp worker processes. Its `ru_maxrss` is not used:
    on Linux it carries the forking parent's memory across exec, so the child
    reports its own `VmHWM` instead.
    """
    with tempfile.TemporaryFile("w+") as stdout_file, tempfile.TemporaryFile("w+") as stderr_file:
        process = subprocess.Popen(command, env=env, stdout=stdout_file, stderr=stderr_file, text=True)
        status, usage = _wait(process, command[0], timeout)
        stdout_file.seek(0)
        stderr_file.seek(0)
        stdout, stderr = stdout_file.read(), stderr_file.read()
    code = os.waitstatus_to_exitcode(status)
    if code != 0:
        raise RuntimeError(f"exit {code}: {stderr.strip()[-400:]}")
    lines = [line for line in stdout.splitlines() if line.startswith("{")]
    if not lines:
        raise RuntimeError(f"no JSON result in child output: {stdout[-400:]}")
    result = json.loads(lines[-1])
    accounting: dict[str, Any] = {"cpu_seconds": usage.ru_utime + usage.ru_stime}
    if isinstance(result.get("peak_rss_bytes"), int):
        accounting["peak_rss_bytes"] = result["peak_rss_bytes"]
    return result, accounting


def _wait(process: subprocess.Popen[str], name: str, timeout: float) -> tuple[int, Any]:
    deadline = time.monotonic() + timeout
    while True:
        pid, status, usage = os.wait4(process.pid, os.WNOHANG)
        if pid:
            process.returncode = os.waitstatus_to_exitcode(status)
            return status, usage
        if time.monotonic() > deadline:
            process.kill()
            _pid, killed, _usage = os.wait4(process.pid, 0)
            process.returncode = os.waitstatus_to_exitcode(killed)
            raise TimeoutError(f"{name} did not finish within {timeout:.0f} s")
        time.sleep(0.005)


def measure(
    implementation: str,
    process_name: str,
    runs: int,
    cost: int,
    command: Callable[[str], list[str]],
    env: dict[str, str] | None,
    emit: Sink,
) -> None:
    for run in range(runs):
        try:
            result, accounting = run_child(command(message_id(run)), env, timeout=600)
            if result.get("cost") != cost or int(result.get("value", -1)) < cost:
                raise AssertionError(f"stamp result does not meet cost {cost}: {result}")
            emit(sample(implementation, "stamp_generation", MODE, run, float(result["seconds"]),
                        processes={process_name: accounting},
                        details={"value": result["value"], "stamp_bytes": result["stamp_bytes"]}))
        except Exception as error:  # Recorded as a failed sample; nothing is retried.
            emit(sample(implementation, "stamp_generation", MODE, run, error=describe(error)))


def build_fabric_example(root: Path) -> Path:
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "-p", "lxmf-wire", "--example", "stamp_generation_benchmark"],
        cwd=root,
        check=True,
    )
    return root / "target/release/examples/stamp_generation_benchmark"


def run(root: Path, manifest: dict[str, Any], runs: int, selected: set[str], skip_build: bool, emit: Sink) -> None:
    policy = manifest["stamp_policy"]
    cost = int(policy["lxmf_delivery_cost"])
    rounds = int(policy["workblock_expand_rounds"])
    implementations = manifest["resolved_implementations"]
    if "fabric" in selected:
        binary = root / "target/release/examples/stamp_generation_benchmark"
        if not skip_build:
            binary = build_fabric_example(root)
        elif not binary.is_file():
            raise RuntimeError(f"--skip-build requires an existing {binary}")
        measure("fabric", "fabric", runs, cost, lambda mid: [str(binary), mid, str(cost)], None, emit)
    if "python_lxmf" in selected:
        references = root / "target/python-references"
        env = os.environ.copy()
        env["PYTHONPATH"] = os.pathsep.join(
            [str(references / "Reticulum"), str(references / "LXMF")]
        )
        script = root / "tools/scripts/independent_benchmark_stamp_python.py"
        measure(
            "python_lxmf",
            "python_lxmf",
            runs,
            cost,
            lambda mid: [
                sys.executable,
                str(script),
                mid,
                str(cost),
                "--expand-rounds",
                str(rounds),
                "--expected-rns-ref",
                implementations["python_rns"]["revision"],
                "--expected-lxmf-ref",
                implementations["python_lxmf"]["revision"],
            ],
            env,
            emit,
        )
