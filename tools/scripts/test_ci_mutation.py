"""Mutation evidence must be bounded, complete about its gaps, and never green by accident."""
import json
import os
from pathlib import Path
import re
import stat
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

import ci_mutation
from ci_mutation import Broken, baseline_tests, load_scope, markdown, run_target, shard_for

ROOT = Path(__file__).resolve().parents[2]
TARGET = {"package": "demo", "covers": "demo checks", "files": ["src/lib.rs"], "sample": 6,
          "budget_seconds": 20, "minimum_test_timeout": 20, "test_args": ["--lib"]}
# Stands in for `cargo mutants`: lists NAMES, then records RESULTS one at a time.
FAKE = """#!{python}
import json, os, pathlib, sys, time
plan = json.loads(os.environ["PLAN"])
args = sys.argv[1:]
names = plan["names"]
if "--shard" in args:
    index, count = map(int, args[args.index("--shard") + 1].split("/"))
    names = [name for i, name in enumerate(names) if i % count == index]
if "--list" in args:
    print(json.dumps([{{"name": name}} for name in names]))
    sys.exit(0)
out = pathlib.Path(args[args.index("--output") + 1]) / "mutants.out"
(out / "log").mkdir(parents=True)
(out / "log/baseline.log").write_text(plan["log"])
rows = [{{"scenario": "Baseline", "summary": plan["baseline"], "log_path": "log/baseline.log"}}]
def save():
    (out / "outcomes.json").write_text(json.dumps({{"outcomes": rows}}))
save()
for name, summary in zip(names, plan["results"]):
    if summary == "HANG":
        time.sleep(60)
    rows.append({{"scenario": {{"Mutant": {{"name": name}}}}, "summary": summary}})
    save()
sys.exit(plan["exit"])
"""
PASSED = "running 3 tests\ntest result: ok. 3 passed; 0 failed; 0 ignored\n"


