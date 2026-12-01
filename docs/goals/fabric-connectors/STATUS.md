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

Radio operation and battery calibration remain unverified. Step 4 still needs
to verify explicit queue recovery after a process death or unconfirmed advance.

## 2. Daemon connector host

Added opt-in `connectors` configuration and a daemon-owned child supervisor.
It parses commands with the existing pipe parser, passes
`FABRIC_CONNECTOR_SOCKET`, and places the socket inside a directory with mode
`0700`. It verifies the describe reply before making capabilities available,
marks a crash unavailable before a delayed restart, and reaps children on
daemon shutdown.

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
