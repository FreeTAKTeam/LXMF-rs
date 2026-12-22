# Release qualification against RNS 1.6.2 / LXMF 1.3.2

This runbook answers one operator question: does a downloadable Fabric build
work with Python peers that enforce stamps? Tracking issue: #825. Protocol work
stays in #818 and #821; the intermittent `propagated_rust_to_python` failure is
#824.

## What is tested

- **Candidate:** the published `fabric_<version>_linux-x86_64.tar.gz`, checked
  against the release's `SHA256SUMS.txt` before anything runs. Its `bin/lxmd`
  and `bin/reticulumd` are run as shipped; nothing is rebuilt from source.
- **References:** Python RNS 1.6.2 (`88bbf939a8e2a3b61f2504d011cfd685c9de290c`)
  and LXMF 1.3.2 (`15ca16fc37e7992cbc6c18cc936479befebad91c`), with
  `[stamps] enforce_stamps = yes`. Each run checks both revisions.
- **Scenarios:** direct, opportunistic and propagated delivery in both
  directions, path discovery both ways, Link setup both ways, and a restart
  case. Every delivery case checks the exact payload; direct cases also check
  the delivered receipt. The restart case delivers to Python, restarts the
  Rust lxmd on the same storage, delivers again with no new Python announce,
  and checks that both messages carry a stamp valid at the cost Python announced.
  The full list is `DAEMON_SCENARIOS` in
  `tools/scripts/fabric_release_qualification.py`.
- **Not claimed:** the Rust tools (`rnx`, `rnsd`) and the embedded crates are
  listed as `unsupported` until #821 items 1 and 3 land. The report names the
  remaining exclusions.

Each scenario runs in its own job, so one failure cannot hide another. A
scenario with no result is reported as `skipped`, never as a pass.

## Run it for a release

1. Publish the release as usual (`docs/RELEASING.md`).
2. Run **Actions → Fabric release qualification → Run workflow** with the tag,
   and `attach_to_release` set when the result should go on the release page.
3. The `Qualification report` job writes the table to the job summary and to
   `fabric-release-qualification.md` / `.json`. The verdict is `qualified` only
   when every supported scenario passed against the published archive.
4. Link the report from the release notes. Do not describe a release as
   qualified from a source build or from the pull-request run, which tests a
   CI-built archive and says so in its verdict.

## Run one scenario locally

```bash
python3 tools/scripts/fabric_release_qualification.py verify-artifact \
  --archive fabric_<version>_linux-x86_64.tar.gz --sums SHA256SUMS.txt \
  --extract-to candidate --output provenance.json --origin release --release-tag v<version>
python3 tools/scripts/fabric_release_qualification.py run \
  --scenario restart_direct_rust_to_python --bin-dir candidate/bin \
  --rns-repo ../Reticulum --lxmf-repo ../LXMF --output target/qualification/restart
```

`RUST_BIN_DIR` is what makes `tools/scripts/python-lxmd-rust-lxmd-smoke.sh`
use the candidate's binaries instead of building the workspace.
