# Fabric connectors status

## 1. goTenna baseline

Ported the Linux Rust backend into `gotenna-connector` with the pyGT MIT
notice. Battery state starts unknown and reports only the raw value after a
reading. Tests generate their own synthetic identities, coordinates, and
protocol data. The raw command path rejects queue advance so it cannot
bypass durable receive processing. The repository carries EPL-2.0 OR GPL-2.0-or-later from owner commit
`gotenna-connector:5174a4c`.

Commit `gotenna-connector:2b818027f7ab88fc77a4e632a3a46338e6e78064`.

Exported the exact staged tree via `git archive "$(git write-tree)"` into an
empty working directory within the connector's ignored `target/`. This exercised
the contents a clean clone would contain without creating another clone.

In that export, with `TMPDIR` and `CARGO_TARGET_DIR` under the connector's
`target/clean-tree-proof/` and
`CC=/usr/bin/gcc CXX=/usr/bin/g++ CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/usr/bin/gcc`:

- `cargo build --locked --offline` passed.
- `cargo test --locked --offline` passed, 22 tests with zero failures.
- The initial build with the default linker failed when its Zig wrapper tried
  to write to the read-only `~/.cache/zig/tmp` directory.

Radio operation and battery calibration remain unverified. Step 4 verifies
the durable recovery marker with fixtures. Radio-connected process death is
part of the hardware check.

## 2. Daemon connector host

Commit `Fabric:004374ded2e716d68ee365a9be6244b3db2de77f`.

Added opt-in `connectors` configuration and a daemon-owned child supervisor.
It parses commands with the existing pipe parser, passes
`FABRIC_CONNECTOR_SOCKET`, and places the socket inside a directory with mode
`0700`. It verifies the describe reply before making capabilities available,
marks a crash unavailable before a delayed restart, and reaps children on
daemon shutdown. A connector that exits, times out, or drops the connection
before its describe reply gets the same delayed restart. Contract and
configuration failures still end supervision.

The host calls `GET /api/v1/describe` with `Host: connector` over the private
socket. The HTTP 200 JSON reply has these fields:

| Field | JSON type | Meaning |
| --- | --- | --- |
| `contract_version` | integer | `1` |
| `type` | string | Must match the configured connector type |
| `capabilities` | array of strings | Operations advertised by the connector |

With the same GCC overrides as Step 1, `TMPDIR=$PWD/target/t`, and
`CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0`,
the following proofs passed after local Unix sockets were enabled:

- `cargo test --locked --offline -p reticulumd --lib connectors::tests`: 8 passed.
- `cargo test --locked --offline -p reticulumd --lib connectors_are_opt_in_in_a_config_file`:
  1 passed. A file without the key gives an empty list. Omitting `enabled`
  leaves the connector disabled.

The prior sandbox run had four fixture failures before describe, each with
`could not connect to connector socket: Operation not permitted (os error 1)`.

## Fabric validation through Step 2

- `cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-unknown-linux-gnu` passed after completing the lockfile entries for the HTTP client feature. Before the entries were complete, Cargo returned `cannot update the lock file ... because --locked was passed to prevent this`.
- `cargo fmt --all -- --check` passed.
- `cargo clippy --locked --offline -p reticulumd --all-targets --all-features --no-deps -- -D warnings` passed.
- `cargo test --locked --offline -p reticulumd --test code_quality_issue_369` passed, one test with zero failures.
- `CARGO_NET_OFFLINE=true bash tools/scripts/check-boundaries.sh` returned `boundary checks: ok`.
- `CARGO_NET_OFFLINE=true bash tools/scripts/check-module-size.sh` returned `module-size checks: ok`.

## 3. MeshChat-compatible connector API

Commit `Fabric:c818433b8dbd02396eec11a95b9d13ed27550d7f`.

- `GET /api/fabric/v1/connectors` lists enabled connectors by name with their
  type, state, and capabilities. Available entries include
  `contract_version`. Unavailable entries have an empty capability list and
  a reason. Disabled entries are omitted.
- `GET|POST /api/fabric/v1/connectors/{name}/{path}` forwards the JSON request
  to `/api/v1/{path}` on the selected connector socket. It preserves the
  upstream HTTP status and JSON. Unknown names return HTTP 404, unavailable
  connectors return HTTP 503, and invalid replies return HTTP 502. The
  existing loopback origin policy applies. Request and response sizes are
  bounded.

`cargo test --locked --offline -p reticulumd --lib connectors::tests` passed
all 9 tests, including the API test through the fixture executable. The
fixture exercised listing, a forwarded GET, a forwarded POST with JSON and a
query, HTTP 404, and HTTP 503 after the child crashed.

`cargo test --locked --offline -p meshchat-api` passed all 44 tests. The first
attempt exposed a test that relied on the shared `SocketAddr` import moved
with the server code (`error[E0425]: cannot find type SocketAddr in this scope`).
The test now imports the type directly.

The fixture establishes the Fabric API contract. The goTenna implementation
and YARA client use that contract in later steps.

