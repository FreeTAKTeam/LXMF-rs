#!/usr/bin/env python3
"""Fabric and pinned rns-rs measurements for the cross-implementation benchmark (#826).

Every measurement records an attempt, successful or not, so that sample
size, failures and duplicates can be reported. Nothing is retried.
"""

from __future__ import annotations

import base64
import signal
import time
from collections import Counter
from pathlib import Path
from typing import Any, Callable

from independent_interop_rns_rs import (
    ensure_rns_outbound,
    exchange_announces,
    write_rns_rs_config,
)
from independent_interop_support import (
    ManagedProcess,
    RnsRsControl,
    RnsRsNode,
    RustProbe,
    b64,
    free_port,
    wait_until,
)
from independent_performance import process_stats

POLL_SECONDS = 0.001
# Recovery takes seconds; a coarser poll keeps the harness's own control-plane
# load on the restarted process low.
RECOVERY_POLL_SECONDS = 0.01
Record = dict[str, Any]
Sink = Callable[[Record], None]


def sample(
    implementation: str,
    operation: str,
    mode: str,
    run: int,
    seconds: float | None = None,
    error: str | None = None,
    duplicates: int = 0,
    processes: dict[str, Any] | None = None,
    details: dict[str, Any] | None = None,
) -> Record:
    record: Record = {
        "record": "sample",
        "implementation": implementation,
        "operation": operation,
        "mode": mode,
        "run": run,
        "ok": error is None,
        "seconds": seconds,
        "duplicates": duplicates,
        "error": error,
    }
    if processes:
        record["processes"] = processes
    if details:
        record["details"] = details
    return record


def resources(implementation: str, operation: str, mode: str, processes: dict[str, Any]) -> Record:
    return {
        "record": "resources",
        "implementation": implementation,
        "operation": operation,
        "mode": mode,
        "processes": processes,
    }


def rust_event(rust: RustProbe, predicate: Callable[[dict[str, Any]], bool], label: str, timeout: float) -> dict[str, Any]:
    """Wait for a Fabric probe event, polling at the benchmark resolution."""
    return wait_until(
        label,
        lambda: next((event for event in rust.events() if predicate(event)), None),
        timeout=timeout,
        interval=POLL_SECONDS,
    )


def rns_link_established(rns: RnsRsNode, link_id: str, timeout: float = 15.0) -> dict[str, Any]:
    return wait_until(
        f"rns-rs Link {link_id} established",
        lambda: next(
            (
                event
                for event in rns.get("/api/link_events")["link_events"]
                if event.get("link_id") == link_id and event.get("event_type") == "established"
            ),
            None,
        ),
        timeout=timeout,
        interval=POLL_SECONDS,
    )


def describe(error: BaseException) -> str:
    return f"{type(error).__name__}: {error}"


def delta(before: dict[str, dict[str, float]], after: dict[str, dict[str, float]]) -> dict[str, Any]:
    """CPU used between two readings and the peak RSS reached so far, per process."""
    return {
        name: {
            "cpu_seconds": after[name]["cpu_seconds"] - before[name]["cpu_seconds"],
            "peak_rss_bytes": int(after[name]["peak_rss_bytes"]),
        }
        for name in after
        if name in before
    }


def delivery_payload(direction: str, run: int, index: int, size: int) -> bytes:
    prefix = f"bench-{direction}-{run}-{index}-".encode("ascii")
    if len(prefix) > size:
        raise ValueError(f"delivery payload of {size} bytes cannot hold {prefix!r}")
    return prefix + b"." * (size - len(prefix))


def count_duplicates(observed: Counter[Any], sent: list[Any]) -> dict[Any, int]:
    """Extra receptions per sent delivery key; unknown keys are ignored."""
    return {key: max(observed.get(key, 0) - 1, 0) for key in sent}


