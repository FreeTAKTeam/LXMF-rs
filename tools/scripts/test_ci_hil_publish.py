"""The public HIL summary must be honest about freshness and must leak nothing private."""
import contextlib
from datetime import datetime, timedelta, timezone
import io
import json
from pathlib import Path
import re
import tempfile
import unittest

from hil_public_evidence import (
    FAIL,
    NO_EVIDENCE,
    PASS,
    RUNNER_UNAVAILABLE,
    SKIPPED,
    STALE,
    PublicationError,
    RunContext,
    assert_publishable,
    build_summary,
    collect_bundles,
    job_profiles,
    load_lab,
)
import hil_publish

ROOT = Path(__file__).resolve().parents[2]
NOW = datetime(2026, 12, 22, 12, 0, tzinfo=timezone.utc)
COMMIT = "a" * 40
OTHER_COMMIT = "b" * 40
IDENTITY = "0123456789abcdef0123456789abcdef"
LAB = load_lab(ROOT)
RNODE_CASES = ["rnode-two-peer-smoke", "packet-single-roundtrip", "rnode-link-recovery",
               "unplug-reconnect"]


def context(run_id=100, commit=COMMIT, level="nightly", ref=None):
    return RunContext(repository="FreeTAKTeam/LXMF-rs", run_id=run_id, level=level,
                      workflow=f"hil-{level}", commit_sha=commit, run_finished_at=NOW,
                      candidate_ref=ref)


def job(name, conclusion="success", runner="runner-1", status="completed", hours_ago=1):
    return {"name": name, "status": status, "conclusion": conclusion,
            "runner_name": runner, "runner_id": 7 if runner else 0,
            "completed_at": (NOW - timedelta(hours=hours_ago)).strftime("%Y-%m-%dT%H:%M:%SZ")}


class Evidence:
    def __init__(self, test):
        self.temp = tempfile.TemporaryDirectory()
        test.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)

    def run(self, profile, results, commit=COMMIT, hours_ago=1, reasons=None, artifact=None):
        path = self.root / (artifact or f"hil-nightly-{profile}-100")
        path.mkdir(parents=True, exist_ok=True)
        started = int((NOW - timedelta(hours=hours_ago)).timestamp())
        cases = [{"case_id": case, "profile_id": profile, "result": result,
                  "reason": (reasons or {}).get(case, "command exited with exit status: 1"),
                  "seed": 42, "attempts": 1, "duration_ms": 10,
                  "command": "<executor:HIL_RNODE_EXECUTOR>",
                  "artifacts": [f"/home/alice/lab/target/hil/runs/{case}-stdout.log"]}
                 for case, result in results.items()]
        (path / "result.json").write_text(json.dumps({
            "schema": "lxmf-rs-hil-result-v1", "run_id": "1-2", "commit_sha": commit,
            "rack_id": "primary", "level": "nightly", "started_at_unix_secs": started,
            "duration_ms": 60_000, "result": "PASS",
            "environment": {"host_os": "linux", "crate_version": "0.19.0", "seed": "42",
                            "HIL_API_TOKEN": "token=supersecretvalue"},
            "cases": cases}))
        (path / "firmware-manifest.json").write_text(json.dumps({"profiles": [{
            "profile_id": profile, "host": "linux", "identity_env": "HIL_HELTEC_ID",
            "identity": IDENTITY, "firmware": "1.82", "firmware_hash": "c" * 64}]}))
        (path / "runner.log").write_text(f"case=x reason=/dev/ttyUSB0 {IDENTITY}\n")
        return path

    def metrics(self, path, case, **overrides):
        metrics = {
            "schema": "lxmf-rs-hil-radio-metrics-v1",
            "messages": {"sent": 100, "delivered": 98, "duplicates": 1},
            "latency_ms": {"p50": 820.5, "p95": 1900, "max": 2400},
            "reconnect": {"attempts": 2, "succeeded": 2},
            "radio_profile": {"region": "US915", "frequency_hz": 915_000_000,
                              "bandwidth_hz": 125_000, "spreading_factor": 9,
                              "coding_rate": 5, "tx_power_dbm": 17},
            "firmware": {"version": "1.82", "sha256": "c" * 64},
            "device": {"model": "Heltec V3", "mcu": "ESP32-S3"},
            "location": {"lat": 43.8374, "lon": -66.1174},
            "api_key": "token=abc123",
            "host": "lab-runner-7.local",
        }
        metrics.update(overrides)
        (path / "radio-metrics").mkdir(exist_ok=True)
        (path / "radio-metrics" / f"{case}.json").write_text(json.dumps(metrics))


