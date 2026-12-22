"""Tests for cross-implementation benchmark summaries and harness helpers (#826)."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path

import independent_benchmark_rns_rs as rns_rs
import independent_benchmark_stability as stability
import independent_benchmark_stamps as stamps
import independent_benchmarks as runner
from independent_benchmark_summary import percentile, read_raw, render_markdown, summarize

MANIFEST = {
    "operations": [
        {"id": "local_delivery", "layer": "rns"},
        {"id": "stamp_generation", "layer": "lxmf"},
    ],
    "cells": [
        {"implementation": "peer", "operation": "local_delivery", "mode": "a->b", "status": "supported", "runner": "rns_rs_pair"},
        {"implementation": "peer", "operation": "local_delivery", "mode": "b->a", "status": "supported", "runner": "rns_rs_pair"},
        {"implementation": "peer", "operation": "stamp_generation", "mode": "cost-8", "status": "unsupported", "reason": "no LXMF"},
        {"implementation": "other", "operation": "local_delivery", "mode": "o->b", "status": "pending", "reason": "no adapter"},
    ],
}


def delivery(run: int, seconds: float | None, duplicates: int = 0, error: str | None = None) -> dict:
    return rns_rs.sample("peer", "local_delivery", "a->b", run, seconds, error=error, duplicates=duplicates)


class SummaryTests(unittest.TestCase):
    def test_percentile_is_nearest_rank(self) -> None:
        values = [float(value) for value in range(1, 101)]
        self.assertEqual(percentile(values, 0.95), 95.0)
        self.assertEqual(percentile([3.0], 0.95), 3.0)

    def test_cell_counts_failures_duplicates_and_resources(self) -> None:
        raw = [delivery(index, 0.001 * (index + 1)) for index in range(19)]
        raw.append(delivery(19, None, error="TimeoutError: payload 19 not observed"))
        raw[3]["duplicates"] = 2
        raw.append(rns_rs.resources("peer", "local_delivery", "a->b", {
            "fabric": {"cpu_seconds": 1.5, "peak_rss_bytes": 10},
            "peer": {"cpu_seconds": 0.5, "peak_rss_bytes": 20},
        }))
        raw.append(rns_rs.resources("peer", "local_delivery", "a->b", {
            "fabric": {"cpu_seconds": 0.5, "peak_rss_bytes": 30},
        }))
        summary = summarize(raw, MANIFEST, {"profile": "smoke"})
        row = next(row for row in summary["cells"] if row["mode"] == "a->b")
        self.assertEqual(row["sample_size"], 20)
        self.assertEqual(row["successes"], 19)
        self.assertEqual(row["failures"], 1)
        self.assertEqual(row["duplicates"], 2)
        self.assertAlmostEqual(row["p50_seconds"], 0.010)
        self.assertAlmostEqual(row["p95_seconds"], 0.018)
        self.assertEqual(row["processes"]["fabric"], {"cpu_seconds": 2.0, "peak_rss_bytes": 30})
        self.assertEqual(row["failure_reasons"], ["TimeoutError: payload 19 not observed"])
        self.assertEqual(summary["totals"]["cells_with_duplicates"], 1)

    def test_declared_but_unmeasured_cells_keep_their_status(self) -> None:
        summary = summarize([delivery(0, 0.1)], MANIFEST, {})
        rows = {(row["implementation"], row["mode"]): row for row in summary["cells"]}
        self.assertEqual(rows[("peer", "b->a")]["status"], "not_run")
        self.assertEqual(rows[("peer", "cost-8")]["status"], "unsupported")
        self.assertEqual(rows[("peer", "cost-8")]["reason"], "no LXMF")
        self.assertEqual(rows[("other", "o->b")]["status"], "pending")
        self.assertEqual(rows[("peer", "cost-8")]["layer"], "lxmf")

    def test_undeclared_cells_are_rejected(self) -> None:
        raw = [rns_rs.sample("ghost", "local_delivery", "a->b", 0, 0.1)]
        with self.assertRaisesRegex(ValueError, "does not declare"):
            summarize(raw, MANIFEST, {})

    def test_summary_has_no_cross_implementation_ranking(self) -> None:
        raw = [delivery(0, 0.1), rns_rs.sample("peer", "local_delivery", "b->a", 0, 0.2)]
        summary = summarize(raw, MANIFEST, {"profile": "smoke", "host": {"fabric_revision": "abc"}})
        keys = set()
        pending = [summary]
        while pending:
            value = pending.pop()
            if isinstance(value, dict):
                keys.update(token for key in value for token in key.lower().split("_"))
                pending.extend(value.values())
            elif isinstance(value, list):
                pending.extend(value)
        for word in ("rank", "ratio", "speedup", "faster", "winner", "relative"):
            self.assertNotIn(word, keys)
        header = next(line for line in render_markdown(summary).splitlines() if line.startswith("| Operation"))
        self.assertNotRegex(header.lower(), r"\b(rank|ratio|speedup|vs)\b|/")
        self.assertIn("| local_delivery | peer | a->b | 1 | 0 | 0 |", render_markdown(summary))
        self.assertIn("UNSUPPORTED", render_markdown(summary))

    def test_raw_records_are_validated(self) -> None:
        cases = [
            ({"implementation": "peer", "operation": "x", "mode": "m", "run": 0, "ok": True}, "without seconds"),
            ({"implementation": "peer", "operation": "x", "mode": "m", "run": 0, "ok": False}, "without error"),
            ({"implementation": "peer", "operation": "x", "mode": "m", "run": 0, "ok": True, "seconds": 1, "duplicates": -1}, "non-negative"),
            ({"record": "resources", "implementation": "peer", "operation": "x", "mode": "m"}, "without processes"),
            ({"operation": "x", "mode": "m"}, "missing implementation"),
        ]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "raw.jsonl"
            for record, message in cases:
                path.write_text(json.dumps(record) + "\n", encoding="utf-8")
                with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                    read_raw(path)


class HarnessHelperTests(unittest.TestCase):
    def test_delivery_payload_is_unique_and_exact_size(self) -> None:
        first = rns_rs.delivery_payload("rns_rs-fabric", 0, 1, 64)
        second = rns_rs.delivery_payload("rns_rs-fabric", 0, 2, 64)
        self.assertEqual(len(first), 64)
        self.assertNotEqual(first, second)
        with self.assertRaises(ValueError):
            rns_rs.delivery_payload("direction", 0, 1, 8)

    def test_duplicates_count_extra_receptions_of_sent_payloads_only(self) -> None:
        observed = Counter({b"a": 1, b"b": 3, b"stray": 4})
        self.assertEqual(rns_rs.count_duplicates(observed, [b"a", b"b", b"c"]), {b"a": 0, b"b": 2, b"c": 0})

    def test_resource_delta_uses_cpu_difference_and_latest_peak(self) -> None:
        before = {"fabric": {"cpu_seconds": 1.0, "peak_rss_bytes": 100.0}}
        after = {"fabric": {"cpu_seconds": 1.25, "peak_rss_bytes": 150.0}, "gone": {"cpu_seconds": 1.0, "peak_rss_bytes": 1.0}}
        self.assertEqual(rns_rs.delta(before, after), {"fabric": {"cpu_seconds": 0.25, "peak_rss_bytes": 150}})

    def test_stability_slope_and_warmup(self) -> None:
        self.assertAlmostEqual(stability.slope_per_hour([(0.0, 10.0), (3600.0, 12.0), (7200.0, 14.0)]), 2.0)
        self.assertIsNone(stability.slope_per_hour([(0.0, 1.0)]))
        series = [
            {"elapsed_seconds": float(t), "processes": {"fabric": {"rss_bytes": (100 + t) * 1_048_576}}}
            for t in (0, 10, 20, 30)
        ]
        trend = stability.trend(series, warmup_seconds=15)
        self.assertEqual(trend["fabric"]["samples_after_warmup"], 2)
        self.assertAlmostEqual(trend["fabric"]["rss_slope_mib_per_hour"], 3600.0)
        self.assertEqual(trend["rns_rs"]["samples_after_warmup"], 0)

    def test_stamp_message_ids_are_fixed_per_run(self) -> None:
        self.assertEqual(stamps.message_id(0), stamps.message_id(0))
        self.assertNotEqual(stamps.message_id(0), stamps.message_id(1))
        self.assertEqual(len(bytes.fromhex(stamps.message_id(29))), 32)

    def test_child_accounting_and_failures(self) -> None:
        result, accounting = stamps.run_child(
            [sys.executable, "-c", "import json; print('noise'); print(json.dumps({'seconds': 0.5}))"], None, 30
        )
        self.assertEqual(result, {"seconds": 0.5})
        self.assertNotIn("peak_rss_bytes", accounting, "wait4 maxrss is not the child's own peak")
        self.assertGreaterEqual(accounting["cpu_seconds"], 0.0)
        _, accounting = stamps.run_child(
            [sys.executable, "-c", "import json; print(json.dumps({'seconds': 0.1, 'peak_rss_bytes': 4096}))"], None, 30
        )
        self.assertEqual(accounting["peak_rss_bytes"], 4096)
        with self.assertRaisesRegex(RuntimeError, "exit 3"):
            stamps.run_child([sys.executable, "-c", "raise SystemExit(3)"], None, 30)
        with self.assertRaises(TimeoutError):
            stamps.run_child([sys.executable, "-c", "import time; time.sleep(5)"], None, 0.2)

    def test_strict_mode_reports_failed_and_missing_cells(self) -> None:
        summary = summarize([delivery(0, None, error="TimeoutError: lost")], MANIFEST, {})
        expected = runner.selected_cells(MANIFEST, ("rns_rs_pair",))
        self.assertEqual(expected, [("peer", "local_delivery", "a->b"), ("peer", "local_delivery", "b->a")])
        problems = runner.strict_problems(summary, expected)
        self.assertEqual(len(problems), 2)
        self.assertIn("failed samples", problems[0])
        self.assertIn("did not run", problems[1])

    def test_smoke_and_full_profiles_select_the_same_runners(self) -> None:
        self.assertEqual(runner.PROFILE_RUNNERS["smoke"], runner.PROFILE_RUNNERS["full"])
        self.assertNotIn("stability", runner.PROFILE_RUNNERS["full"])


if __name__ == "__main__":
    unittest.main()