class Pair:
    """One Fabric probe and one rns-rs node over loopback TCP, with fresh state."""

    def __init__(
        self,
        root: Path,
        repository_root: Path,
        peer_root: Path,
        control_binary: Path,
        label: str,
    ) -> None:
        self.root = root
        self.repository_root = repository_root
        self.peer_root = peer_root
        self.control_binary = control_binary
        self.label = label
        self.rns_port, self.rust_control, self.http_port, self.peer_control = (
            free_port() for _ in range(4)
        )
        self.fabric: ManagedProcess | None = None
        self.peer: ManagedProcess | None = None
        self.rust = RustProbe(self.rust_control)
        self.rns = RnsRsNode(self.http_port)
        self.control = RnsRsControl(self.peer_control, timeout=300)
        self.fabric_destination = ""
        self.rns_destination = ""
        self.restarts = 0

    def start_fabric(self) -> float:
        started = time.monotonic()
        self.fabric = ManagedProcess(
            f"Fabric benchmark probe ({self.label})",
            [
                str(self.repository_root / "target/release/independent-interop-node"),
                "--name",
                f"fabric-bench-{self.label}",
                "--identity-seed",
                f"fabric-bench-{self.label}",
                "--control",
                f"127.0.0.1:{self.rust_control}",
                "--listen",
                f"127.0.0.1:{self.rns_port}",
            ],
            self.repository_root,
            self.root / "logs" / f"fabric-{self.label}-{self.restarts}.log",
            {"RUST_LOG": "warn"},
        )
        status = wait_until("Fabric control", lambda: self.rust.call("status"), timeout=15, interval=POLL_SECONDS)
        elapsed = time.monotonic() - started
        self.fabric_destination = status["destination_hash"]
        return elapsed

    def start_peer(self) -> float:
        config_dir = self.root / "config" / self.label
        write_rns_rs_config(config_dir / "config", self.rns_port)
        started = time.monotonic()
        self.peer = ManagedProcess(
            f"rns-rs benchmark node ({self.label})",
            [
                str(self.control_binary),
                "http",
                "--disable-auth",
                "--host",
                "127.0.0.1",
                "--port",
                str(self.http_port),
                "--interop-control",
                f"127.0.0.1:{self.peer_control}",
                "--config",
                str(config_dir),
            ],
            self.peer_root,
            self.root / "logs" / f"rns-rs-{self.label}.log",
            {"RUST_LOG": "warn"},
        )
        wait_until("rns-rs control", lambda: self.control.call("health"), timeout=15, interval=POLL_SECONDS)
        wait_until("rns-rs HTTP", lambda: self.rns.get("/health"), timeout=15, interval=POLL_SECONDS)
        elapsed = time.monotonic() - started
        self.rns_destination = self.rns.post(
            "/api/destination",
            {
                "type": "single",
                "app_name": "interop",
                "aspects": ["probe"],
                "direction": "in",
                "proof_strategy": "all",
            },
        )["dest_hash"]
        return elapsed

    def kill_fabric(self) -> None:
        if self.fabric is None:
            return
        self.fabric.process.send_signal(signal.SIGKILL)
        self.fabric.process.wait(timeout=5)
        self.fabric.stop()
        self.restarts += 1

    def stats(self) -> dict[str, dict[str, float]]:
        processes = {"fabric": self.fabric, "rns_rs": self.peer}
        return {
            name: process_stats(process.process.pid)
            for name, process in processes.items()
            if process is not None and process.process.poll() is None
        }

    def close(self) -> None:
        try:
            self.rust.call("shutdown")
        except Exception:  # The process may already be gone; stop() below is authoritative.
            pass
        for process in (self.peer, self.fabric):
            if process is not None:
                process.stop()

    def __enter__(self) -> "Pair":
        return self

    def __exit__(self, *_exc: object) -> None:
        self.close()

    def has_path_to_fabric(self) -> bool:
        return any(
            row.get("hash") == self.fabric_destination
            for row in self.rns.get(f"/api/paths?dest_hash={self.fabric_destination}")["paths"]
        )

    def drain_fabric_data(self, observed: Counter[Any]) -> None:
        """Count decrypted payloads Fabric delivered to its destination."""
        for event in self.rust.events(clear=True):
            if event.get("type") == "data" and event.get("destination_hash") == self.fabric_destination:
                observed[base64.b64decode(event["data"])] += 1

    def drain_rns_data(self, observed: Counter[Any]) -> None:
        """Count packet hashes rns-rs delivered locally.

        rns-ctl records the raw (encrypted) packet, not the payload, so a
        delivery is keyed by the packet hash Fabric reported when sending.
        """
        for packet in self.rns.get("/api/packets?clear=true")["packets"]:
            if packet.get("dest_hash") == self.rns_destination:
                observed[packet["packet_hash"]] += 1

    def send_to_fabric(self, payload: bytes) -> bytes:
        self.rns.post("/api/send", {"dest_hash": self.fabric_destination, "data": b64(payload)})
        return payload

    def send_to_rns(self, payload: bytes) -> str:
        result = self.rust.call("send", {"destination_hash": self.rns_destination, "data": b64(payload)})
        if result["outcome"] != "SentDirect" or not result.get("packet_hash"):
            raise RuntimeError(f"Fabric send outcome {result['outcome']}")
        return str(result["packet_hash"])


