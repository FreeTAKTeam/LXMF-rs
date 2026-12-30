#!/usr/bin/env python3
"""Generate or check version-dependent documentation from the release record.

The record at docs/releases/release-record.toml is the single source for the
published release, an optional newer prerelease, crates.io publication state
and the Python conformance pins. Marked sections in the README and guides are
rendered from it:

    python3 tools/scripts/release_docs.py            # rewrite drifted sections
    python3 tools/scripts/release_docs.py --check    # fail on drift (offline)
    python3 tools/scripts/release_docs.py --verify-published
    python3 tools/scripts/release_docs.py --verify-dependencies DIR [--cargo-check]
    python3 tools/scripts/release_docs.py --print-install-commands
"""

from __future__ import annotations

import argparse
import difflib
import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

from release_config import TAG, TARGETS

# RELEASE_DOCS_ROOT lets tests run the command against a scratch copy of the repository.
ROOT = Path(os.environ.get("RELEASE_DOCS_ROOT") or Path(__file__).resolve().parents[2])
RECORD = Path("docs/releases/release-record.toml")
VERIFY_WORKFLOW = Path(".github/workflows/verify.yml")
PUBLISH_WORKFLOW = Path(".github/workflows/crates-io-publish.yml")
CANONICAL_PINS = Path("tools/interop/independent-implementations.toml")
REPO_URL = "https://github.com/FreeTAKTeam/LXMF-rs"
REGENERATE = "python3 tools/scripts/release_docs.py"
UMBRELLA_CRATES = ("lxmf", "reticulum-rs")
COMPONENT_CRATES = ("lxmf-sdk", "lxmf-wire", "reticulum-rs-core", "reticulum-rs-transport", "reticulum-rs-rpc")
CRATES_IO_STATES = ("complete", "partial", "none")


class RecordError(ValueError):
    """The record or a generated section is inconsistent; the message says how to fix it."""


def version_key(version: str) -> tuple:
    match = TAG.fullmatch(version)
    if not match:
        raise RecordError(f"{version!r} is not a semantic version")
    core = tuple(int(part) for part in match.groups()[:3])
    pre = match.group(4)
    if pre is None:
        return core + ((1,),)
    identifiers = tuple((0, int(p), "") if p.isdigit() else (1, 0, p) for p in pre.split("."))
    return core + ((0,) + identifiers,)


@dataclass(frozen=True)
class Release:
    version: str
    date: str

    @property
    def tag(self) -> str:
        return f"v{self.version}"

    @property
    def page(self) -> str:
        return f"{REPO_URL}/releases/tag/{self.tag}"

    def download(self, name: str) -> str:
        return f"{REPO_URL}/releases/download/{self.tag}/{name}"


@dataclass(frozen=True)
class Record:
    published: Release
    asset_prefix: str
    release_notes: Path
    minimum_rust: str
    summary: str
    crates_io: str
    crates_io_missing: tuple[str, ...]
    crates_io_next_release: tuple[str, ...]
    prerelease: Release | None
    baseline: dict[str, str]
    main_pins: dict[str, str]
    main_version: str
    main_rust: str
    # The packages of the published release, without crates_io_next_release.
    public_crates: tuple[str, ...]

    def asset(self, platform: str) -> str:
        return f"{self.asset_prefix}_{self.published.version}_{platform}"

    def crate_published(self, name: str) -> bool:
        return self.crates_io == "complete" or (
            self.crates_io == "partial" and name not in self.crates_io_missing
        )


def read(path: Path, root: Path = ROOT) -> str:
    return (root / path).read_text(encoding="utf-8")


def public_crates(root: Path = ROOT) -> tuple[str, ...]:
    """Package names from the crates.io publish workflow's manifest list."""
    workflow = read(PUBLISH_WORKFLOW, root)
    block = workflow.split("manifests=(", 1)[1].split(")", 1)[0]
    names = []
    for manifest in re.findall(r'"([^"]+/Cargo\.toml)"', block):
        text = read(Path(manifest), root)
        match = re.search(r'^name\s*=\s*"([^"]+)"', text, re.MULTILINE)
        if not match:
            raise RecordError(f"{manifest} has no package name")
        names.append(match.group(1))
    if not names:
        raise RecordError(f"{PUBLISH_WORKFLOW} lists no public crate manifests")
    return tuple(names)


