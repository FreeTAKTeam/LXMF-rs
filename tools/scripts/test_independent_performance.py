#!/usr/bin/env python3
"""Unit tests for independent performance aggregation and public cells."""

from __future__ import annotations

import unittest
from unittest import mock

from independent_performance import (
    aggregate_resources,
    await_rust_resource,
    median_call_seconds,
    public_cells,
)


class IndependentPerformanceTests(unittest.TestCase):
    def test_resource_aggregate_keeps_exact_hash_cpu_rss_and_samples(self) -> None:
        rows = [
            {
                "seconds": value,
                "bytes": 1_048_576,
                "sha256": "ab" * 32,
                "cpu_seconds": 0.05,
                "peer_cpu_seconds": 0.04,
                "peak_rss_bytes": 20 * 1_048_576,
                "peer_peak_rss_bytes": 18 * 1_048_576,
            }
            for value in (0.2, 0.21, 0.19)
        ]

        result = aggregate_resources(rows, 1_048_576)

        self.assertEqual(result["sample_count"], 3)
        self.assertEqual(result["sha256"], "ab" * 32)
        self.assertAlmostEqual(result["throughput_mib_per_second"], 5.0)
        self.assertAlmostEqual(result["cpu_ms_per_mib"], 50.0)
        self.assertAlmostEqual(result["peak_rss_mib"], 20.0)

    def test_median_call_ignores_one_descheduled_lookup(self) -> None:
        calls = mock.Mock()
        # Start and end of each call: 1 s, 1 s, 50 s, 1 s, 1 s.
        clock = [0, 1, 1, 2, 2, 52, 52, 53, 53, 54]

        with mock.patch("independent_performance.time.monotonic", side_effect=clock):
            seconds = median_call_seconds(calls, 5)

        self.assertEqual(seconds, 1)
        self.assertEqual(calls.call_count, 5)

    def test_failed_receive_reports_its_reason_without_waiting_for_the_timeout(self) -> None:
        def event(link_id: str, **details: object) -> dict[str, object]:
            return {"type": "resource", "link_id": link_id, "details": details}

        failure = {
            "state": "inbound_failed",
            "reason": "retry_limit_exhausted",
            "received_bytes": 0,
            "total_bytes": 1_048_576,
        }
        rust = mock.Mock()
        rust.events.return_value = [event("other", **failure), event("link", **failure)]
        with self.assertRaisesRegex(RuntimeError, "retry_limit_exhausted after 0 of 1048576"):
            await_rust_resource(rust, "link", 4, "ab", timeout=1)

        complete = event("link", state="complete", bytes=4, sha256="ab")
        rust.events.return_value = [event("other", **failure), complete]
        self.assertEqual(await_rust_resource(rust, "link", 4, "ab", timeout=1), complete)

    def test_public_cells_do_not_invent_isolated_peer_microbenchmarks(self) -> None:
        timing = {
            "sample_count": 3,
            "p50_seconds": 0.1,
            "p95_seconds": 0.2,
            "p99_seconds": 0.2,
            "samples_seconds": [0.1, 0.1, 0.2],
            "p50_relative_mad": 0.0,
            "variation_class": "normal",
        }
        report = {
            "path_convergence": {"cold": timing, "warm": timing},
            "link_setup": timing,
            "resources": {},
            "active_links_1000": {"status": "not_supported", "reason": "bounded peer limit"},
        }

        cells = public_cells(report)

        self.assertEqual(cells["packet_encode"]["rns_rs"]["status"], "not_supported")
        self.assertEqual(cells["active_links_1000"]["rns_rs"]["status"], "not_supported")


if __name__ == "__main__":
    unittest.main()