def measure_cold(context: dict[str, Any], runs: int, emit: Sink) -> None:
    """Cold startup of both processes, then cold path discovery and Link setup."""
    for run in range(runs):
        with Pair(**context, label=f"cold-{run}") as pair:
            try:
                fabric_seconds = pair.start_fabric()
                emit(sample("fabric", "cold_startup", "independent-interop-node", run, fabric_seconds,
                            processes={"fabric": pair.stats()["fabric"]}))
            except Exception as error:  # Recorded as a failed sample; the run ends here.
                emit(sample("fabric", "cold_startup", "independent-interop-node", run, error=describe(error)))
                continue
            try:
                peer_seconds = pair.start_peer()
                emit(sample("rns_rs", "cold_startup", "rns-ctl-http", run, peer_seconds,
                            processes={"rns_rs": pair.stats()["rns_rs"]}))
            except Exception as error:
                emit(sample("rns_rs", "cold_startup", "rns-ctl-http", run, error=describe(error)))
                continue
            try:
                before = pair.stats()
                started = time.monotonic()
                pair.rns.post("/api/path/request", {"dest_hash": pair.fabric_destination})
                wait_until("cold path at rns-rs", pair.has_path_to_fabric, timeout=15, interval=POLL_SECONDS)
                elapsed = time.monotonic() - started
                emit(sample("rns_rs", "path_discovery", "rns_rs->fabric", run, elapsed,
                            processes=delta(before, pair.stats())))
            except Exception as error:
                emit(sample("rns_rs", "path_discovery", "rns_rs->fabric", run, error=describe(error)))
                continue
            try:
                before = pair.stats()
                started = time.monotonic()
                created = pair.rns.post("/api/link", {"dest_hash": pair.fabric_destination})
                rns_link_established(pair.rns, created["link_id"])
                wait_until(
                    "Fabric Link active",
                    lambda: any(
                        row["link_id"] == created["link_id"] and row["state"] == "activated"
                        for row in pair.rust.call("links")["links"]
                    ),
                    timeout=15,
                    interval=POLL_SECONDS,
                )
                elapsed = time.monotonic() - started
                emit(sample("rns_rs", "link_establishment", "rns_rs->fabric", run, elapsed,
                            processes=delta(before, pair.stats())))
            except Exception as error:
                emit(sample("rns_rs", "link_establishment", "rns_rs->fabric", run, error=describe(error)))


def establish_link(pair: Pair) -> str:
    pair.rns.post("/api/path/request", {"dest_hash": pair.fabric_destination})
    wait_until("benchmark path", pair.has_path_to_fabric, timeout=15)
    created = pair.rns.post("/api/link", {"dest_hash": pair.fabric_destination})
    rns_link_established(pair.rns, created["link_id"])
    wait_until(
        "benchmark Link",
        lambda: any(
            row["link_id"] == created["link_id"] and row["state"] == "activated"
            for row in pair.rust.call("links")["links"]
        ),
    )
    return str(created["link_id"])


def measure_throughput(context: dict[str, Any], runs: int, size: int, emit: Sink) -> None:
    with Pair(**context, label="throughput") as pair:
        pair.start_fabric()
        pair.start_peer()
        link_id = establish_link(pair)
        for run in range(runs):
            seed = 0x4C584D4600000000 + run
            mode = "rns_rs->fabric"
            try:
                prepared = pair.control.call("prepare_resource", {"size": size, "seed": seed})
                pair.rust.events(clear=True)
                before = pair.stats()
                started = time.monotonic()
                pair.control.call("send_prepared_resource", {"link_id": link_id, "key": prepared["key"]})
                rust_event(
                    pair.rust,
                    lambda row: row.get("type") == "resource"
                    and row.get("link_id") == link_id
                    and row.get("details", {}).get("state") == "complete"
                    and row.get("details", {}).get("sha256") == prepared["sha256"],
                    "rns-rs Resource at Fabric",
                    timeout=240,
                )
                elapsed = time.monotonic() - started
                emit(sample("rns_rs", "throughput", mode, run, elapsed,
                            processes=delta(before, pair.stats()),
                            details={"bytes": size, "mib_per_second": size / 1_048_576 / elapsed}))
            except Exception as error:
                emit(sample("rns_rs", "throughput", mode, run, error=describe(error)))
            mode = "fabric->rns_rs"
            try:
                prepared = pair.rust.call("prepare_resource", {"size": size, "seed": seed})
                pair.control.call("clear_resource_events")
                before = pair.stats()
                started = time.monotonic()
                pair.rust.call("send_prepared_resource", {"link_id": link_id, "key": prepared["key"]})
                received = wait_until(
                    "Fabric Resource at rns-rs",
                    lambda: pair.control.call("received_resource_digest", {"link_id": link_id}),
                    timeout=240,
                    interval=POLL_SECONDS,
                )
                elapsed = time.monotonic() - started
                if received != {"bytes": size, "sha256": prepared["sha256"]}:
                    raise AssertionError(f"received Resource mismatch: {received}")
                emit(sample("rns_rs", "throughput", mode, run, elapsed,
                            processes=delta(before, pair.stats()),
                            details={"bytes": size, "mib_per_second": size / 1_048_576 / elapsed}))
            except Exception as error:
                emit(sample("rns_rs", "throughput", mode, run, error=describe(error)))