def workspace_rust_version(root: Path = ROOT) -> str:
    match = re.search(r'^rust-version\s*=\s*"([^"]+)"', read(Path("Cargo.toml"), root), re.MULTILINE)
    if not match:
        raise RecordError("Cargo.toml has no workspace rust-version")
    return match.group(1)


def workflow_env(root: Path = ROOT) -> dict[str, str]:
    env = {}
    for line in read(VERIFY_WORKFLOW, root).splitlines():
        match = re.fullmatch(r"\s{2}([A-Z0-9_]+):\s*([0-9a-f]{40})\s*", line)
        if match:
            env[match.group(1)] = match.group(2)
    return env


def check_pins(name: str, pins: dict[str, str], env: dict[str, str]) -> None:
    for project in ("reticulum", "lxmf"):
        variable = pins[f"{project}_env"]
        revision = pins[f"{project}_revision"]
        if env.get(variable) != revision:
            raise RecordError(
                f"[conformance.{name}] {project}_revision {revision[:12]} does not match "
                f"{variable}={env.get(variable, 'missing')!s:.12} in {VERIFY_WORKFLOW}; "
                "update the record or the workflow so they name the same reference"
            )


def load_record(root: Path = ROOT) -> Record:
    data = tomllib.loads(read(RECORD, root))
    if data.get("schema_version") != 1:
        raise RecordError(f"{RECORD}: unsupported schema_version")
    published = data["published"]
    release = Release(published["version"], published["date"])
    prerelease_data = data.get("prerelease")
    prerelease = Release(prerelease_data["version"], prerelease_data["date"]) if prerelease_data else None
    listed = public_crates(root)
    upcoming = tuple(published.get("crates_io_next_release", []))
    unlisted = sorted(set(upcoming) - set(listed))
    if unlisted:
        raise RecordError(f"crates_io_next_release names unknown public crates: {', '.join(unlisted)}")
    record = Record(
        published=release,
        asset_prefix=published["asset_prefix"],
        release_notes=Path(published["release_notes"]),
        minimum_rust=published["minimum_rust"],
        summary=published.get("summary", "").strip(),
        crates_io=published["crates_io"],
        crates_io_missing=tuple(published.get("crates_io_missing", [])),
        crates_io_next_release=upcoming,
        prerelease=prerelease,
        baseline=dict(data["conformance"]["release_baseline"]),
        main_pins=dict(data["conformance"]["main"]),
        main_version=read(Path("VERSION"), root).strip(),
        main_rust=workspace_rust_version(root),
        public_crates=tuple(name for name in listed if name not in upcoming),
    )
    validate(record, root)
    return record


