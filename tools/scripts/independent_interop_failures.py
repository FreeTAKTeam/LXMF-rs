#!/usr/bin/env python3
"""Restart and failure-recovery scenarios for the independent interop harness."""

from __future__ import annotations

import os
import secrets
from contextlib import contextmanager
from pathlib import Path
from typing import Any, Iterator

from independent_interop_rns_rs import rust_event
from independent_interop_support import (
    Evidence,
    ManagedProcess,
    RnsRsNode,
    RustProbe,
    b64,
    free_port,
    sha256,
    wait_until,
)
from independent_interop_topology import (
    exchange_rust_endpoint_announces,
    packet_rust_via_rns_rs,
    rns_transport_ready,
    write_rns_transport_config,
)


RESTART_TOPOLOGY = "LXMF-rs — rns-rs — LXMF-rs restart topology"


def run_restart_scenarios(
    root: Path,
    repository_root: Path,
    peer_root: Path,
    peer_binary: Path,
    evidence: Evidence,
    level: str,
) -> None:
    del level
    with restart_topology(root, repository_root, peer_root, peer_binary) as topology:
        evidence.run(
            "restart topology initial path establishment",
            "bidirectional",
            topology.exchange_announces,
            topology=RESTART_TOPOLOGY,
        )
        initial = b"before-restart"
        evidence.run(
            "traffic before restart",
            "left -> right",
            lambda: packet_rust_via_rns_rs(
                topology.endpoint_a,
                topology.endpoint_c,
                topology.destination_c,
                initial,
            ),
            topology=RESTART_TOPOLOGY,
            expected_bytes=len(initial),
            content_hash=sha256(initial),
        )
        endpoint = evidence.run(
            "endpoint restart, rediscovery and identity continuity",
            "right endpoint",
            topology.restart_endpoint_c,
            topology=RESTART_TOPOLOGY,
        )
        if endpoint is not None:
            endpoint_payload = b"after-endpoint-restart"
            evidence.run(
                "traffic resumes after endpoint restart",
                "left -> right",
                lambda: packet_rust_via_rns_rs(
                    topology.endpoint_a,
                    topology.endpoint_c,
                    topology.destination_c,
                    endpoint_payload,
                ),
                topology=RESTART_TOPOLOGY,
                expected_bytes=len(endpoint_payload),
                content_hash=sha256(endpoint_payload),
            )
        intermediary = evidence.run(
            "intermediate transport restart and rediscovery",
            "rns-rs intermediary",
            topology.restart_intermediary,
            topology=RESTART_TOPOLOGY,
        )
        if intermediary is not None:
            for direction, sender, receiver, destination, payload in (
                (
                    "left -> right",
                    topology.endpoint_a,
                    topology.endpoint_c,
                    topology.destination_c,
                    b"after-middle-restart-a-c",
                ),
                (
                    "right -> left",
                    topology.endpoint_c,
                    topology.endpoint_a,
                    topology.destination_a,
                    b"after-middle-restart-c-a",
                ),
            ):
                evidence.run(
                    "traffic resumes after intermediate restart",
                    direction,
                    lambda s=sender, r=receiver, d=destination, p=payload: (
                        packet_rust_via_rns_rs(s, r, d, p)
                    ),
                    topology=RESTART_TOPOLOGY,
                    expected_bytes=len(payload),
                    content_hash=sha256(payload),
                )


