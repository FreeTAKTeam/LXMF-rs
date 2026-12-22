"""Tests for the cross-implementation benchmark manifest (#826)."""

from __future__ import annotations

import copy
import tomllib
import unittest

import independent_benchmark_manifest as manifest_module
from independent_interop import load_pins

ISSUE_OPERATIONS = {
    "cold_startup",
    "stamp_generation",
    "path_discovery",
    "link_establishment",
    "throughput",
    "local_delivery",
    "multi_hop_delivery",
    "recovery",
    "memory_stability",
}


def raw_documents() -> tuple[dict, dict]:
    manifest = tomllib.loads(manifest_module.MANIFEST.read_text(encoding="utf-8"))
    pin_files = {
        key: tomllib.loads((manifest_module.ROOT / path).read_text(encoding="utf-8"))
        for key, path in manifest["pin_files"].items()
    }
    return manifest, pin_files


class ManifestTests(unittest.TestCase):
    def setUp(self) -> None:
        self.manifest, self.pin_files = raw_documents()

    def assert_invalid(self, manifest: dict, message: str) -> None:
        with self.assertRaisesRegex(manifest_module.ManifestError, message):
            manifest_module.validate(manifest, self.pin_files)

    def test_repository_manifest_is_valid_and_resolves_pins(self) -> None:
        loaded = manifest_module.load()
        resolved = loaded["resolved_implementations"]
        pins = load_pins()
        self.assertEqual(resolved["rns_rs"]["revision"], pins["peers"]["rns_rs"]["revision"])
        self.assertEqual(resolved["reticulum_go"]["revision"], pins["peers"]["reticulum_go"]["revision"])
        self.assertEqual(resolved["python_rns"]["revision"], pins["python_reference"]["revision"])
        self.assertEqual(resolved["rns_rs"]["build"], pins["peers"]["rns_rs"]["build"])
        self.assertEqual(resolved["fabric"]["revision"], "checkout")

    def test_full_profile_meets_issue_minimums_and_smoke_stays_small(self) -> None:
        profiles = self.manifest["profiles"]
        self.assertGreaterEqual(profiles["full"]["cold_runs"], 30)
        self.assertGreaterEqual(profiles["full"]["local_deliveries"], 1000)
        self.assertEqual(profiles["stability"]["duration_seconds"], 86400)
        for key in ("cold_runs", "local_deliveries", "throughput_runs", "recovery_runs", "stamp_runs"):
            self.assertLessEqual(profiles["smoke"][key], 20, key)

    def test_issue_operations_are_declared_with_layers(self) -> None:
        operations = {row["id"]: row["layer"] for row in self.manifest["operations"]}
        self.assertLessEqual(ISSUE_OPERATIONS, set(operations))
        self.assertEqual(operations["stamp_generation"], "lxmf")
        self.assertEqual(operations["path_discovery"], "rns")
        self.assertEqual({"rns", "lxmf"}, set(operations.values()))
        cell_operations = {cell["operation"] for cell in self.manifest["cells"]}
        self.assertEqual(set(operations), cell_operations, "every operation needs at least one cell")

    def test_every_named_implementation_is_listed(self) -> None:
        self.assertEqual(
            {"fabric", "rns_rs", "reticulum_go", "python_rns", "python_lxmf", "ratspeak", "prns"},
            set(self.manifest["implementations"]),
        )
        for name in ("ratspeak", "prns"):
            statuses = {
                cell["status"] for cell in self.manifest["cells"] if cell["implementation"] == name
            }
            self.assertEqual({"pending"}, statuses, name)

    def test_unsupported_and_pending_cells_need_a_reason(self) -> None:
        manifest = copy.deepcopy(self.manifest)
        cell = next(row for row in manifest["cells"] if row["status"] == "unsupported")
        del cell["reason"]
        self.assert_invalid(manifest, "needs a reason")

    def test_supported_cell_needs_a_known_runner(self) -> None:
        manifest = copy.deepcopy(self.manifest)
        cell = next(row for row in manifest["cells"] if row["status"] == "supported")
        cell["runner"] = "guess"
        self.assert_invalid(manifest, "known runner")

    def test_duplicate_and_unknown_cells_are_rejected(self) -> None:
        manifest = copy.deepcopy(self.manifest)
        manifest["cells"].append(copy.deepcopy(manifest["cells"][0]))
        self.assert_invalid(manifest, "duplicate cell")
        manifest = copy.deepcopy(self.manifest)
        manifest["cells"][0]["implementation"] = "unknown"
        self.assert_invalid(manifest, "unknown implementation")

    def test_layer_mismatch_cannot_be_supported(self) -> None:
        manifest = copy.deepcopy(self.manifest)
        cell = next(
            row
            for row in manifest["cells"]
            if row["implementation"] == "rns_rs" and row["operation"] == "stamp_generation"
        )
        cell.update({"status": "supported", "runner": "stamps"})
        self.assert_invalid(manifest, "without it")

    def test_candidate_only_implementation_cannot_be_supported(self) -> None:
        manifest = copy.deepcopy(self.manifest)
        cell = next(row for row in manifest["cells"] if row["implementation"] == "prns")
        cell.update({"status": "supported", "runner": "rns_rs_pair"})
        self.assert_invalid(manifest, "only a candidate")

    def test_full_profile_below_issue_minimum_is_rejected(self) -> None:
        manifest = copy.deepcopy(self.manifest)
        manifest["profiles"]["full"]["local_deliveries"] = 999
        self.assert_invalid(manifest, "at least 1000")

    def test_missing_pin_and_short_revision_are_rejected(self) -> None:
        manifest = copy.deepcopy(self.manifest)
        manifest["implementations"]["rns_rs"]["pin"] = "independent:peers.missing"
        self.assert_invalid(manifest, "not found")
        manifest = copy.deepcopy(self.manifest)
        manifest["implementations"]["prns"]["candidate_revision"] = "92a9613"
        self.assert_invalid(manifest, "full commit revision")

    def test_host_record_is_read_at_run_time(self) -> None:
        host = manifest_module.host_record()
        self.assertIn("cpu", host)
        self.assertIn("logical_cpus", host["cpu"])
        self.assertIn("python", host["toolchains"])
        self.assertNotIn("host", self.manifest, "hardware must not be hard-coded in the manifest")


if __name__ == "__main__":
    unittest.main()