def validate(record: Record, root: Path = ROOT) -> None:
    published = record.published
    if TAG.fullmatch(published.version) is None or TAG.fullmatch(published.version).group(4):
        raise RecordError(f"[published] version {published.version!r} must be a stable semantic version")
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", published.date):
        raise RecordError("[published] date must be YYYY-MM-DD")
    if not re.fullmatch(r"\d+\.\d+", record.minimum_rust):
        raise RecordError("[published] minimum_rust must look like 1.89")
    if not (root / record.release_notes).is_file():
        raise RecordError(f"[published] release_notes {record.release_notes} does not exist")
    if version_key(record.main_version) < version_key(published.version):
        raise RecordError(
            f"VERSION {record.main_version} is older than the published release {published.version}"
        )
    if record.crates_io not in CRATES_IO_STATES:
        raise RecordError(f"[published] crates_io must be one of {', '.join(CRATES_IO_STATES)}")
    unknown = sorted(set(record.crates_io_missing) - set(record.public_crates))
    if unknown:
        raise RecordError(f"crates_io_missing names unknown public crates: {', '.join(unknown)}")
    if (record.crates_io == "partial") != bool(record.crates_io_missing):
        raise RecordError('list crates_io_missing exactly when crates_io = "partial"')
    if record.prerelease is not None:
        if not TAG.fullmatch(record.prerelease.version) or not TAG.fullmatch(record.prerelease.version).group(4):
            raise RecordError("[prerelease] version must carry a prerelease suffix")
        if version_key(record.prerelease.version) <= version_key(published.version):
            raise RecordError(
                f"[prerelease] {record.prerelease.version} is not newer than [published] "
                f"{published.version}; remove the [prerelease] table"
            )
    env = workflow_env(root)
    check_pins("release_baseline", record.baseline, env)
    check_pins("main", record.main_pins, env)
    canonical = tomllib.loads(read(CANONICAL_PINS, root))
    if (canonical["rns_reference_version"], canonical["rns_reference_revision"]) != (
        record.baseline["reticulum_version"], record.baseline["reticulum_revision"]
    ):
        raise RecordError(f"[conformance.release_baseline] Reticulum pin differs from {CANONICAL_PINS}")


# --- rendering -----------------------------------------------------------------


def link(source: Path, target: Path) -> str:
    return os.path.relpath(target, source.parent).replace(os.sep, "/")


def dependency_lines(record: Record, crates: tuple[str, ...]) -> list[str]:
    lines = []
    for crate in crates:
        if record.crate_published(crate):
            lines.append(f'{crate} = "{record.published.version}"')
        else:
            lines.append(f'{crate} = {{ git = "{REPO_URL}", tag = "{record.published.tag}" }}')
    return lines


def toml_block(lines: list[str]) -> list[str]:
    return ["```toml", "[dependencies]", *lines, "```"]


def crates_io_note(record: Record) -> list[str]:
    version = record.published.version
    if record.crates_io == "complete":
        return []
    if record.crates_io == "none":
        return ["", f"The {version} packages are not on crates.io, so the snippet uses the release tag."]
    missing = ", ".join(f"`{name}`" for name in record.crates_io_missing)
    return [
        "",
        f"crates.io publication of {version} is partial: {missing} did not publish. "
        "Snippets for those packages use the release tag.",
    ]


def prerelease_note(record: Record) -> list[str]:
    pre = record.prerelease
    if pre is None:
        return []
    return [
        "",
        f"A newer prerelease, [{pre.tag}]({pre.page}) ({pre.date}), is available for testing. "
        "It is not published to crates.io, and the instructions here do not cover it.",
    ]


def linux_install(record: Record) -> list[str]:
    archive = record.asset("linux-x86_64.tar.gz")
    return [
        "```bash",
        f"curl -fLO {record.published.download(archive)}",
        f"curl -fLO {record.published.download('SHA256SUMS.txt')}",
        "sha256sum --check --ignore-missing SHA256SUMS.txt",
        "mkdir fabric && tar -xzf " + archive + " -C fabric && cd fabric",
        "./bin/reticulumd --help",
        "```",
    ]


def render_readme_install(record: Record, path: Path) -> list[str]:
    release = record.published
    notes = link(path, record.release_notes)
    return [
        f"Fabric **{release.tag}** is the latest release, published {release.date} "
        f"([release page]({release.page}), [release notes]({notes})). Download the archive for "
        "your platform with `SHA256SUMS.txt`, verify it, and extract it. On Linux x86-64:",
        "",
        *linux_install(record),
        "",
        "macOS and Windows archives, Debian/RPM packages and the MSI installer are listed in "
        f"[Getting started]({link(path, Path('docs/getting-started.md'))}#install-a-release).",
        "",
        "Rust applications depend on the published crates:",
        "",
        *toml_block(dependency_lines(record, UMBRELLA_CRATES)),
        *crates_io_note(record),
        *prerelease_note(record),
    ]