class RestartTopology:
    def __init__(
        self,
        root: Path,
        repository_root: Path,
        peer_root: Path,
        peer_binary: Path,
        port_ab: int,
        port_bc: int,
        control_a: int,
        control_b: int,
        control_c: int,
    ) -> None:
        self.root = root
        self.repository_root = repository_root
        self.peer_root = peer_root
        self.peer_binary = peer_binary
        self.port_ab = port_ab
        self.port_bc = port_bc
        self.control_a = control_a
        self.control_b = control_b
        self.control_c = control_c
        self.config = root / "config/restart-rns-rs"
        self.logs = root / "logs"
        self.process_a: ManagedProcess | None = None
        self.process_b: ManagedProcess | None = None
        self.process_c: ManagedProcess | None = None
        self.endpoint_a = RustProbe(control_a)
        self.endpoint_c = RustProbe(control_c)
        self.destination_a = ""
        self.destination_c = ""

    def rust_command(self, side: str) -> list[str]:
        control = self.control_a if side == "a" else self.control_c
        port = self.port_ab if side == "a" else self.port_bc
        return [
            str(self.repository_root / "target/release/independent-interop-node"),
            "--name",
            f"lxmf-rs-restart-{side}",
            "--identity-seed",
            f"lxmf-rs-independent-restart-{side}",
            "--control",
            f"127.0.0.1:{control}",
            "--listen",
            f"127.0.0.1:{port}",
        ]

    def start_endpoint(self, side: str, phase: str) -> ManagedProcess:
        process = ManagedProcess(
            f"LXMF-rs restart endpoint {side.upper()} ({phase})",
            self.rust_command(side),
            self.repository_root,
            self.logs / f"restart-lxmf-rs-{side}-{phase}.log",
            {"RUST_LOG": os.environ.get("LXMF_INTEROP_RUST_LOG", "info")},
        )
        control = self.control_a if side == "a" else self.control_c
        wait_until(
            f"restart endpoint {side} control",
            lambda: RustProbe(control).call("status"),
            timeout=15,
        )
        return process

    def start_intermediary(self, phase: str) -> ManagedProcess:
        process = ManagedProcess(
            f"rns-rs restart intermediary ({phase})",
            [
                str(self.peer_binary),
                "http",
                "--disable-auth",
                "--host",
                "127.0.0.1",
                "--port",
                str(self.control_b),
                "--config",
                str(self.config),
            ],
            self.peer_root,
            self.logs / f"restart-rns-rs-middle-{phase}.log",
            {"RUST_LOG": os.environ.get("LXMF_INTEROP_PEER_LOG", "info")},
        )
        middle = RnsRsNode(self.control_b)
        wait_until(
            "restarted rns-rs intermediary",
            lambda: rns_transport_ready(middle),
            timeout=30,
        )
        return process

    def exchange_announces(self) -> dict[str, Any]:
        return exchange_rust_endpoint_announces(
            self.endpoint_a,
            self.endpoint_c,
            self.destination_a,
            self.destination_c,
        )

    def restart_endpoint_c(self) -> dict[str, Any]:
        before = self.destination_c
        try:
            self.endpoint_c.call("shutdown")
        except Exception:
            pass
        if self.process_c is not None:
            self.process_c.stop()
        middle = RnsRsNode(self.control_b)
        wait_until(
            "rns-rs intermediary to drop the stopped endpoint",
            lambda: None if rns_transport_ready(middle) else True,
            timeout=15,
        )
        self.process_c = self.start_endpoint("c", "after-endpoint-restart")
        # rns-rs redials a lost TCP peer every 5 s. Announcing before it has
        # redialled loses the announce (or the rebroadcast toward C), so wait
        # for the intermediary to see both endpoints again.
        wait_until(
            "rns-rs intermediary to reconnect to the restarted endpoint",
            lambda: rns_transport_ready(middle),
            timeout=30,
        )
        self.endpoint_c = RustProbe(self.control_c)
        status = self.endpoint_c.call("status")
        self.destination_c = status["destination_hash"]
        if self.destination_c != before:
            raise AssertionError(
                f"endpoint destination changed across restart: {before} -> {self.destination_c}"
            )
        self.endpoint_a.call("expire_path", {"destination_hash": self.destination_c})
        rediscovery = self.rediscover_endpoints()
        return {
            "destination_before": before,
            "destination_after": self.destination_c,
            **rediscovery,
        }

    def restart_intermediary(self) -> dict[str, Any]:
        if self.process_b is not None:
            self.process_b.stop()
        self.process_b = self.start_intermediary("after-restart")
        for endpoint, destination in (
            (self.endpoint_a, self.destination_c),
            (self.endpoint_c, self.destination_a),
        ):
            endpoint.call("expire_path", {"destination_hash": destination})
        return {"rediscovered": self.rediscover_endpoints()}

    def rediscover_endpoints(self) -> dict[str, Any]:
        nonce = secrets.token_hex(4).encode("ascii")
        right = rediscover_through_rns_rs(
            self.endpoint_c,
            self.endpoint_a,
            self.destination_c,
            b"rust-c-rediscovery:" + nonce,
            "right endpoint announce through rns-rs",
        )
        left = rediscover_through_rns_rs(
            self.endpoint_a,
            self.endpoint_c,
            self.destination_a,
            b"rust-a-rediscovery:" + nonce,
            "left endpoint announce through rns-rs",
        )
        for label, endpoint, destination in (
            ("left", self.endpoint_a, self.destination_c),
            ("right", self.endpoint_c, self.destination_a),
        ):
            path = endpoint.call("has_path", {"destination_hash": destination})
            if path.get("hops") != 2:
                raise AssertionError(f"{label} endpoint has no 2-hop path after restart: {path!r}")
        return {
            "left_hops": right["hops"],
            "right_hops": left["hops"],
            "left_learned_via": right["learned_via"],
            "right_learned_via": left["learned_via"],
        }

    def stop(self) -> None:
        for control in (self.control_a, self.control_c):
            try:
                RustProbe(control).call("shutdown")
            except Exception:
                pass
        for process in (self.process_b, self.process_c, self.process_a):
            if process is not None:
                process.stop()