def summarize(test, evidence=None, jobs=(), previous=None, ctx=None, now=NOW):
    bundles, unreadable = collect_bundles(evidence.root, LAB) if evidence else ({}, 0)
    summary = build_summary(LAB, bundles, list(jobs), ctx or context(), now, 48, previous,
                            unreadable=unreadable)
    markdown = hil_publish.render_markdown(summary)
    return summary, markdown


def row(summary, profile):
    return next(r for r in summary["targets"] if r["profile_id"] == profile)


class PublishStateTests(unittest.TestCase):
    def test_physical_rnode_pair_pass_publishes_build_radio_metrics_and_reproduction(self):
        evidence = Evidence(self)
        path = evidence.run("heltec", {case: "PASS" for case in RNODE_CASES})
        evidence.metrics(path, "rnode-two-peer-smoke")
        summary, markdown = summarize(self, evidence, [job("Linux physical heltec")])
        heltec = row(summary, "heltec")
        attempt = heltec["last_attempt"]
        self.assertEqual(heltec["state"], PASS)
        self.assertEqual(heltec["evidence_class"], "physical")
        self.assertEqual(heltec["last_pass"], attempt)
        self.assertEqual(attempt["build"], {"commit_sha": COMMIT, "crate_version": "0.19.0"})
        self.assertEqual(attempt["firmware"], {"version": "1.82", "sha256": "c" * 64})
        self.assertEqual(attempt["radio_profile"]["spreading_factor"], 9)
        self.assertEqual(attempt["metrics"]["delivery_ratio"], 0.98)
        self.assertEqual(attempt["metrics"]["duplicates"], 1)
        self.assertEqual(attempt["metrics"]["latency_p95_ms"], 1900)
        self.assertEqual(attempt["reconnect"]["outcome"], PASS)
        self.assertEqual(attempt["reconnect"]["cases"], ["rnode-link-recovery", "unplug-reconnect"])
        self.assertIn("cargo xtask hil run --level nightly --profile heltec --seed 42",
                      attempt["reproduce"])
        self.assertIn("98/100 (98.00%)", markdown)
        self.assertIn("US915, 915.000 MHz, 125 kHz, SF9, CR 4/5, 17 dBm", markdown)
        # RNode pairs lead the physical section.
        physical = [r["profile_id"] for r in summary["targets"] if r["evidence_class"] == "physical"]
        self.assertEqual(physical[:2], ["heltec", "tbeam"])

    def test_classes_are_kept_separate(self):
        summary, markdown = summarize(self)
        classes = {r["profile_id"]: r["evidence_class"] for r in summary["targets"]}
        self.assertEqual(classes["virtual"], "simulated")
        self.assertEqual(classes["python-reference"], "simulated")
        self.assertEqual(classes["rnode-prepared"], "physical")
        self.assertIn("## Emulated devices\n\nNo target of this class", markdown)

    def test_missing_runner_is_runner_unavailable_not_pass_or_fail(self):
        for job_row in [job("Linux physical heltec", "cancelled", runner=None),
                        job("Linux physical heltec", None, runner=None, status="queued")]:
            with self.subTest(job=job_row["status"]):
                summary, markdown = summarize(self, jobs=[job_row])
                heltec = row(summary, "heltec")
                self.assertEqual(heltec["state"], RUNNER_UNAVAILABLE)
                self.assertIsNone(heltec.get("last_pass"))
                self.assertIn("**RUNNER_UNAVAILABLE**", markdown)

    def test_failed_case_is_fail_and_reason_text_stays_private(self):
        evidence = Evidence(self)
        evidence.run("heltec", {"rnode-two-peer-smoke": "PASS", "packet-single-roundtrip":
                                "FAIL_PROTOCOL"},
                     reasons={"packet-single-roundtrip": "peer lab-host-7 on /dev/ttyACM0"})
        summary, markdown = summarize(self, evidence, [job("Linux physical heltec", "failure")])
        heltec = row(summary, "heltec")
        self.assertEqual(heltec["state"], FAIL)
        self.assertEqual(heltec["last_attempt"]["failed_cases"], ["packet-single-roundtrip"])
        self.assertNotIn("lab-host-7", json.dumps(summary) + markdown)

    def test_job_without_evidence_is_never_a_pass(self):
        cases = [(job("Linux physical tbeam", "failure"), FAIL),
                 (job("Linux physical tbeam", "cancelled"), FAIL),
                 (job("Linux physical tbeam", "success"), NO_EVIDENCE),
                 (job("Linux physical tbeam", "skipped"), SKIPPED)]
        for job_row, expected in cases:
            with self.subTest(conclusion=job_row["conclusion"]):
                summary, _ = summarize(self, jobs=[job_row])
                self.assertEqual(row(summary, "tbeam")["state"], expected)

    def test_blocked_cases_are_skipped_with_public_prerequisite_codes(self):
        evidence = Evidence(self)
        reason = ("profile unavailable: identity:HIL_HELTEC_ID, "
                  "rf-confirmation:HIL_RF_ENCLOSURE_CONFIRMED=true")
        evidence.run("heltec", {case: "BLOCKED" for case in RNODE_CASES},
                     reasons={case: reason for case in RNODE_CASES})
        summary, _ = summarize(self, evidence, [job("Linux physical heltec", "failure")])
        heltec = row(summary, "heltec")
        self.assertEqual(heltec["state"], SKIPPED)
        self.assertEqual(heltec["last_attempt"]["blocked_reasons"],
                         ["identity:HIL_HELTEC_ID", "rf-confirmation:HIL_RF_ENCLOSURE_CONFIRMED=true"])
        self.assertEqual(heltec["last_attempt"]["reconnect"]["outcome"], "NOT_RUN")

    def test_stale_pass_cannot_appear_as_current_pass(self):
        evidence = Evidence(self)
        evidence.run("heltec", {case: "PASS" for case in RNODE_CASES}, hours_ago=49)
        summary, markdown = summarize(self, evidence, [job("Linux physical heltec", hours_ago=49)])
        heltec = row(summary, "heltec")
        self.assertEqual(heltec["state"], STALE)
        self.assertEqual(heltec["last_pass"]["outcome"], PASS)
        line = next(l for l in markdown.splitlines() if "(`heltec`)" in l and l.startswith("|"))
        self.assertIn("**STALE**", line)
        self.assertNotIn("**PASS**", line)

    def test_pass_built_from_another_commit_is_stale(self):
        evidence = Evidence(self)
        evidence.run("heltec", {case: "PASS" for case in RNODE_CASES}, commit=OTHER_COMMIT)
        summary, _ = summarize(self, evidence, [job("Linux physical heltec")])
        self.assertEqual(row(summary, "heltec")["state"], STALE)

    def test_history_keeps_last_pass_and_ages_out_carried_attempts(self):
        evidence = Evidence(self)
        evidence.run("heltec", {case: "PASS" for case in RNODE_CASES})
        first, _ = summarize(self, evidence, [job("Linux physical heltec")])
        failing = Evidence(self)
        failing.run("heltec", {"rnode-two-peer-smoke": "FAIL_DEVICE"})
        later = NOW + timedelta(hours=24)
        second, _ = summarize(self, failing, [job("Linux physical heltec", "failure")],
                              previous=json.loads(json.dumps(first)),
                              ctx=context(run_id=101), now=later)
        heltec = row(second, "heltec")
        self.assertEqual(heltec["state"], FAIL)
        self.assertEqual(heltec["last_pass"]["run_id"], 100)
        # A target this run did not schedule keeps its earlier attempt, which ages out.
        third, _ = summarize(self, jobs=[job("Virtual nightly matrix")],
                             previous=json.loads(json.dumps(first)),
                             ctx=context(run_id=102), now=NOW + timedelta(hours=60))
        self.assertEqual(row(third, "heltec")["state"], STALE)
        self.assertEqual(row(third, "heltec")["last_pass"]["run_id"], 100)
        # Without any recorded job outcome the run still counts as an attempt.
        fourth, _ = summarize(self, previous=json.loads(json.dumps(first)),
                              ctx=context(run_id=103), now=NOW + timedelta(hours=1))
        heltec = row(fourth, "heltec")
        self.assertEqual(heltec["state"], NO_EVIDENCE)
        self.assertEqual(heltec["state_detail"], "job outcome was not recorded for this run")
        self.assertEqual(heltec["last_pass"]["run_id"], 100)

    def test_unreadable_case_cannot_hide_a_failure(self):
        evidence = Evidence(self)
        path = evidence.run("heltec", {"rnode-two-peer-smoke": "PASS"})
        report = json.loads((path / "result.json").read_text())
        report["cases"].append({"profile_id": "heltec", "case_id": "x", "result": "MAYBE"})
        (path / "result.json").write_text(json.dumps(report))
        summary, _ = summarize(self, evidence, [job("Linux physical heltec")])
        self.assertEqual(row(summary, "heltec")["state"], FAIL)
        self.assertEqual(summary["unreadable_evidence_files"], 1)

    def test_release_summary_names_candidate_and_requires_candidate_commit(self):
        evidence = Evidence(self)
        evidence.run("heltec", {case: "PASS" for case in RNODE_CASES}, artifact="hil-release-heltec")
        ctx = context(level="release", ref="v0.20.0-rc.1")
        summary, markdown = summarize(self, evidence, [job("Release physical heltec")], ctx=ctx)
        self.assertEqual(row(summary, "heltec")["state"], PASS)
        self.assertEqual(summary["source_run"]["candidate_ref"], "v0.20.0-rc.1")
        self.assertIn("candidate `v0.20.0-rc.1`", markdown)
        stale, _ = summarize(self, evidence, [job("Release physical heltec")],
                             ctx=context(level="release", commit=OTHER_COMMIT, ref="v0.20.0-rc.1"))
        self.assertEqual(row(stale, "heltec")["state"], STALE)
        with self.assertRaises(PublicationError):
            summarize(self, ctx=context(level="release", ref="rc; curl x | sh"))