def main_branch_sentence(record: Record) -> str:
    release = record.published
    if record.main_version == release.version:
        return (
            f"`main` carries changes merged after {release.tag}; they are unreleased until the next "
            f"version. Source builds of `main` require Rust {record.main_rust} or newer; use the "
            f"`{release.tag}` tag to reproduce published artifacts."
        )
    return (
        f"`main` is preparing {record.main_version} and is not a release. Source builds of `main` "
        f"require Rust {record.main_rust} or newer; use the `{release.tag}` tag to reproduce "
        "published artifacts."
    )


def pins_sentence(record: Record) -> str:
    # check_python_reference_pins.py requires the README to keep the canonical
    # "release reference remains Python Reticulum <version> at `<revision>`" wording.
    base, main = record.baseline, record.main_pins
    return (
        "The canonical release reference remains Python Reticulum "
        f"{base['reticulum_version']} at `{base['reticulum_revision']}`, with Python LXMF "
        f"{base['lxmf_version']} at `{base['lxmf_revision']}`. `main` also runs against Python "
        f"Reticulum {main['reticulum_version']} at `{main['reticulum_revision']}` and Python LXMF "
        f"{main['lxmf_version']} at `{main['lxmf_revision']}` {main['scope']}."
    )


def publication_clause(record: Record) -> str:
    count = len(record.public_crates)
    if record.crates_io == "complete":
        return f"all {count} public packages are published on crates.io at `{record.published.version}`"
    if record.crates_io == "partial":
        return (f"{count - len(record.crates_io_missing)} of {count} public packages are published "
                f"on crates.io at `{record.published.version}`")
    return f"its {count} public packages are not on crates.io"


def render_status(record: Record, path: Path) -> list[str]:
    release = record.published
    summary = f" {record.summary}" if record.summary else ""
    return [
        f"The latest release is Fabric {release.tag}, published {release.date}; "
        f"{publication_clause(record)}. It requires Rust {record.minimum_rust} or newer.{summary} "
        f"See the [{release.tag} release notes]({link(path, record.release_notes)}) and the "
        f"[release page]({release.page}) for downloads and qualification limits.",
        *prerelease_note(record),
        "",
        main_branch_sentence(record),
        "",
        pins_sentence(record),
    ]


def render_docs_map(record: Record, path: Path) -> list[str]:
    release = record.published
    return [
        f"The latest release is [{release.tag}]({link(path, record.release_notes)}), published "
        f"{release.date}, with Rust {record.minimum_rust} as its minimum. "
        f"[Getting started]({link(path, Path('docs/getting-started.md'))}) has the installation path.",
    ]


def platform_rows(record: Record) -> list[str]:
    packages = {target["id"]: target["package_arch"] for target in TARGETS if "package_arch" in target}
    rows = []
    for target in TARGETS:
        extension = ".zip" if target["suffix"] == ".exe" else ".tar.gz"
        archives = [record.asset(target["artifact_arch"] + extension)]
        extras = []
        if target["id"] in packages:
            extras = [record.asset(f"{packages[target['id']]}.{kind}") for kind in ("deb", "rpm")]
        if target["id"] == "windows-x86_64":
            extras = [record.asset("x64.msi")]
        rows.append((target["label"], archives, extras))
    rows.append(("macOS universal", [record.asset("macos-universal.tar.gz")], []))
    return [
        f"| {label} | {', '.join(asset_link(record, name) for name in archives)} | "
        f"{', '.join(asset_link(record, name) for name in extras) or '-'} |"
        for label, archives, extras in rows
    ]


def asset_link(record: Record, name: str) -> str:
    return f"[`{name}`]({record.published.download(name)})"


def expected_assets(record: Record) -> list[str]:
    """Every downloadable asset the generated docs link to."""
    names = re.findall(r"\[`([^`]+)`\]\(", "\n".join(platform_rows(record)))
    return [*names, "SHA256SUMS.txt"]