class MutationTests(unittest.TestCase):
    def run_fake(self, results, *, names=6, exit_code=2, log=PASSED, baseline="Success", **target):
        with tempfile.TemporaryDirectory() as temp:
            tool = Path(temp) / "cargo"
            tool.write_text(FAKE.format(python=sys.executable))
            tool.chmod(tool.stat().st_mode | stat.S_IXUSR)
            plan = {"names": [f"m{i}" for i in range(names)], "results": results,
                    "log": log, "baseline": baseline, "exit": exit_code}
            env = {"PATH": f"{temp}{os.pathsep}{os.environ['PATH']}", "PLAN": json.dumps(plan)}
            with patch.dict(os.environ, env):
                return run_target(dict(TARGET, **target), 0, Path(temp) / "out", Path(temp))

    def test_every_result_is_reported_separately(self):
        report = self.run_fake(["CaughtMutant", "CaughtMutant", "MissedMutant", "Unviable", "Timeout", "CaughtMutant"])
        self.assertEqual(report["status"], "complete", report)
        self.assertEqual(report["counts"], {"killed": 3, "surviving": 1, "unviable": 1, "timed_out": 1,
                                            "skipped": 0, "not_executed": 0})
        self.assertEqual((report["surviving"], report["timed_out"]), (["m2"], ["m4"]))

    def test_timeouts_and_unviable_mutations_never_raise_the_score(self):
        report = self.run_fake(["CaughtMutant", "MissedMutant", "Timeout", "Timeout", "Unviable", "Unviable"])
        self.assertEqual((report["score"]["value"], report["score"]["denominator"]), (0.5, 2))
        self.assertIn("excluded", report["score"]["definition"])
        report = self.run_fake(["Timeout"] * 6, exit_code=3)
        self.assertIsNone(report["score"]["value"])

    def test_sample_size_and_unsampled_mutations_are_stated(self):
        report = self.run_fake(["CaughtMutant"] * 4, names=12, exit_code=0, sample=5)
        self.assertEqual((report["candidates"], report["sample_size"], report["sample"]), (12, 4, "1 of 3"))
        self.assertEqual(report["counts"]["skipped"], 8)
        self.assertIn("--shard 0/3", report["command"])

    def test_budget_stops_the_run_and_reports_what_did_not_execute(self):
        started = time.monotonic()
        report = self.run_fake(["CaughtMutant", "MissedMutant", "HANG"], budget_seconds=2)
        self.assertLess(time.monotonic() - started, 20)
        self.assertEqual(report["status"], "incomplete", report)
        self.assertEqual(report["not_executed"], ["m2", "m3", "m4", "m5"])
        self.assertEqual(report["counts"]["not_executed"], 4)

    def test_broken_or_empty_runs_are_never_evidence(self):
        cases = {
            "no mutation executed": dict(results=["HANG"], budget_seconds=2),
            "failing baseline": dict(results=[], baseline="Failure", exit_code=4),
            "failing baseline with a success exit": dict(results=[], baseline="Failure", exit_code=0),
            "zero tests": dict(results=["MissedMutant"] * 6, log="test result: ok. 0 passed; 0 failed\n"),
            "tool error": dict(results=["CaughtMutant"] * 6, exit_code=70),
            "missing results": dict(results=["CaughtMutant"] * 5, exit_code=0),
            "unknown outcome": dict(results=["Surprise"] * 6, exit_code=0),
            "empty scope": dict(results=[], names=0),
        }
        for name, case in cases.items():
            with self.subTest(name):
                report = self.run_fake(**case)
                self.assertEqual(report["status"], "broken", report)
                self.assertTrue(report["error"])
                self.assertNotIn("score", report)
                self.assertIn("Broken run", markdown({"targets": [report], "week": 0}))

    def test_survivors_are_advisory_and_broken_evidence_fails(self):
        passing = {"package": "demo", "status": "complete"}
        for status, expected in [("complete", 0), ("incomplete", 0), ("broken", 1)]:
            with self.subTest(status), tempfile.TemporaryDirectory() as temp, \
                    patch.object(ci_mutation, "environment", return_value={}), \
                    patch.object(ci_mutation, "self_test", return_value={}), \
                    patch.object(ci_mutation, "markdown", return_value=""), \
                    patch.object(ci_mutation, "run_target", return_value=dict(
                        passing, status=status, counts={"not_executed": 1})), \
                    patch("sys.argv", ["ci_mutation.py", "--output", temp]), patch("builtins.print"), \
                    patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""}):
                self.assertEqual(ci_mutation.main(), expected)
                self.assertTrue((Path(temp) / "report.json").is_file())

    def test_self_test_rejects_a_runner_that_misses_seeded_faults(self):
        good = {"status": "complete", "counts": {"killed": 2}, "surviving": ["x in weakly_tested"]}
        for change in [{"surviving": ["replace accepts_hops -> bool with true"]}, {"surviving": []},
                       {"counts": {"killed": 0}}, {"status": "incomplete"}]:
            with self.subTest(change), patch.object(ci_mutation, "run_target", return_value=dict(good, **change)):
                with self.assertRaises(Broken):
                    ci_mutation.self_test(Path("unused"))
        with patch.object(ci_mutation, "run_target", return_value=good):
            self.assertEqual(ci_mutation.self_test(Path("unused")), {"killed": 2})

    def test_weekly_samples_rotate_over_the_whole_scope(self):
        index_count = [shard_for(570, 120, week) for week in range(100, 105)]
        self.assertEqual({count for _, count in index_count}, {5})
        self.assertEqual({index for index, _ in index_count}, set(range(5)))
        self.assertEqual(shard_for(3, 120, 7), (0, 1))

    def test_only_passing_results_count_as_executed_tests(self):
        self.assertEqual(baseline_tests("test result: ok. 2 passed; 0 failed\ntest result: ok. 5 passed;"), 7)
        self.assertEqual(baseline_tests("test result: FAILED. 9 passed; 1 failed"), 0)

    def test_scope_paths_exist_and_budgets_fit_the_job(self):
        scope = load_scope()
        for target in scope["targets"]:
            for pattern in target["files"]:
                self.assertTrue(list(ROOT.glob(pattern)), pattern)
        workflow = (ROOT / ".github/workflows/mutation-testing.yml").read_text()
        job_minutes = int(re.search(r"^    timeout-minutes: (\d+)$", workflow, re.M).group(1))
        self.assertLessEqual(sum(target["budget_seconds"] for target in scope["targets"]), job_minutes * 60 - 300)
        self.assertIn(f"tool: cargo-mutants@{scope['cargo_mutants']}", workflow)

    def test_workflow_is_weekly_read_only_and_not_a_merge_check(self):
        workflow = (ROOT / ".github/workflows/mutation-testing.yml").read_text()
        triggers = workflow.split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertEqual(triggers.count("cron:"), 1)
        self.assertNotIn("pull_request", workflow)
        self.assertIn("permissions:\n  contents: read\n", workflow)
        required = json.loads((ROOT / ".github/branch-protection.json").read_text())
        for check in required["protection"]["required_status_checks"]["checks"]:
            self.assertNotIn("utation", check["context"])


if __name__ == "__main__":
    unittest.main()