class RedactionTests(unittest.TestCase):
    def published_text(self, **metric_overrides):
        evidence = Evidence(self)
        path = evidence.run("rnode-prepared", {"rnode-two-peer-smoke": "PASS"},
                            reasons={"rnode-two-peer-smoke": f"ok {IDENTITY}"})
        evidence.metrics(path, "rnode-two-peer-smoke", **metric_overrides)
        (path / "rnode-report.json").write_text(json.dumps({
            "report_schema": "rnode_prepared_host_smoke.v1", "status": "pass",
            "captured_by_host": "lab-runner-7", "rnode_port": "/dev/serial/by-id/usb-RNode-if00",
            "rpc_addr": "192.168.40.12:4242", "run_dir": "/home/alice/target/rnode-hil/run.x",
            "endpoint": "tcp://10.0.0.5:7633", "firmware_version": "1.82", "platform": "ESP32",
            "mcu": "ESP32-S3", "frequency_hz": 915_000_000, "bandwidth_hz": 125_000,
            "spreading_factor": 9, "coding_rate": 5, "tx_power_dbm": 17}))
        summary, markdown = summarize(self, evidence, [job("Linux physical rnode-prepared")])
        self.assertEqual(row(summary, "rnode-prepared")["state"], PASS)
        return json.dumps(summary) + markdown

    def test_host_details_are_removed(self):
        text = self.published_text()
        for value in ["lab-runner-7", "/dev/", "192.168.40.12", "10.0.0.5", "/home/alice",
                      "runner-1", "4242", "usb-RNode"]:
            self.assertNotIn(value, text)

    def test_secrets_are_removed(self):
        text = self.published_text()
        for value in ["supersecretvalue", "HIL_API_TOKEN", "abc123", "api_key"]:
            self.assertNotIn(value, text)

    def test_private_identities_are_removed(self):
        text = self.published_text(device={"model": IDENTITY, "mcu": "ESP32-S3"})
        self.assertNotIn(IDENTITY, text)

    def test_coordinates_are_removed(self):
        text = self.published_text(device={"model": "43.8374, -66.1174", "mcu": "ESP32-S3"})
        for value in ["43.8374", "66.1174", "location"]:
            self.assertNotIn(value, text)

    def test_invalid_values_are_dropped_not_published(self):
        text = self.published_text(radio_profile={"region": "/dev/ttyUSB0",
                                                  "frequency_hz": "915 MHz near home"},
                                   messages={"sent": 1, "delivered": 5, "duplicates": -1})
        self.assertNotIn("ttyUSB0", text)
        self.assertNotIn("near home", text)
        self.assertNotIn("5/1", text)

    def test_leak_guard_rejects_each_private_category(self):
        samples = {
            "ipv4-address": "peer 192.168.1.20",
            "mac-address": "AA:BB:CC:DD:EE:FF",
            "serial-device": "port COM7",
            "home-directory": "/home/runner/work",
            "endpoint-url": "tcp://lab:4242",
            "identity-hash": f"destination {IDENTITY}",
            "coordinates": "43.83741, -66.11742",
            "credential": "password: hunter2",
        }
        for category, sample in samples.items():
            with self.subTest(category=category):
                with self.assertRaisesRegex(PublicationError, category):
                    assert_publishable(sample)
        assert_publishable(f"commit {COMMIT} firmware {'c' * 64} version 0.19.0 run 100")

    def test_previous_summary_is_reloaded_through_the_allowlist(self):
        summary, _ = summarize(self)
        tampered = json.loads(json.dumps(summary))
        target = row(tampered, "heltec")
        target["last_pass"] = {"outcome": "PASS", "run_id": 5,
                               "run_url": "https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/5",
                               "finished_at_utc": "2026-12-01T00:00:00Z",
                               "host": "lab-runner-7", "detail": "/dev/ttyUSB0 failed"}
        later, markdown = summarize(self, previous=tampered, ctx=context(run_id=101))
        kept = row(later, "heltec")["last_pass"]
        self.assertEqual(kept["run_id"], 5)
        self.assertNotIn("host", kept)
        self.assertNotIn("detail", kept)