def render_getting_started_install(record: Record, path: Path) -> list[str]:
    release = record.published
    return [
        f"The latest release is [{release.tag}]({release.page}), published {release.date}. "
        "Download the asset for your platform and `SHA256SUMS.txt` from the release page, and verify "
        "the checksum before extracting or installing it.",
        "",
        "| Platform | Archive | Packages |",
        "| --- | --- | --- |",
        *platform_rows(record),
        "",
        "On Linux x86-64:",
        "",
        *linux_install(record),
        "",
        "The macOS archives are built by a separate workflow and can appear on the release page "
        "later than the other assets. On macOS, compare the archive's line in "
        "`SHA256SUMS-macos.txt` with `shasum -a 256 <archive>`. "
        f"Release claims and evidence boundaries are in the [{release.tag} release notes]"
        f"({link(path, record.release_notes)}). The [latest release page]({REPO_URL}/releases/latest) "
        "always points at the newest stable release.",
        *prerelease_note(record),
    ]


def render_source_pin(record: Record, path: Path) -> list[str]:
    tag = record.published.tag
    return [
        f"The commands above build the current checkout. To reproduce {tag}, run "
        f"`git switch --detach {tag}` in a clean checkout before building. Do not replace a "
        "checkout containing local work without preserving that work first.",
    ]


def render_dependencies(record: Record, path: Path) -> list[str]:
    return [
        "The umbrella crates provide the simplest dependency surface:",
        "",
        *toml_block(dependency_lines(record, UMBRELLA_CRATES)),
        "",
        "Applications that need narrower features can depend on component crates:",
        "",
        *toml_block(dependency_lines(record, COMPONENT_CRATES)),
        *crates_io_note(record),
    ]


def render_sdk_dependency(record: Record, path: Path) -> list[str]:
    return toml_block([
        *dependency_lines(record, ("lxmf-sdk",)),
        'serde_json = "1"',
        'tokio = { version = "1", features = ["macros", "rt-multi-thread", "time"] }',
        'tokio-stream = "0.1"',
    ])


Renderer = Callable[[Record, Path], list[str]]
SECTIONS: tuple[tuple[Path, str, Renderer], ...] = (
    (Path("README.md"), "install", render_readme_install),
    (Path("README.md"), "status", render_status),
    (Path("docs/README.md"), "docs-map", render_docs_map),
    (Path("docs/getting-started.md"), "install", render_getting_started_install),
    (Path("docs/getting-started.md"), "source-pin", render_source_pin),
    (Path("docs/getting-started.md"), "dependencies", render_dependencies),
    (Path("docs/sdk/quickstart.md"), "dependency", render_sdk_dependency),
    (Path("docs/status/current-roadmap.md"), "status", render_status),
)


def markers(name: str) -> tuple[str, str]:
    return f"<!-- release:{name}:start -->", f"<!-- release:{name}:end -->"


def replace_section(text: str, path: Path, name: str, body: list[str]) -> str:
    start, end = markers(name)
    if text.count(start) != 1 or text.count(end) != 1 or text.index(start) > text.index(end):
        raise RecordError(f"{path}: expected exactly one {start} ... {end} pair")
    before, rest = text.split(start, 1)
    _, after = rest.split(end, 1)
    note = f"<!-- Generated from {RECORD} by tools/scripts/release_docs.py; edit the record, not this section. -->"
    return before + start + "\n" + note + "\n" + "\n".join(body) + "\n" + end + after


def render_files(record: Record, root: Path = ROOT) -> dict[Path, tuple[str, str]]:
    """Map each documentation file to (current text, expected text)."""
    files: dict[Path, tuple[str, str]] = {}
    for path, name, renderer in SECTIONS:
        current = files[path][1] if path in files else read(path, root)
        original = files[path][0] if path in files else current
        files[path] = (original, replace_section(current, path, name, renderer(record, path)))
    return files


def section_text(text: str, name: str) -> str:
    start, end = markers(name)
    return text.split(start, 1)[1].split(end, 1)[0]