def rediscover_through_rns_rs(
    sender: RustProbe,
    receiver: RustProbe,
    sender_destination: str,
    app_data: bytes,
    label: str,
    *,
    announce_window: float = 5.0,
    timeout: float = 30.0,
) -> dict[str, Any]:
    """Prove that `receiver` learns a fresh 2-hop path to `sender` via rns-rs.

    After a restart the rns-rs intermediary redials, and the interface the
    receiving node spawns for that connection is new. Its first announces can
    arrive within a millisecond of each other, which trips announce ingress
    control: an announce for a destination the receiver does not know is held
    for several minutes. A restarted node recovers its paths with a path
    request, and path responses are not held, so fall back to one. The
    payload is unique per call, so an announce rns-rs retransmits from before
    the restart cannot satisfy the check.
    """

    receiver.events(clear=True)
    encoded = b64(app_data)

    def fresh_announce(event: dict[str, Any]) -> bool:
        return (
            event.get("type") == "announce"
            and event.get("destination_hash") == sender_destination
            and event.get("app_data") == encoded
            and event.get("hops") == 2
        )

    sender.call("announce", {"app_data": encoded})
    try:
        event = rust_event(receiver, fresh_announce, label, timeout=announce_window)
        return {"hops": event["hops"], "learned_via": "announce"}
    except TimeoutError:
        pass
    receiver.call("request_path", {"destination_hash": sender_destination})
    event = rust_event(
        receiver,
        fresh_announce,
        f"{label} (after path request)",
        timeout=timeout - announce_window,
    )
    return {"hops": event["hops"], "learned_via": "path_request"}


@contextmanager
def restart_topology(
    root: Path,
    repository_root: Path,
    peer_root: Path,
    peer_binary: Path,
) -> Iterator[RestartTopology]:
    topology = RestartTopology(
        root,
        repository_root,
        peer_root,
        peer_binary,
        free_port(),
        free_port(),
        free_port(),
        free_port(),
        free_port(),
    )
    write_rns_transport_config(
        topology.config / "config", topology.port_ab, topology.port_bc
    )
    try:
        topology.process_a = topology.start_endpoint("a", "initial")
        topology.process_c = topology.start_endpoint("c", "initial")
        topology.destination_a = topology.endpoint_a.call("status")["destination_hash"]
        topology.destination_c = topology.endpoint_c.call("status")["destination_hash"]
        topology.process_b = topology.start_intermediary("initial")
        yield topology
    finally:
        topology.stop()