class WorkflowAndCliTests(unittest.TestCase):
    def test_every_workflow_job_name_maps_to_lab_profiles(self):
        for profile in LAB.targets:
            if profile in {"virtual", "python-reference", "android"}:
                continue
            self.assertEqual(job_profiles(f"Linux physical {profile}", LAB.targets), [profile])
            self.assertEqual(job_profiles(f"Release physical {profile}", LAB.targets), [profile])
        expected = {
            "Virtual nightly matrix": ["virtual"],
            "Pinned Python nightly matrix": ["python-reference"],
            "Release virtual/reference evidence": ["virtual", "python-reference"],
            "Android physical": ["android"],
            "Release Android physical": ["android"],
            "Windows physical spp": ["spp"],
            "Release Windows physical windows": ["windows"],
            "Generate nightly support matrix": [],
        }
        for name, profiles in expected.items():
            self.assertEqual(job_profiles(name, LAB.targets), profiles)
        for workflow in ["hil-nightly.yml", "hil-release.yml"]:
            text = (ROOT / ".github/workflows" / workflow).read_text()
            for name in re.findall(r"^    name: (.+)$", text, re.MULTILINE):
                if "Generate" in name:
                    continue
                probe = name.replace("${{ matrix.profile }}", "heltec")
                self.assertTrue(job_profiles(probe, LAB.targets), name)

    def test_workflows_publish_after_existing_jobs_without_changing_the_rack(self):
        for workflow, level in [("hil-nightly.yml", "nightly"), ("hil-release.yml", "release")]:
            with self.subTest(workflow=workflow):
                text = (ROOT / ".github/workflows" / workflow).read_text()
                self.assertEqual(text.count("group: hil-rack-primary"), 1)
                self.assertIn("cancel-in-progress: false", text)
                report = text.split("\n  report:\n", 1)[1]
                self.assertIn("if: always()", report.split("steps:", 1)[0])
                self.assertIn("actions: read", report)
                self.assertNotIn("write", report.split("steps:", 1)[0])
                publish = report[report.index("hil_publish.py build"):]
                self.assertIn(f"--level {level}", publish)
                self.assertIn(f"name: hil-{level}-public-summary-${{{{ github.run_id }}}}", report)
                for step in report.split("      - ")[1:]:
                    if "hil_publish" in step or "public-summary" in step or "jobs.json" in step:
                        self.assertIn("if: always()", step)
                self.assertNotIn("flash", text.lower())
                self.assertNotIn("erase", text.lower())

    def test_cli_build_writes_json_and_markdown(self):
        evidence = Evidence(self)
        evidence.run("heltec", {case: "PASS" for case in RNODE_CASES})
        jobs = evidence.root / "jobs.json"
        jobs.write_text("\n".join(json.dumps(j) for j in [
            job("Linux physical heltec"), job("Linux physical tbeam", "cancelled", runner=None)]))
        output = evidence.root / "public"
        with contextlib.redirect_stdout(io.StringIO()):
            code = hil_publish.main([
                "build", "--evidence", str(evidence.root), "--jobs", str(jobs), "--run-id", "100",
                "--level", "nightly", "--workflow", "hil-nightly", "--commit", COMMIT,
                "--now", "2026-12-22T12:00:00Z", "--output-dir", str(output)])
        self.assertEqual(code, 0)
        summary = json.loads((output / hil_publish.JSON_NAME).read_text())
        self.assertEqual(row(summary, "heltec")["state"], PASS)
        self.assertEqual(row(summary, "tbeam")["state"], RUNNER_UNAVAILABLE)
        self.assertEqual((output / hil_publish.MARKDOWN_NAME).read_text(),
                         hil_publish.render_markdown(summary))

    def test_committed_page_is_generated_and_never_shows_a_stale_pass(self):
        summary = json.loads((ROOT / "docs/status" / hil_publish.JSON_NAME).read_text())
        self.assertEqual(summary["schema"], "lxmf-rs-hil-public-summary-v1")
        generated = datetime.fromisoformat(summary["generated_at_utc"].replace("Z", "+00:00"))
        for target in summary["targets"]:
            attempt = target.get("last_attempt")
            if target["state"] == PASS:
                finished = datetime.fromisoformat(
                    attempt["finished_at_utc"].replace("Z", "+00:00"))
                self.assertLessEqual(generated - finished,
                                     timedelta(hours=summary["freshness_hours"]))
        self.assertEqual((ROOT / "docs/status" / hil_publish.MARKDOWN_NAME).read_text(),
                         hil_publish.render_markdown(summary))
        assert_publishable(json.dumps(summary))
        readme = (ROOT / "README.md").read_text()
        self.assertIn("(docs/status/hardware-validation.md)", readme)


if __name__ == "__main__":
    unittest.main()