def documented_dependencies(root: Path = ROOT) -> dict[str, str]:
    """Every dependency line inside generated sections, as crate -> TOML value."""
    dependencies: dict[str, str] = {}
    for path, name, _ in SECTIONS:
        body = section_text(read(path, root), name)
        for block in re.findall(r"```toml\n\[dependencies\]\n(.*?)```", body, re.DOTALL):
            for line in block.strip().splitlines():
                crate, value = (part.strip() for part in line.split("=", 1))
                if dependencies.get(crate, value) != value:
                    raise RecordError(f"{crate} is documented as both {dependencies[crate]} and {value}")
                dependencies[crate] = value
    return dependencies


def install_commands(readme: str) -> str:
    blocks = re.findall(r"```bash\n(.*?)```", section_text(readme, "install"), re.DOTALL)
    if len(blocks) != 1:
        raise RecordError("README install section must contain exactly one bash block")
    return blocks[0]


def verify_dependencies(directory: Path, cargo_check: bool) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    lines = [f"{crate} = {value}" for crate, value in sorted(documented_dependencies().items())]
    (directory / "Cargo.toml").write_text(
        "[package]\nname = \"release-docs-dependency-check\"\nversion = \"0.0.0\"\n"
        "edition = \"2021\"\npublish = false\n\n[workspace]\n\n[dependencies]\n" + "\n".join(lines) + "\n",
        encoding="utf-8",
    )
    (directory / "src").mkdir(exist_ok=True)
    (directory / "src/main.rs").write_text("fn main() {}\n", encoding="utf-8")
    print("release_docs: resolving documented dependencies:\n  " + "\n  ".join(lines))
    commands = [["cargo", "generate-lockfile"]] + ([["cargo", "check", "--locked"]] if cargo_check else [])
    for command in commands:
        if subprocess.run(command, cwd=directory).returncode != 0:
            raise RecordError(
                f"`{' '.join(command)}` failed for the documented dependencies; check that the "
                f"[published] version and crates_io state in {RECORD} match crates.io"
            )


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="fail if any generated section drifted")
    mode.add_argument("--verify-published", action="store_true", help="compare the record with GitHub and crates.io")
    mode.add_argument("--verify-dependencies", type=Path, metavar="DIR", help="resolve documented crates in DIR")
    mode.add_argument("--print-install-commands", action="store_true",
                      help="print the README's Linux install commands for a clean-runner check")
    parser.add_argument("--cargo-check", action="store_true", help="with --verify-dependencies, also build them")
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    try:
        if args.verify_dependencies:
            verify_dependencies(args.verify_dependencies, args.cargo_check)
            return 0
        if args.print_install_commands:
            print(install_commands(read(Path("README.md"))), end="")
            return 0
        record = load_record()
        if args.verify_published:
            from release_docs_verify import verify_published

            verify_published(record, expected_assets(record))
            return 0
        drift = [(path, old, new) for path, (old, new) in render_files(record).items() if old != new]
        if args.check:
            for path, old, new in drift:
                sys.stderr.writelines(difflib.unified_diff(
                    old.splitlines(keepends=True), new.splitlines(keepends=True),
                    f"{path} (committed)", f"{path} (from {RECORD})",
                ))
            if drift:
                raise RecordError(
                    f"{len(drift)} file(s) differ from {RECORD}: {', '.join(str(p) for p, _, _ in drift)}. "
                    f"Run `{REGENERATE}` and commit the result."
                )
            print(f"release_docs: generated sections match {RECORD}")
            return 0
        for path, _, new in drift:
            (ROOT / path).write_text(new, encoding="utf-8")
            print(f"release_docs: updated {path}")
        if not drift:
            print("release_docs: no changes")
    # RecordError is a ValueError; catching the base class also covers errors raised
    # by release_docs_verify, which imports this module under its own name.
    except (OSError, KeyError, ValueError, tomllib.TOMLDecodeError) as error:
        print(f"release_docs: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