## 4. Linux goTenna connector

Commit `gotenna-connector:17d8d456c8c32f624266b2bc3f6ccef258f366d8`.

The connector binds the Fabric-provided Unix socket with mode `0600` inside
the owner-only directory. The describe capabilities are `discovery`,
`connect`, `disconnect`, `battery`, `shout.send`, and `shout.receive`.
The data directory can be set per connector. The connector uses one task
to serialize radio operations. The prototype web console and arbitrary
radio-command endpoint are absent from the connector.

Each queue advance requires durable message and attempt evidence. A per-radio
marker survives restart and blocks unattended retries after an unconfirmed
advance. Check Messages explicitly re-reads the queue head before recovery.
An advance requires a CRC-valid positive reply. Shout acceptance leaves
recipient delivery unconfirmed.

`cargo build --locked --offline`, `cargo test --locked --offline` (26 tests),
and `cargo clippy --locked --offline --all-targets -- -D warnings` passed in
the connector repository. HTTP tests used actual Unix sockets, and the test
build disabled BlueZ. Earlier local attempts caught module imports during
the split (E0425/E0412), a test socket path exceeding SUN_LEN, and two Clippy
findings. Corrected retries passed. Radio discovery, connection, battery
reading, Shout send and receive, and an active-radio restart remain unverified.

## 5. YARA native panel

Commit `YARA:33c3e0dcb5d8b22c87ed099ee63020c1026805de`.

YARA uses its existing daemon connection for the connector list and radio
requests. An available goTenna connector with the advertised capabilities
enables the Settings panel. The panel polls its snapshot while visible and
returns to Interfaces when its connector is lost or replaced. It shows raw
battery data, provides explicit Check Messages recovery, and requires HTTP
202 with the matching request ID before clearing a Shout draft. The
prototype console link was removed.

`cargo +1.99.1 test --locked --offline --manifest-path native/yara-rune/Cargo.toml`
passed 79 tests. Two existing live tests were ignored. Their messages were
`needs a running daemon: YARA_TEST_DAEMON_A (reads only)` and
`needs two running daemons: YARA_TEST_DAEMON_A/B and YARA_TEST_PEER_A/B`.
The socket fixture accepted a regular daemon request and Shout requests on
one TCP connection, including a negative test for HTTP 200 in place of 202.
`git grep -n '8766'` returned no matches.

The YARA worktree selected Rust 1.88 by default, which rejected
`ordered-float@5.5.1` and `uuid@1.29.3` due to their minimum Rust versions.
With Rust 1.99.1, `alsa-sys` reported `Package 'alsa' not found`. Tests used
`PKG_CONFIG_PATH=$PWD/native/yara-rune/target/alsa-runtime/lib/pkgconfig`, with
a local pkg-config entry and link to the installed ALSA 1.2.15.3 runtime.
One intermediate fixture assertion selected a pending GET by prefix and
failed. The test now matches the capability-list request exactly.

`git apply --check <YARA checkout>/patches/*.patch`
passed on the Fabric connector branch. The original peer-names patch
failed because its chat and control hunks overlapped upstream icon and
aspect changes. Its updated context was also verified with
`GIT_INDEX_FILE=... git apply --cached --check` against YARA's current
workflow pin `99fc770e83ed56eec81a23d8b4b864fe2cfde80e` and the Fabric
branch base `f7d3935ec`. The YARA workflow pin remains at its published
revision. The owner will update it after Fabric merges. The panel was
verified with headless rendering and fixtures. Physical-radio operation
and live YARA use remain unverified.

## 6. Software cutover

- `cargo tree --locked --offline -p reticulumd` passed a dependency scan for
  `bluer` and goTenna crates with zero matches.
- `cargo test --locked --offline -p reticulumd --test connector_default_startup`
  passed. The compiled daemon reached Unix RPC readiness with the default
  configuration, had no children, exited cleanly on SIGTERM, and never ran
  the fake goTenna executable.

The final Fabric checks passed:

- `cargo fmt --all -- --check`
- `cargo clippy --locked --offline -p reticulumd -p meshchat-api --all-targets --all-features --no-deps -- -D warnings`
- `cargo test --locked --offline -p reticulumd --test code_quality_issue_369`
- `cargo test --locked --offline -p reticulumd --lib --test config` (43 library tests and 123 config tests)
- `CARGO_NET_OFFLINE=true bash tools/scripts/check-boundaries.sh`
- `CARGO_NET_OFFLINE=true bash tools/scripts/check-module-size.sh`

The full Fabric workspace suite was skipped. Required software proofs use
local fixtures. The owner will run physical discovery, connection, battery,
Shout send and receive, and an active-radio restart. Battery calibration
requires a measured mapping.

The software shutdown proof covers SIGTERM. A forced daemon exit such as
SIGKILL can orphan the connector because the daemon cannot run child cleanup.
An orphan can retain the BlueZ link. The idle connector gives disconnect up
to two seconds inside the daemon's three-second grace. A restart during
radio work remains unverified.
