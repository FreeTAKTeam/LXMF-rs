import hashlib
import io
import json
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import fabric_release_qualification as qualification
from python_compat_harness import SMOKE_SCRIPT_CASES


def write_archive(path: Path, members: dict[str, bytes]) -> None:
    with tarfile.open(path, "w:gz") as bundle:
        for name, data in members.items():
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mode = 0o755
            bundle.addfile(info, io.BytesIO(data))


def verify(root: Path, archive: Path, sums: str) -> tuple[int, dict]:
    (root / "SHA256SUMS.txt").write_text(sums, encoding="utf-8")
    output = root / "provenance.json"
    code = qualification.main([
        "verify-artifact", "--archive", str(archive), "--sums", str(root / "SHA256SUMS.txt"),
        "--extract-to", str(root / "candidate"), "--output", str(output),
        "--origin", "release", "--release-tag", "v0.0.0",
    ])
    return code, json.loads(output.read_text(encoding="utf-8"))


class ScenarioCatalogueTests(unittest.TestCase):
    def test_every_runnable_scenario_dispatches_to_the_smoke_script(self) -> None:
        self.assertEqual(set(qualification.runnable_ids()) - SMOKE_SCRIPT_CASES, set())

    def test_issue_behaviours_are_each_covered_by_a_runnable_scenario(self) -> None:
        covered = {key for scenario in qualification.DAEMON_SCENARIOS for key in scenario["covers"]}
        self.assertEqual(covered, set(qualification.REQUIREMENTS))

    def test_workflows_pin_the_same_reference_revisions(self) -> None:
        workflows = Path(__file__).resolve().parents[2] / ".github" / "workflows"
        for name in ("fabric-release-qualification.yml", "verify.yml"):
            text = (workflows / name).read_text(encoding="utf-8")
            with self.subTest(workflow=name):
                self.assertIn(f"PYTHON_RETICULUM_STAMPS_REF: "
                              f"{qualification.RETICULUM_REFERENCE['revision']}", text)
                self.assertIn(f"PYTHON_LXMF_STAMPS_REF: {qualification.LXMF_REFERENCE['revision']}",
                              text)

    def test_both_directions_of_each_delivery_method_run(self) -> None:
        ids = set(qualification.runnable_ids())
        for method in ("direct", "opportunistic", "propagated"):
            self.assertIn(f"{method}_rust_to_python", ids)
            self.assertIn(f"{method}_python_to_rust", ids)


class VerifyArtifactTests(unittest.TestCase):
    def test_listed_digest_is_accepted_and_binaries_extracted(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            archive = root / "fabric_0.0.0_linux-x86_64.tar.gz"
            write_archive(archive, {"bin/lxmd": b"#!/bin/sh\necho lxmd 0.0.0\n",
                                    "bin/reticulumd": b"#!/bin/sh\necho reticulumd 0.0.0\n"})
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            code, provenance = verify(root, archive, f"{digest}  {archive.name}\n")
            self.assertEqual(code, 0, provenance["errors"])
            self.assertEqual(provenance["candidate"]["sha256"], digest)
            self.assertEqual(provenance["candidate"]["binaries"]["lxmd"], "lxmd 0.0.0")
            self.assertTrue((root / "candidate" / "bin" / "reticulumd").is_file())

    def test_mismatched_or_unlisted_digest_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            archive = root / "fabric_0.0.0_linux-x86_64.tar.gz"
            write_archive(archive, {"bin/lxmd": b"x", "bin/reticulumd": b"x"})
            code, provenance = verify(root, archive, f"{'0' * 64}  {archive.name}\n")
            self.assertEqual(code, 1)
            self.assertIn("digest mismatch", provenance["errors"][0])
            code, provenance = verify(root, archive, f"{'0' * 64}  other.tar.gz\n")
            self.assertEqual(code, 1)
            self.assertIn("not listed", provenance["errors"][0])
            self.assertFalse((root / "candidate").exists())

    def test_archive_without_daemon_binaries_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            archive = root / "fabric_0.0.0_linux-x86_64.tar.gz"
            write_archive(archive, {"bin/rnx": b"x"})
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            code, provenance = verify(root, archive, f"{digest} *{archive.name}\n")
            self.assertEqual(code, 1)
            self.assertIn("archive has no bin/lxmd", provenance["errors"])


class ReportTests(unittest.TestCase):
    provenance = {"candidate": {"archive": "a.tar.gz", "sha256": "ab", "origin": "release"},
                  "references": {"reticulum": qualification.RETICULUM_REFERENCE,
                                 "lxmf": qualification.LXMF_REFERENCE},
                  "errors": []}

    def results(self, status: str = "pass") -> dict:
        return {scenario: {"scenario": scenario, "status": status, "log": f"{scenario}.log"}
                for scenario in qualification.runnable_ids()}

    def test_all_passing_release_candidate_is_qualified(self) -> None:
        report = qualification.build_report(self.provenance, self.results(), None)
        self.assertEqual(report["verdict"], "qualified")
        statuses = {row["scenario"]: row["status"] for row in report["rows"]}
        self.assertEqual(statuses["tools_rnx_rnsd_strict_peers"], "unsupported")
        self.assertEqual(statuses["embedded_strict_peers"], "unsupported")
        self.assertTrue(all(item["status"] == "pass" for item in report["coverage"].values()))

    def test_missing_result_is_skipped_and_blocks_qualification(self) -> None:
        results = self.results()
        del results["restart_direct_rust_to_python"]
        report = qualification.build_report(self.provenance, results, None)
        self.assertEqual(report["verdict"], "not qualified")
        row = next(row for row in report["rows"] if row["scenario"] == "restart_direct_rust_to_python")
        self.assertEqual(row["status"], "skipped")
        self.assertEqual(report["coverage"]["persisted_costs"]["status"], "not met")

    def test_failure_is_reported_as_failure(self) -> None:
        results = self.results()
        results["propagated_rust_to_python"]["status"] = "fail"
        report = qualification.build_report(self.provenance, results, None)
        self.assertEqual(report["verdict"], "not qualified")
        self.assertIn("| fail |", qualification.render_markdown(report))

    def test_ci_built_candidate_is_never_release_evidence(self) -> None:
        provenance = dict(self.provenance, candidate={"origin": "ci-build"})
        report = qualification.build_report(provenance, self.results(), None)
        self.assertEqual(report["verdict"], "passed (CI-built candidate, not release evidence)")

    def test_provenance_error_blocks_qualification(self) -> None:
        provenance = dict(self.provenance, errors=["digest mismatch"])
        report = qualification.build_report(provenance, self.results(), None)
        self.assertEqual(report["verdict"], "not qualified")


if __name__ == "__main__":
    unittest.main()
