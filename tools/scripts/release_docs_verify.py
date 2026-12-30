#!/usr/bin/env python3
"""Network checks that the release record matches GitHub and crates.io.

Used by `release_docs.py --verify-published`. Each failure names the record
field to change, so the fix is to edit docs/releases/release-record.toml and
rerun `python3 tools/scripts/release_docs.py`.
"""

from __future__ import annotations

import json
import os
import re
import urllib.error
import urllib.request
from typing import Any

from release_docs import RECORD, REGENERATE, Record, RecordError, version_key

API = "https://api.github.com/repos/FreeTAKTeam/LXMF-rs"
CRATES = "https://crates.io/api/v1/crates"
USER_AGENT = "fabric-release-docs-check"
MACOS_MARK = "_macos-"
MACOS_SUMS = "SHA256SUMS-macos.txt"


def fetch(url: str, *, accept: str = "application/json") -> tuple[int, bytes]:
    headers = {"User-Agent": USER_AGENT, "Accept": accept}
    token = os.environ.get("GITHUB_TOKEN")
    if token and url.startswith("https://api.github.com/"):
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(url, headers=headers)
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        return error.code, b""


def fetch_json(url: str) -> Any:
    status, body = fetch(url)
    if status != 200:
        raise RecordError(f"GET {url} returned HTTP {status}")
    return json.loads(body)


def fix_hint(field: str) -> str:
    return f"Update {field} in {RECORD}, then run `{REGENERATE}`."


def verify_github(record: Record, assets: list[str]) -> list[str]:
    problems = []
    release = record.published
    latest = fetch_json(f"{API}/releases/latest")
    if latest["tag_name"] != release.tag:
        problems.append(
            f"GitHub's latest release is {latest['tag_name']} but the record documents {release.tag}. "
            + fix_hint("[published]")
        )
        return problems
    if latest.get("draft") or latest.get("prerelease"):
        problems.append(f"{release.tag} is marked draft or prerelease on GitHub")
    published_date = (latest.get("published_at") or "")[:10]
    if published_date != release.date:
        problems.append(f"{release.tag} was published {published_date}, not {release.date}. " + fix_hint("[published] date"))
    names = {asset["name"] for asset in latest.get("assets", [])}
    # release-macos.yml attaches the macOS archives after the release is published,
    # so their absence is reported without failing the check.
    pending_macos = [name for name in assets if MACOS_MARK in name and name not in names]
    if pending_macos:
        print(f"release_docs: {release.tag} has no macOS assets yet: {', '.join(pending_macos)}")
    assets = [name for name in assets if name not in pending_macos]
    missing = [name for name in assets if name not in names]
    if missing:
        problems.append(f"{release.tag} lacks documented assets: {', '.join(missing)}. " + fix_hint("[published] asset_prefix"))
    status, sums = fetch(release.download("SHA256SUMS.txt"), accept="application/octet-stream")
    if status != 200:
        problems.append(f"{release.tag} SHA256SUMS.txt download returned HTTP {status}")
    else:
        macos_status, macos_sums = fetch(release.download(MACOS_SUMS), accept="application/octet-stream")
        if macos_status == 200:
            sums += b"\n" + macos_sums
        listed = {line.split()[-1].lstrip("*") for line in sums.decode().splitlines() if line.strip()}
        unlisted = [name for name in assets if name != "SHA256SUMS.txt" and name not in listed]
        if unlisted:
            problems.append(f"SHA256SUMS.txt for {release.tag} has no entry for: {', '.join(unlisted)}")
    status, manifest = fetch(
        f"https://raw.githubusercontent.com/FreeTAKTeam/LXMF-rs/{release.tag}/Cargo.toml", accept="text/plain"
    )
    match = re.search(r'^rust-version\s*=\s*"([^"]+)"', manifest.decode(), re.MULTILINE) if status == 200 else None
    if not match:
        problems.append(f"could not read rust-version from Cargo.toml at {release.tag} (HTTP {status})")
    elif match.group(1) != record.minimum_rust:
        problems.append(f"{release.tag} requires Rust {match.group(1)}, not {record.minimum_rust}. " + fix_hint("minimum_rust"))
    problems.extend(verify_prerelease(record))
    return problems


def verify_prerelease(record: Record) -> list[str]:
    problems = []
    releases = fetch_json(f"{API}/releases?per_page=30")
    newer = [
        item["tag_name"] for item in releases
        if not item.get("draft") and item.get("prerelease") and item["tag_name"].startswith("v")
        and _newer(item["tag_name"][1:], record.published.version)
    ]
    pre = record.prerelease
    if pre is None:
        if newer:
            print(f"release_docs: note: undocumented prerelease(s) newer than {record.published.tag}: {', '.join(newer)}")
        return problems
    if pre.tag not in {item["tag_name"] for item in releases if item.get("prerelease") and not item.get("draft")}:
        problems.append(f"[prerelease] {pre.tag} is not a published GitHub prerelease. " + fix_hint("[prerelease]"))
    return problems


def _newer(version: str, than: str) -> bool:
    try:
        return version_key(version) > version_key(than)
    except RecordError:
        return False


def verify_crates(record: Record) -> list[str]:
    version = record.published.version
    present, absent = [], []
    for crate in record.public_crates:
        status, _ = fetch(f"{CRATES}/{crate}/{version}")
        if status == 200:
            present.append(crate)
        elif status == 404:
            absent.append(crate)
        else:
            return [f"crates.io returned HTTP {status} for {crate} {version}; rerun later"]
    state = "complete" if not absent else "none" if not present else "partial"
    if state != record.crates_io or (state == "partial" and sorted(absent) != sorted(record.crates_io_missing)):
        detail = f"missing: {', '.join(absent)}" if absent else "all published"
        return [
            f"crates.io has {version} as {state} ({detail}); the record says {record.crates_io}"
            f"{' missing ' + ', '.join(record.crates_io_missing) if record.crates_io_missing else ''}. "
            + fix_hint("crates_io and crates_io_missing")
        ]
    early = [
        crate for crate in record.crates_io_next_release
        if fetch(f"{CRATES}/{crate}/{version}")[0] == 200
    ]
    if early:
        return [f"crates.io already has {version} of {', '.join(early)}. " + fix_hint("crates_io_next_release")]
    return []


def verify_published(record: Record, assets: list[str]) -> None:
    problems = verify_github(record, assets) + verify_crates(record)
    if problems:
        raise RecordError("published release check failed:\n  - " + "\n  - ".join(problems))
    print(
        f"release_docs: {record.published.tag} matches GitHub ({len(assets)} documented assets) "
        f"and crates.io ({record.crates_io}, {len(record.public_crates)} packages)"
    )