def _deliveries(
    pair: Pair,
    mode: str,
    count: int,
    workload: dict[str, Any],
    send: Callable[[bytes], Any],
    drain: Callable[[Counter[Any]], None],
    emit: Sink,
) -> None:
    observed: Counter[Any] = Counter()
    sent: list[Any] = []
    outcomes: list[tuple[int, float | None, str | None]] = []
    timeout = float(workload["delivery_timeout_seconds"])
    before = pair.stats()
    for index in range(count):
        payload = delivery_payload(mode.replace(">", ""), 0, index, int(workload["delivery_payload_bytes"]))
        started = time.monotonic()
        key: Any = payload
        try:
            key = send(payload)
            deadline = started + timeout
            while observed[key] == 0:
                drain(observed)
                if observed[key]:
                    break
                if time.monotonic() > deadline:
                    raise TimeoutError(f"payload {index} not observed within {timeout:.0f} s")
                time.sleep(POLL_SECONDS)
            outcomes.append((index, time.monotonic() - started, None))
        except Exception as error:
            outcomes.append((index, None, describe(error)))
        sent.append(key)
    time.sleep(float(workload["duplicate_settle_seconds"]))
    drain(observed)
    duplicates = count_duplicates(observed, sent)
    for index, seconds, error in outcomes:
        emit(sample("rns_rs", "local_delivery", mode, index, seconds, error=error,
                    duplicates=duplicates[sent[index]]))
    emit(resources("rns_rs", "local_delivery", mode, delta(before, pair.stats())))


def measure_deliveries(context: dict[str, Any], count: int, workload: dict[str, Any], emit: Sink) -> None:
    with Pair(**context, label="deliveries") as pair:
        pair.start_fabric()
        pair.start_peer()
        exchange_announces(pair.rust, pair.rns, pair.fabric_destination, pair.rns_destination)
        ensure_rns_outbound(pair.rns, pair.fabric_destination)
        pair.rust.events(clear=True)
        pair.rns.get("/api/packets?clear=true")
        _deliveries(pair, "rns_rs->fabric", count, workload, pair.send_to_fabric, pair.drain_fabric_data, emit)
        _deliveries(pair, "fabric->rns_rs", count, workload, pair.send_to_rns, pair.drain_rns_data, emit)


def measure_recovery(context: dict[str, Any], runs: int, workload: dict[str, Any], emit: Sink) -> None:
    """Kill the Fabric responder, restart it with the same identity and port, time to first delivery."""
    timeout = 60.0
    with Pair(**context, label="recovery") as pair:
        pair.start_fabric()
        pair.start_peer()
        exchange_announces(pair.rust, pair.rns, pair.fabric_destination, pair.rns_destination)
        ensure_rns_outbound(pair.rns, pair.fabric_destination)
        for run in range(runs):
            try:
                pair.kill_fabric()
                started = time.monotonic()
                pair.start_fabric()
                observed: Counter[Any] = Counter()
                sent: list[bytes] = []
                refused: list[str] = []
                deadline = started + timeout
                next_send = 0.0
                while not any(observed[payload] for payload in sent):
                    now = time.monotonic()
                    if now > deadline:
                        raise TimeoutError(f"no packet delivered within {timeout:.0f} s of restart")
                    if now >= next_send:
                        payload = delivery_payload("recovery", run, len(sent), int(workload["delivery_payload_bytes"]))
                        sent.append(payload)
                        try:
                            pair.rns.post("/api/send", {"dest_hash": pair.fabric_destination, "data": b64(payload)})
                        except RuntimeError as error:
                            # rns-rs refuses sends while its interface reconnects; the
                            # refusal is part of the recovery evidence, not hidden.
                            refused.append(str(error))
                        next_send = now + 0.2
                    pair.drain_fabric_data(observed)
                    time.sleep(RECOVERY_POLL_SECONDS)
                elapsed = time.monotonic() - started
                emit(sample("rns_rs", "recovery", "fabric-restart", run, elapsed,
                            processes={"fabric": pair.stats()["fabric"]},
                            details={"probes_sent": len(sent), "probes_refused": len(refused),
                                     "first_refusal": refused[0] if refused else None}))
            except Exception as error:
                emit(sample("rns_rs", "recovery", "fabric-restart", run, error=describe(error)))
                if pair.fabric is None or pair.fabric.process.poll() is not None:
                    pair.start_fabric()
        emit(resources("rns_rs", "recovery", "fabric-restart", {"rns_rs": pair.stats()["rns_rs"]}))
