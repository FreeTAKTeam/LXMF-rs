#!/usr/bin/env python3
"""Release-record documentation generation, drift detection and publication checks."""

import dataclasses
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import release_docs
import release_docs_verify
from release_docs import (
    RecordError, SECTIONS, documented_dependencies, expected_assets, load_record, render_files,
    version_key,
)

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "tools/scripts/release_docs.py"


class ScratchRepository:
    """A minimal copy of the files the generator reads, safe to edit in tests."""

    def __init__(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.root = Path(self.directory.name)
        files = {
            "VERSION", "Cargo.toml", str(release_docs.RECORD), str(release_docs.VERIFY_WORKFLOW),
            str(release_docs.PUBLISH_WORKFLOW), str(release_docs.CANONICAL_PINS),
            *(str(path) for path, _, _ in SECTIONS),
        }
        workflow = (ROOT / release_docs.PUBLISH_WORKFLOW).read_text()
        files.update(re.findall(r'"([^"]+/Cargo\.toml)"', workflow.split("manifests=(", 1)[1].split(")", 1)[0]))
        files.update(str(path.relative_to(ROOT)) for path in (ROOT / "docs").glob("release-notes-v*.md"))
        for name in files:
            target = self.root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / name, target)

    def edit(self, name: str, old: str, new: str) -> None:
        path = self.root / name
        text = path.read_text()
        self.assert_contains(text, old, name)
        path.write_text(text.replace(old, new))

    @staticmethod
    def assert_contains(text: str, old: str, name: str) -> None:
        if old not in text:
            raise AssertionError(f"{old!r} not found in {name}")

    def write_all(self) -> None:
        for path, (_, new) in render_files(load_record(self.root), self.root).items():
            (self.root / path).write_text(new)

    def drift(self) -> list[Path]:
        return [path for path, (old, new) in render_files(load_record(self.root), self.root).items() if old != new]

    def text(self, name: str) -> str:
        return (self.root / name).read_text()

    def run(self, *args: str) -> subprocess.CompletedProcess:
        env = dict(os.environ, RELEASE_DOCS_ROOT=str(self.root))
        return subprocess.run([sys.executable, str(SCRIPT), *args], env=env, capture_output=True, text=True)

    def close(self) -> None:
        self.directory.cleanup()


