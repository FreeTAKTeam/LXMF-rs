# Fabric — Communication infrastructure in Rust

[![Latest release](https://img.shields.io/github/v/release/FreeTAKTeam/LXMF-rs?sort=semver)](https://github.com/FreeTAKTeam/LXMF-rs/releases/latest)
[![Crates.io](https://img.shields.io/crates/v/lxmf)](https://crates.io/crates/lxmf)
[![Documentation](https://docs.rs/lxmf/badge.svg)](https://docs.rs/lxmf)
[![License](https://img.shields.io/badge/license-EPL--2.0-blue.svg)](LICENSE)
[![Ask DeepWiki](https://deepwiki.com/badge.svg)](https://deepwiki.com/FreeTAKTeam/LXMF-rs)

**Fabric** is FreeTAKTeam's reusable communication infrastructure for
R3AKT and other applications. It provides communication capabilities without
owning application workflows, user experience, or business semantics.

Fabric's current implementation is the Rust
[Reticulum](https://reticulum.network/) networking stack and
[LXMF](https://github.com/markqvist/LXMF) messaging stack, formerly presented
under the project name **LXMF-rs**. The workspace provides reusable libraries,
a typed SDK, host daemons, command-line tools, and embedded/FFI surfaces.
Existing crate names, binaries, protocols, public APIs, and releases are
unchanged. See [Fabric's purpose, current scope, and boundaries](docs/fabric.md).

On top of the network and messages, Fabric adds a layer of its own:
**[Reticulum Distributed Objects (RDO)](#reticulum-distributed-objects-rdo)**,
shared information in which every object has an address and one owner.

A distinct, high-speed IP publish/subscribe capability is planned, but is not
part of the currently shipped Reticulum/LXMF implementation.

## Reticulum Distributed Objects (RDO)

Reticulum moves packets and LXMF delivers messages. **RDO lets applications
share objects**, such as a vehicle, a mission or a sensor, and the relationships
between them, without a central server.

**RDO is unique to Fabric.** Python Reticulum and LXMF have no such layer, and we
found none in the other Reticulum implementations we checked in December 2026.
It runs over ordinary Reticulum Links and does not change the network protocol.

- **Every object has its own identity.** Each one has its own Reticulum Identity
  and Destination. Its address is all another node needs to look it up.
- **One owner, signed changes.** Only the owner can commit a change, and every
  revision is signed. Other nodes can propose one, and the owner's policy decides.
- **Copies you can check.** Anyone can verify a record against the object's
  address, even if it came from another node while the owner is offline. That
  proves who signed it, not that it is the latest revision.
- **Relationships are objects too.** Each has a type, optional roles for its two
  ends, and an owner, who need not own either end. Two objects can have
  several. A node can be asked which relationships name an object.
- **Ready to build on.** The Rust library includes batch reads, safe retries,
  signed withdrawals, and storage in memory or SQLite.

**Status: draft.** The [RDO specification](https://github.com/FreeTAKTeam/ReticulumDistributedObject)
is at Draft 0.4. Its wire format can still change between releases, so update all
nodes of an RDO network together. The implementation, `rdo-core`, is a library in
this repository: it is not on crates.io, and `reticulumd` and the SDK do not
expose it yet. Add it as a Git dependency on a release tag. Reads, changes and
batch reads are tested against Python Reticulum 1.6.2; relationship lookup and
withdrawal are tested between Fabric nodes only.

Start with the [`rdo-core` guide](docs/rpp/rdo-core.md), or run a whole object
graph on one machine with the [network test](docs/runbooks/rdo-graph-network-test.md).

## Install

<!-- release:install:start -->
<!-- Generated from docs/releases/release-record.toml by tools/scripts/release_docs.py; edit the record, not this section. -->
Fabric **v0.23.0** is the latest release, published 2026-12-29 ([release page](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.23.0), [release notes](docs/release-notes-v0.23.0.md)). Download the archive for your platform with `SHA256SUMS.txt`, verify it, and extract it. On Linux x86-64:

```bash
curl -fLO https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.23.0/fabric_0.23.0_linux-x86_64.tar.gz
curl -fLO https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.23.0/SHA256SUMS.txt
sha256sum --check --ignore-missing SHA256SUMS.txt
mkdir fabric && tar -xzf fabric_0.23.0_linux-x86_64.tar.gz -C fabric && cd fabric
./bin/reticulumd --help
```

macOS and Windows archives, Debian/RPM packages and the MSI installer are listed in [Getting started](docs/getting-started.md#install-a-release).

Rust applications depend on the published crates:

```toml
[dependencies]
lxmf = "0.23.0"
reticulum-rs = "0.23.0"
```
<!-- release:install:end -->

## Send a first message

From the extracted release directory, this starts two local nodes joined over
TCP, sends an LXMF message from node B to node A, and confirms delivery:

<!-- first-delivery:start -->
```bash
mkdir -p node-a node-b
printf '[[interfaces]]\ntype = "tcp_server"\nenabled = true\nname = "node-a"\nhost = "127.0.0.1"\nport = 48242\n' > node-a/config.toml
printf '[[interfaces]]\ntype = "tcp_client"\nenabled = true\nname = "to-node-a"\nhost = "127.0.0.1"\nport = 48242\n' > node-b/config.toml

# Each daemon prints its LXMF delivery destination hash at startup.
./bin/reticulumd --config node-a/config.toml --identity node-a/identity --db node-a/node.db \
  --rpc-unix /tmp/fabric-node-a.sock --announce-interval-secs 5 > node-a/daemon.log 2>&1 &
NODE_A_PID=$!
./bin/reticulumd --config node-b/config.toml --identity node-b/identity --db node-b/node.db \
  --rpc-unix /tmp/fabric-node-b.sock --announce-interval-secs 5 > node-b/daemon.log 2>&1 &
NODE_B_PID=$!
sleep 10
NODE_A=$(sed -n 's/.*delivery destination hash=//p' node-a/daemon.log)
NODE_B=$(sed -n 's/.*delivery destination hash=//p' node-b/daemon.log)

./bin/lxmf --rpc unix:/tmp/fabric-node-a.sock start
./bin/lxmf --rpc unix:/tmp/fabric-node-b.sock start
MESSAGE_ID=$(./bin/lxmf --rpc unix:/tmp/fabric-node-b.sock --output json send \
  --source "$NODE_B" --destination "$NODE_A" --content "hello from node B" \
  | sed -n 's/.*"message_id":"\([^"]*\)".*/\1/p')
sleep 5

# Node B reports "state":"delivered"; node A shows the received content.
./bin/lxmf --rpc unix:/tmp/fabric-node-b.sock status --message-id "$MESSAGE_ID"
./bin/lxmf --rpc unix:/tmp/fabric-node-a.sock --output json poll --max 64 \
  | grep -o '"content":"hello from node B"'

kill "$NODE_A_PID" "$NODE_B_PID"
```
<!-- first-delivery:end -->

A queued or accepted message is not a delivery: check `status` or the event
stream. `tools/scripts/first_delivery_smoke.sh` runs this exact block against
release binaries. The [two-peer demo](examples/two-peer-demo/README.md) runs the
same exchange in a disposable directory and adds offline recovery and a
standalone Rust consumer. For SDK clients and the ZeroMQ backend, continue with the
[SDK quickstart](docs/sdk/quickstart.md) and [checked examples](docs/examples.md).

## Build from source

Bootstrap a source checkout and run the local daemon:

```bash
make bootstrap
cargo run -p reticulumd --bin reticulumd
```

In another terminal, inspect the available tools:

```bash
cargo run -p lxmf-cli --bin lxmf -- --help
cargo run -p rns-tools --bin rnstatus-rs -- --help
```

See [Getting started](docs/getting-started.md) for component crates, build
options and additional run commands.

## Current status

<!-- release:status:start -->
<!-- Generated from docs/releases/release-record.toml by tools/scripts/release_docs.py; edit the record, not this section. -->
The latest release is Fabric v0.23.0, published 2026-12-29; all 22 public packages are published on crates.io at `0.23.0`. It requires Rust 1.89 or newer. It accepts RPP requests from a clock that is up to 60 seconds ahead and reports a refused download as refused, without claiming full parity with RNS 1.6.2 or LXMF 1.3.2. See the [v0.23.0 release notes](docs/release-notes-v0.23.0.md) and the [release page](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.23.0) for downloads and qualification limits.

`main` carries changes merged after v0.23.0; they are unreleased until the next version. Source builds of `main` require Rust 1.89 or newer; use the `v0.23.0` tag to reproduce published artifacts.

The canonical release reference remains Python Reticulum 1.5.2 at `ea98db4f53dcf0defc0e71a16e60d28b1229c4e6`, with Python LXMF 0.9.6 at `727830cefda83d9c6e3982b48675425f3f988f9c`. `main` also runs against Python Reticulum 1.6.2 at `88bbf939a8e2a3b61f2504d011cfd685c9de290c` and Python LXMF 1.3.2 at `15ca16fc37e7992cbc6c18cc936479befebad91c` for stamp and tunnel-synthesis cases (#818); this does not claim full parity with those versions.
<!-- release:status:end -->

The separate Reticulum 1.5.5 feature update has a
[scoped delta ledger](docs/status/rns-1.5.5-delta.md); it does not establish
full forward behavioral parity.

| Area | Current position |
| --- | --- |
| Python callable inventory | 1,857 applicable entries complete, 0 partial, 0 unmapped, and 1 provenance-backed not-applicable entry |
| Reticulum software parity | 1,655 mapped callables complete against the pinned baseline; forward behavioral coverage remains separate |
| LXMF software parity | 202 mapped callables and all seven tracked software scenarios complete |
| Rust/Python interoperability | Direct, link, channel, paper, propagation, and daemon scenarios exercised against pinned references |
| Independent interoperability | Versioned rns-rs and supported-subset Reticulum-Go reports are attached to `v0.14.0`; known peer divergences remain explicit |
| Real-world interoperability | Bounded field evidence exists for REM on physical RNode/LoRa, two-phone TCP, Sideband phone HIL, Columba bidirectional direct LXMF, and live RCH paths; see [real-world interoperability evidence](docs/status/real-world-interoperability.md) |
| Remaining operational matrix | Permanent HIL, the full declared hardware/platform matrix, public-network rows, long soak, and current-release client reruns remain separate from the completed software-parity result |

Read the [current roadmap](docs/status/current-roadmap.md) for the authoritative
project posture, the [v0.14.0 migration guide](docs/migrations/v0.14.0-zmq.md),
and the [Reticulum](docs/status/reticulum-parity-matrix.md) and
[LXMF](docs/status/lxmf-parity-matrix.md) parity matrices for row-level detail.

Physical and simulated HIL results, with their freshness and exact builds, are
published in the [hardware validation summary](docs/status/hardware-validation.md).

<!-- performance-summary:start -->
## Measured performance

Dataset: `main-2026-11-01` at `c59f35f62fb3196eeb391c943b840f0ad53ca2f3`; Python Reticulum `ea98db4f53dc` and LXMF `727830cefda8`.

| Matched workload | Rust p50 | Python p50 | Rust/Python |
|---|---:|---:|---:|
| LXMF message decode + verify | 33.00 us | 89.44 us | 2.71x |
| LXMF message encode + sign | 13.83 us | 37.22 us | 2.69x |
| LXMF large message decode + verify | 36.59 us | 94.59 us | 2.59x |
| LXMF large message encode + sign | 21.18 us | 45.26 us | 2.14x |

These are matched-workload comparisons, not a claim of whole-system superiority. See [methodology, complete results, variability, and limitations](docs/performance.md).
<!-- performance-summary:end -->

## Start here

| Goal | Documentation |
| --- | --- |
| See an encrypted delivery, receipt and offline recovery in five minutes, without a Rust toolchain | [Two-peer demo](examples/two-peer-demo/README.md) |
| Install, build, or run the tools | [Getting started](docs/getting-started.md) |
| Integrate the Rust SDK | [SDK guide](docs/sdk/README.md) and [quickstart](docs/sdk/quickstart.md) |
| Share objects and relationships between nodes (draft) | [`rdo-core` guide](docs/rpp/rdo-core.md) and [RDO specification](https://github.com/FreeTAKTeam/ReticulumDistributedObject) |
| Find the three main applications and their binaries | [Application and binary table](docs/project-layout.md#applications-and-binaries) |
| Understand the crates and dependency boundaries | [Workspace and package guide](docs/project-layout.md) |
| Deploy a daemon | [`lxmd` systemd guide](docs/runbooks/lxmd-systemd.md) or [`reticulumd` operations](docs/runbooks/reticulumd-operational-deployment.md) |
| Try the development MeshChat Rust POC | [MeshChat API runbook](docs/runbooks/meshchat-api.md) and [pinned application contract](docs/contracts/meshchat/README.md) |
| Review compatibility claims | [Compatibility contract](docs/contracts/compatibility-contract.md) and [current roadmap](docs/status/current-roadmap.md) |
| Contribute | [Contributor guide](CONTRIBUTING.md) and [checked examples](docs/examples.md) |
| Browse all maintained documentation | [Documentation map](docs/README.md) |

## Main packages

| Package group | Purpose | Links |
| --- | --- | --- |
| `lxmf`, `lxmf-sdk`, `lxmf-wire` | LXMF wire types and high-level client APIs | [crates.io](https://crates.io/crates/lxmf), [docs.rs](https://docs.rs/lxmf), [SDK guide](docs/sdk/README.md) |
| `reticulum-rs`, `reticulum-rs-core`, `reticulum-rs-transport`, `reticulum-rs-rpc` | Reticulum primitives, transport, interfaces, resources, and RPC | [crates.io](https://crates.io/crates/reticulum-rs), [docs.rs](https://docs.rs/reticulum-rs), [API overview](docs/lxmf-rs-api.md) |
| `rdo-core` | Reticulum Distributed Objects: owned, signed objects and relationships (draft, not on crates.io) | [Guide](docs/rpp/rdo-core.md), [specification](https://github.com/FreeTAKTeam/ReticulumDistributedObject) |
| Main applications | `lxmf-cli` for LXMF client and daemon workflows; `reticulumd` for the Reticulum daemon and interchange service; `rns-tools` for Reticulum utilities | [Application and binary table](docs/project-layout.md#applications-and-binaries), [CLI reference](docs/lxmf-cli.md), [examples](docs/examples.md) |
| `meshchat-api` | Opt-in local MeshChat HTTP/WebSocket adapter for the development POC | [Runbook](docs/runbooks/meshchat-api.md) |
| Embedded crates | Constrained-device, managed-runtime, mini-node, and C ABI integration | [Package guide](docs/project-layout.md#embedded-libraries), [FFI guide](crates/libs/rns-embedded-ffi/README.md) |

Embedded portability varies by crate. `reticulum-rs-core` builds for bare-metal
`no_std` targets with `--no-default-features --features alloc`, verified in CI
against `thumbv7em-none-eabi` ([#676](https://github.com/FreeTAKTeam/LXMF-rs/issues/676));
the embedding application supplies its own RNG and clock. `lxmf-wire` still
requires the Rust standard library, even with `--no-default-features --features
alloc`; its `std` and `alloc` feature names do not guarantee bare-metal support.
Full `no_std` + `alloc` support for that path is deferred pending maintainer
capacity or contributor help ([#646](https://github.com/FreeTAKTeam/LXMF-rs/issues/646)). See the
[capability audit](docs/contracts/sdk-v2-feature-matrix.md#no_std--alloc-capability-audit)
for crate-specific limits.

The complete workspace inventory and dependency-boundary rules live in the
[workspace and package guide](docs/project-layout.md). The root
[`Cargo.toml`](Cargo.toml) remains the source of truth for active members.

## Validation

Use focused checks while developing and broaden them as the change requires:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --no-deps -- -D warnings
cargo test --workspace --tests
tools/scripts/check-boundaries.sh
```

Release-facing changes should also pass:

```bash
cargo run -p xtask -- architecture-checks
cargo xtask release-check
```

See the [release-readiness runbook](docs/runbooks/release-readiness.md) for the
full gate and evidence boundaries.

## Evidence and project policy

- [Current roadmap and parity posture](docs/status/current-roadmap.md)
- [Reticulum parity matrix](docs/status/reticulum-parity-matrix.md)
- [LXMF parity matrix](docs/status/lxmf-parity-matrix.md)
- [Independent implementation evidence](docs/interop/README.md)
- [Performance methodology and results](docs/performance.md)
- [v0.14.0 performance dashboard](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.14.0/lxmf-rs-performance.html) (superseded: measured before Rust and Python did matched work, so it overstates Rust)
- [Support and LTS policy](docs/contracts/support-policy.md)
- [Security policy](SECURITY.md)
- [Our position on independent Reticulum implementations and AI-assisted development](PROJECT_POSITION.md)

## License

Fabric independently implements the Reticulum and LXMF protocols. Their Python
reference implementations are the work of Mark Qvist; see the
[Reticulum](https://github.com/markqvist/Reticulum) and
[LXMF](https://github.com/markqvist/LXMF) projects.

Fabric's existing Rust implementation is distributed under the [Eclipse Public License 2.0](LICENSE).
The same file contains an explicit [GPL version 2 or later secondary-license
notice](LICENSE#L280); availability under that secondary license follows the conditions in
the EPL and that notice. Cargo records the existing arrangement as
`EPL-2.0 OR GPL-2.0-or-later`; the license text and notice govern its terms.
Vendored components retain their own licenses and attribution, including
[zeromq's MIT notice](vendor/zeromq/LICENSE.md).
