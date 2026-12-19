#!/usr/bin/env python3
"""Tests for restart rediscovery checks in the independent interop harness."""

from __future__ import annotations

import base64
import unittest
from typing import Any

from independent_interop_failures import rediscover_through_rns_rs

DESTINATION = "ddbcbfb90847a4d36ef2a14d06a22da9"


def announce(app_data: bytes, hops: int = 2) -> dict[str, Any]:
    return {
        "type": "announce",
        "destination_hash": DESTINATION,
        "app_data": base64.b64encode(app_data).decode("ascii"),
        "hops": hops,
    }


class FakeProbe:
    """Records control calls; announces become visible only when scripted."""

    def __init__(self) -> None:
        self.calls: list[tuple[str, dict[str, Any]]] = []
        self.pending: list[dict[str, Any]] = []
        self.on_call: dict[str, list[dict[str, Any]]] = {}

    def call(self, method: str, params: dict[str, Any] | None = None) -> dict[str, Any]:
        params = params or {}
        self.calls.append((method, params))
        self.pending.extend(self.on_call.get(method, []))
        return {}

    def events(self, clear: bool = False) -> list[dict[str, Any]]:
        snapshot = list(self.pending)
        if clear:
            self.pending.clear()
        return snapshot


class RediscoveryTests(unittest.TestCase):
    def test_fresh_announce_is_enough(self) -> None:
        sender, receiver = FakeProbe(), FakeProbe()
        sender_events = receiver.pending

        def deliver(method: str, params: dict[str, Any] | None = None) -> dict[str, Any]:
            sender_events.append(announce(b"fresh"))
            return {}

        sender.call = deliver  # type: ignore[method-assign]
        result = rediscover_through_rns_rs(
            sender, receiver, DESTINATION, b"fresh", "left", announce_window=0.3, timeout=0.6
        )
        self.assertEqual(result, {"hops": 2, "learned_via": "announce"})
        self.assertEqual(receiver.calls, [])

    def test_stale_retransmission_does_not_satisfy_the_check(self) -> None:
        # rns-rs retransmits an endpoint's pre-restart announce a few seconds
        # later. Its payload differs from the one under test, so the check
        # must fall back to a path request rather than pass on the old one.
        sender, receiver = FakeProbe(), FakeProbe()
        stale = announce(b"before-restart")

        def deliver_stale(method: str, params: dict[str, Any] | None = None) -> dict[str, Any]:
            receiver.pending.append(stale)
            return {}

        sender.call = deliver_stale  # type: ignore[method-assign]
        receiver.on_call["request_path"] = [announce(b"fresh")]
        result = rediscover_through_rns_rs(
            sender, receiver, DESTINATION, b"fresh", "left", announce_window=0.3, timeout=0.6
        )
        self.assertEqual(result, {"hops": 2, "learned_via": "path_request"})
        self.assertEqual(receiver.calls, [("request_path", {"destination_hash": DESTINATION})])

    def test_held_announce_recovers_through_path_request(self) -> None:
        # A restarted node's new interface can hold the announce under ingress
        # control; the path response is exempt and must complete the check.
        sender, receiver = FakeProbe(), FakeProbe()
        receiver.on_call["request_path"] = [announce(b"fresh")]
        result = rediscover_through_rns_rs(
            sender, receiver, DESTINATION, b"fresh", "left", announce_window=0.3, timeout=0.6
        )
        self.assertEqual(result["learned_via"], "path_request")

    def test_no_path_at_all_still_fails(self) -> None:
        sender, receiver = FakeProbe(), FakeProbe()
        with self.assertRaises(TimeoutError):
            rediscover_through_rns_rs(
                sender, receiver, DESTINATION, b"fresh", "left", announce_window=0.2, timeout=0.4
            )

    def test_one_hop_announce_is_not_a_path_through_rns_rs(self) -> None:
        sender, receiver = FakeProbe(), FakeProbe()
        receiver.on_call["request_path"] = [announce(b"fresh", hops=1)]
        with self.assertRaises(TimeoutError):
            rediscover_through_rns_rs(
                sender, receiver, DESTINATION, b"fresh", "left", announce_window=0.2, timeout=0.4
            )


if __name__ == "__main__":
    unittest.main()