class ReleaseDocsTests(unittest.TestCase):
    def setUp(self) -> None:
        self.repo = ScratchRepository()
        self.addCleanup(self.repo.close)

    def test_committed_documentation_matches_record(self) -> None:
        drift = [path for path, (old, new) in render_files(load_record()).items() if old != new]
        self.assertEqual(drift, [])

    def test_stale_example_fails_check_with_actionable_diagnostic(self) -> None:
        self.repo.edit("README.md", 'lxmf = "0.23.0"', 'lxmf = "0.16.1"')
        result = self.repo.run("--check")
        self.assertEqual(result.returncode, 1)
        self.assertIn('-lxmf = "0.16.1"', result.stderr)
        self.assertIn('+lxmf = "0.23.0"', result.stderr)
        self.assertIn("Run `python3 tools/scripts/release_docs.py` and commit the result", result.stderr)

    def test_rerun_after_regeneration_leaves_no_diff(self) -> None:
        self.repo.edit("docs/getting-started.md", "fabric_0.23.0_linux-x86_64.tar.gz", "lxmf-rs_0.16.0_linux-x86_64.tar.gz")
        self.assertEqual(self.repo.run().returncode, 0)
        snapshot = {path: self.repo.text(str(path)) for path, _, _ in SECTIONS}
        second = self.repo.run()
        self.assertEqual(second.stdout.strip(), "release_docs: no changes")
        self.assertEqual(snapshot, {path: self.repo.text(str(path)) for path, _, _ in SECTIONS})
        self.assertEqual(self.repo.run("--check").returncode, 0)

    def test_new_release_updates_every_section_from_one_record_change(self) -> None:
        (self.repo.root / "docs/release-notes-v0.24.0.md").write_text("# Fabric v0.24.0\n")
        (self.repo.root / "VERSION").write_text("0.24.0\n")
        self.repo.edit(str(release_docs.RECORD), 'version = "0.23.0"', 'version = "0.24.0"')
        self.repo.edit(str(release_docs.RECORD), 'date = "2026-12-29"', 'date = "2027-01-15"')
        self.repo.edit(str(release_docs.RECORD), "release-notes-v0.23.0.md", "release-notes-v0.24.0.md")
        self.assertEqual(len(self.repo.drift()), len({path for path, _, _ in SECTIONS}))
        self.repo.write_all()
        for path, name, _ in SECTIONS:
            body = release_docs.section_text(self.repo.text(str(path)), name)
            self.assertNotIn("0.23.0", body, f"{path} {name}")
        self.assertIn("fabric_0.24.0_linux-x86_64.tar.gz", self.repo.text("README.md"))
        self.assertIn('lxmf-sdk = "0.24.0"', self.repo.text("docs/sdk/quickstart.md"))

    def test_main_ahead_of_published_release_is_described_as_unreleased(self) -> None:
        (self.repo.root / "VERSION").write_text("0.24.0\n")
        self.repo.write_all()
        self.assertIn("`main` is preparing 0.24.0 and is not a release", self.repo.text("README.md"))

    def test_version_older_than_published_release_is_rejected(self) -> None:
        (self.repo.root / "VERSION").write_text("0.22.0\n")
        with self.assertRaisesRegex(RecordError, "older than the published release"):
            load_record(self.repo.root)

    def test_partial_publication_uses_tag_dependencies_for_missing_crates(self) -> None:
        self.repo.edit(str(release_docs.RECORD), 'crates_io = "complete"\ncrates_io_missing = []',
                       'crates_io = "partial"\ncrates_io_missing = ["lxmf"]')
        self.repo.write_all()
        readme = self.repo.text("README.md")
        self.assertIn('lxmf = { git = "https://github.com/FreeTAKTeam/LXMF-rs", tag = "v0.23.0" }', readme)
        self.assertIn('reticulum-rs = "0.23.0"', readme)
        self.assertIn("crates.io publication of 0.23.0 is partial: `lxmf` did not publish", readme)
        count = len(load_record(self.repo.root).public_crates)
        self.assertIn(f"{count - 1} of {count} public packages are published", readme)

    def test_crate_of_the_next_release_is_not_counted_as_published(self) -> None:
        def edit(old: str, new: str) -> None:
            path = self.repo.root / release_docs.RECORD
            path.write_text(re.sub(rf"(?m)^crates_io_next_release = {old}$", f"crates_io_next_release = {new}",
                                   path.read_text()))

        listed = release_docs.public_crates(self.repo.root)
        edit(r"\[.*\]", '["rdo-core"]')
        self.repo.write_all()
        self.assertNotIn("rdo-core", load_record(self.repo.root).public_crates)
        self.assertIn(f"all {len(listed) - 1} public packages are published", self.repo.text("README.md"))
        edit(r"\[.*\]", "[]")
        self.repo.write_all()
        self.assertIn(f"all {len(listed)} public packages are published", self.repo.text("README.md"))
        edit(r"\[.*\]", '["no-such-crate"]')
        with self.assertRaisesRegex(RecordError, "crates_io_next_release names unknown"):
            load_record(self.repo.root)

    def test_partial_publication_requires_missing_crates(self) -> None:
        self.repo.edit(str(release_docs.RECORD), 'crates_io = "complete"', 'crates_io = "partial"')
        with self.assertRaisesRegex(RecordError, "crates_io_missing"):
            load_record(self.repo.root)

    def test_unpublished_release_uses_tag_dependencies(self) -> None:
        self.repo.edit(str(release_docs.RECORD), 'crates_io = "complete"', 'crates_io = "none"')
        self.repo.write_all()
        self.assertNotIn('lxmf-sdk = "0.23.0"', self.repo.text("docs/sdk/quickstart.md"))
        self.assertIn("packages are not on crates.io", self.repo.text("docs/getting-started.md"))

    def test_newer_prerelease_is_noted_without_changing_install_path(self) -> None:
        record = release_docs.RECORD
        self.repo.edit(str(record), "# [prerelease]\n# version = \"0.24.0-rc.1\"\n# date = \"2027-01-10\"",
                       "[prerelease]\nversion = \"0.24.0-rc.1\"\ndate = \"2027-01-10\"")
        self.repo.write_all()
        readme = self.repo.text("README.md")
        self.assertIn("A newer prerelease, [v0.24.0-rc.1]", readme)
        self.assertIn("fabric_0.23.0_linux-x86_64.tar.gz", readme)

    def test_stale_prerelease_is_rejected(self) -> None:
        self.repo.edit(str(release_docs.RECORD), "# [prerelease]\n# version = \"0.24.0-rc.1\"",
                       "[prerelease]\nversion = \"0.23.0-rc.1\"")
        self.repo.edit(str(release_docs.RECORD), '# date = "2027-01-10"', 'date = "2026-12-01"')
        with self.assertRaisesRegex(RecordError, "remove the \\[prerelease\\] table"):
            load_record(self.repo.root)

    def test_conformance_pins_must_match_verify_workflow(self) -> None:
        self.repo.edit(".github/workflows/verify.yml",
                       "PYTHON_LXMF_STAMPS_REF: 15ca16fc37e7992cbc6c18cc936479befebad91c",
                       "PYTHON_LXMF_STAMPS_REF: 0000000000000000000000000000000000000000")
        with self.assertRaisesRegex(RecordError, "PYTHON_LXMF_STAMPS_REF"):
            load_record(self.repo.root)

    def test_missing_marker_is_reported(self) -> None:
        self.repo.edit("docs/README.md", "<!-- release:docs-map:end -->", "")
        result = self.repo.run("--check")
        self.assertEqual(result.returncode, 1)
        self.assertIn("docs/README.md: expected exactly one <!-- release:docs-map:start -->", result.stderr)

    def test_documented_dependencies_are_consistent(self) -> None:
        dependencies = documented_dependencies()
        for crate in ("lxmf", "reticulum-rs", "lxmf-sdk", "lxmf-wire", "reticulum-rs-core"):
            self.assertEqual(dependencies[crate], '"0.23.0"')
        self.assertIn("tokio", dependencies)

    def test_expected_assets_follow_release_targets(self) -> None:
        assets = expected_assets(load_record())
        self.assertIn("fabric_0.23.0_linux-x86_64.tar.gz", assets)
        self.assertIn("fabric_0.23.0_windows-x86_64.zip", assets)
        self.assertIn("fabric_0.23.0_x64.msi", assets)
        self.assertIn("fabric_0.23.0_armhf.deb", assets)
        self.assertEqual(assets[-1], "SHA256SUMS.txt")

    def test_prerelease_versions_sort_before_release(self) -> None:
        self.assertLess(version_key("0.24.0-rc.1"), version_key("0.24.0"))
        self.assertLess(version_key("0.24.0-rc.2"), version_key("0.24.0-rc.10"))
        self.assertLess(version_key("0.23.0"), version_key("0.24.0-rc.1"))


class PublishedVerificationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.record = load_record()

    def test_newer_github_release_names_the_record_field(self) -> None:
        latest = {"tag_name": "v0.24.0", "draft": False, "prerelease": False}
        with mock.patch.object(release_docs_verify, "fetch_json", return_value=latest):
            problems = release_docs_verify.verify_github(self.record, expected_assets(self.record))
        self.assertEqual(len(problems), 1)
        self.assertIn("GitHub's latest release is v0.24.0", problems[0])
        self.assertIn("Update [published]", problems[0])

    def test_macos_assets_may_arrive_after_the_release(self) -> None:
        assets = expected_assets(self.record)
        release = self.record.published
        latest = {"tag_name": release.tag, "draft": False, "prerelease": False,
                  "published_at": f"{release.date}T00:00:00Z"}
        cargo = b'rust-version = "' + self.record.minimum_rust.encode() + b'"\n'

        def run(published, checksum_files):
            def fetch(url, **_):
                name = url.rsplit("/", 1)[-1]
                if name == "Cargo.toml":
                    return 200, cargo
                listed = checksum_files.get(name)
                return (404, b"") if listed is None else (200, "".join(f"0  {n}\n" for n in listed).encode())
            latest["assets"] = [{"name": name} for name in published]
            with mock.patch.object(release_docs_verify, "fetch_json", return_value=latest), \
                    mock.patch.object(release_docs_verify, "verify_prerelease", return_value=[]), \
                    mock.patch.object(release_docs_verify, "fetch", side_effect=fetch):
                return release_docs_verify.verify_github(self.record, assets)

        macos = [name for name in assets if "_macos-" in name]
        others = [name for name in assets if name not in macos]
        self.assertEqual(len(macos), 3)
        # Published without macOS: reported, not a failure.
        self.assertEqual(run(others, {"SHA256SUMS.txt": others}), [])
        # macOS attached later with its own checksum file.
        self.assertEqual(run(assets, {"SHA256SUMS.txt": others, "SHA256SUMS-macos.txt": macos}), [])
        # A macOS archive without a checksum entry, or any other missing asset, still fails.
        self.assertIn("no entry for", run(assets, {"SHA256SUMS.txt": others})[0])
        self.assertIn("lacks documented assets", run(others[1:], {"SHA256SUMS.txt": others})[0])

    def test_partial_crates_io_publication_is_detected(self) -> None:
        def fetch(url, **_):
            return (404, b"") if "/lxmf-sdk/" in url else (200, b"{}")

        with mock.patch.object(release_docs_verify, "fetch", side_effect=fetch):
            problems = release_docs_verify.verify_crates(self.record)
        self.assertEqual(len(problems), 1)
        self.assertIn("as partial (missing: lxmf-sdk)", problems[0])

    def test_complete_crates_io_publication_passes(self) -> None:
        record = dataclasses.replace(self.record, crates_io_next_release=())
        with mock.patch.object(release_docs_verify, "fetch", return_value=(200, b"{}")):
            self.assertEqual(release_docs_verify.verify_crates(record), [])

    def test_crate_of_the_next_release_must_leave_the_list_once_published(self) -> None:
        record = dataclasses.replace(self.record, crates_io_next_release=("new-crate",))

        def fetch(url, **_):
            return (404, b"") if "/new-crate/" in url else (200, b"{}")

        with mock.patch.object(release_docs_verify, "fetch", side_effect=fetch):
            self.assertEqual(release_docs_verify.verify_crates(record), [])
        with mock.patch.object(release_docs_verify, "fetch", return_value=(200, b"{}")):
            problems = release_docs_verify.verify_crates(record)
        self.assertEqual(len(problems), 1)
        self.assertIn(f"already has {record.published.version} of new-crate", problems[0])


if __name__ == "__main__":
    unittest.main()
