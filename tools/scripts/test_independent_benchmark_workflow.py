"""Guard the CI wiring of the cross-implementation benchmark (#826)."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github/workflows"


def job_block(text: str, job: str) -> str:
    jobs = text.split("\njobs:\n", 1)[1]
    return re.split(r"\n  [a-z][a-z0-9-]*:\n", "\n" + jobs.split(f"  {job}:\n", 1)[1])[0]


class BenchmarkWorkflowTests(unittest.TestCase):
    def test_pr_smoke_is_small_strict_and_retained(self) -> None:
        text = (WORKFLOWS / "independent-interop.yml").read_text(encoding="utf-8")
        step = text.split("- name: Cross-implementation benchmark smoke", 1)[1].split("\n      - ", 1)[0]
        self.assertIn("if: matrix.peer == 'rns-rs'", step)
        self.assertIn("--profile smoke", step)
        self.assertIn("--strict", step)
        self.assertIn("timeout-minutes:", step)
        self.assertNotIn("continue-on-error", step)
        self.assertIn("benchmark-smoke/summary.json", text)
        self.assertIn("-p 'test_independent_*.py'", text)

    def test_full_and_stability_runs_are_scheduled_and_never_on_pull_requests(self) -> None:
        text = (WORKFLOWS / "cross-implementation-benchmarks.yml").read_text(encoding="utf-8")
        trigger = text.split("\njobs:", 1)[0]
        self.assertNotIn("pull_request", trigger)
        self.assertIn("schedule:", trigger)
        self.assertIn("workflow_dispatch:", trigger)
        full = job_block(text, "full")
        self.assertIn("--profile full", full)
        self.assertIn("independent_benchmark_summary.py", full)
        stability = job_block(text, "stability")
        self.assertIn("--profile stability", stability)
        self.assertIn("self-hosted", stability, "GitHub-hosted jobs stop after 6 hours")
        minutes = int(re.search(r"timeout-minutes: (\d+)", stability).group(1))
        self.assertGreater(minutes, 24 * 60)
        for block in (full, stability):
            self.assertIn("actions/upload-artifact@v4", block)
            self.assertIn("raw.tar.gz", block)
            self.assertIn("if: always()", block)


if __name__ == "__main__":
    unittest.main()
