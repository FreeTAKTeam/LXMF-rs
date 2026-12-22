# HIL lab contract

lab.toml and the case files are the repository-owned description of the HIL
matrix. They contain profile capabilities and environment variable names only.
Physical identity material, serial paths, endpoints, firmware revisions, reset
hooks, and adapter commands stay on the runner host.
Use stable host-side identifiers there: Linux /dev/serial/by-id paths, an
explicit Windows COM mapping, fixed Bluetooth addresses/service UUIDs, and
fixed Android ADB serials.

Run the controller from the repository root:

    cargo xtask hil doctor --all
    cargo xtask hil list
    cargo xtask hil run --level pr --all
    cargo xtask hil run --level pr --all --case python-channel-interop
    cargo xtask hil run --level nightly --profile heltec
    cargo xtask hil report

`--case` selects existing case IDs and accepts repeated or comma-separated
values. Unknown IDs or cases outside the selected level/profile/suite fail
before any cases execute. Without `--case`, selection is unchanged. Verify
partitions all PR cases across isolated runners and validates their combined
evidence against this inventory before reporting `HIL PR level` as passing.

For a physical profile, the runner environment must provide the profile's
identity, endpoint, firmware version/hash, executor, and either a reset command or a
uhubctl hub/port mapping. RF profiles additionally require
HIL_RF_ENCLOSURE_CONFIRMED=true. Missing values produce BLOCKED evidence.
Nightly RF runs require a shielded enclosure or cabled path with attenuation
and dummy loads; do not use unattended open-air transmissions.
Set HIL_LOCK_PATH to the rack's shared lock location when more than one
runner can reach the same hardware; the controller also expires locks after
the configured lock_ttl_secs interval. Reset hooks and uhubctl power cycles
are bounded by the configured reset_timeout_secs value.

The profile executor command receives HIL_PROFILE_ID, HIL_CASE_ID,
HIL_SUITE, HIL_EXECUTION_LEVEL, HIL_RANDOM_SEED, HIL_ATTEMPT, and
HIL_EVIDENCE_DIR, the absolute path of the run's evidence directory.
It must return zero only after the protocol assertions and device checks have
completed; a non-zero exit is classified using the case's failure_class.
Only FAIL_LAB receives one retry. A protocol, assertion, or device failure
is never retried into a pass.

The first live acceptance run is the two-RNode path: discovery, link setup,
payload/resource transfer, forwarding, and reset/recovery. Keep the complete
matrix in the nightly and release reports even when a profile is BLOCKED while
its host is being provisioned.

## Public hardware validation summary

The nightly and release workflows publish a sanitized summary with
`tools/scripts/hil_publish.py`; the committed copy is
[docs/status/hardware-validation.md](../../docs/status/hardware-validation.md).
It reads result.json, firmware-manifest.json and two optional executor files
from each run artifact, and copies only allowlisted, pattern-checked fields.

An executor may report radio measurements for a case by writing
`$HIL_EVIDENCE_DIR/radio-metrics/$HIL_CASE_ID.json`:

    {
      "schema": "lxmf-rs-hil-radio-metrics-v1",
      "messages": {"sent": 100, "delivered": 98, "duplicates": 1},
      "latency_ms": {"p50": 820, "p95": 1900, "max": 2400},
      "reconnect": {"attempts": 2, "succeeded": 2},
      "radio_profile": {"region": "US915", "frequency_hz": 915000000,
                        "bandwidth_hz": 125000, "spreading_factor": 9,
                        "coding_rate": 5, "tx_power_dbm": 17},
      "firmware": {"version": "1.82", "sha256": "<64 hex characters>"},
      "device": {"model": "Heltec V3", "mcu": "ESP32-S3"}
    }

An `rnode-prepared-host-smoke.sh` report written under the same directory
(set `REPORT_PATH="$HIL_EVIDENCE_DIR/rnode-report.json"`) contributes only
its radio settings, platform, MCU and firmware version. Any other field,
including endpoints, ports, host names, paths, identities and locations, is
dropped. Raw per-profile nightly artifacts are kept for 14 days; artifacts of
a public repository are downloadable by signed-in users, so keep private
material on the runner host.

Refresh the committed summary after a nightly run with:

    python3 tools/scripts/hil_publish.py collect
