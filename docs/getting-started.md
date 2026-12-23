# Getting Started

This guide covers the shortest supported paths for installing Fabric's
existing Reticulum/LXMF toolchain, building a checkout, running the host tools,
and adding the Rust libraries to
an application.

## Install a release

<!-- release:install:start -->
<!-- Generated from docs/releases/release-record.toml by tools/scripts/release_docs.py; edit the record, not this section. -->
The latest release is [v0.20.0](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.20.0), published 2026-12-23. Download the asset for your platform and `SHA256SUMS.txt` from the release page, and verify the checksum before extracting or installing it.

| Platform | Archive | Packages |
| --- | --- | --- |
| Linux x86_64 (musl) | [`fabric_0.20.0_linux-x86_64.tar.gz`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_linux-x86_64.tar.gz) | [`fabric_0.20.0_amd64.deb`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_amd64.deb), [`fabric_0.20.0_amd64.rpm`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_amd64.rpm) |
| Linux aarch64 (musl) | [`fabric_0.20.0_linux-aarch64.tar.gz`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_linux-aarch64.tar.gz) | [`fabric_0.20.0_arm64.deb`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_arm64.deb), [`fabric_0.20.0_arm64.rpm`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_arm64.rpm) |
| Linux armv7 (musleabihf) | [`fabric_0.20.0_linux-armv7.tar.gz`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_linux-armv7.tar.gz) | [`fabric_0.20.0_armhf.deb`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_armhf.deb), [`fabric_0.20.0_armhf.rpm`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_armhf.rpm) |
| Windows x86_64 | [`fabric_0.20.0_windows-x86_64.zip`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_windows-x86_64.zip) | [`fabric_0.20.0_x64.msi`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_x64.msi) |
| macOS x86_64 | [`fabric_0.20.0_macos-x86_64.tar.gz`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_macos-x86_64.tar.gz) | - |
| macOS aarch64 | [`fabric_0.20.0_macos-aarch64.tar.gz`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_macos-aarch64.tar.gz) | - |
| macOS universal | [`fabric_0.20.0_macos-universal.tar.gz`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_macos-universal.tar.gz) | - |

On Linux x86-64:

```bash
curl -fLO https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric_0.20.0_linux-x86_64.tar.gz
curl -fLO https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/SHA256SUMS.txt
sha256sum --check --ignore-missing SHA256SUMS.txt
mkdir fabric && tar -xzf fabric_0.20.0_linux-x86_64.tar.gz -C fabric && cd fabric
./bin/reticulumd --help
```

The macOS archives are built by a separate workflow and can appear on the release page later than the other assets. On macOS, compare the archive's line in `SHA256SUMS-macos.txt` with `shasum -a 256 <archive>`. Release claims and evidence boundaries are in the [v0.20.0 release notes](release-notes-v0.20.0.md). The [latest release page](https://github.com/FreeTAKTeam/LXMF-rs/releases/latest) always points at the newest stable release.
<!-- release:install:end -->

## Build from source

The workspace requires Rust 1.89 or newer; `rust-toolchain.toml` selects
stable with `rustfmt` and `clippy`. The bootstrap helper checks the
Rust toolchains, installs the repository's Cargo tools, fetches locked
dependencies, and runs a formatting smoke check:

```bash
git clone https://github.com/FreeTAKTeam/LXMF-rs.git
cd LXMF-rs
make bootstrap
```

The direct script form is:

```bash
./tools/scripts/bootstrap-dev.sh
```

To inspect an existing environment without installing tools or running the
smoke check:

```bash
./tools/scripts/bootstrap-dev.sh --check --skip-smoke
```

Build the user-facing host tools with:

```bash
cargo build --locked --release -p lxmf-cli -p reticulumd -p rns-tools
```

<!-- release:source-pin:start -->
<!-- Generated from docs/releases/release-record.toml by tools/scripts/release_docs.py; edit the record, not this section. -->
The commands above build the current checkout. To reproduce v0.20.0, run `git switch --detach v0.20.0` in a clean checkout before building. Do not replace a checkout containing local work without preserving that work first.
<!-- release:source-pin:end -->

## Run locally

Start `reticulumd` on its default local Unix RPC endpoint:

```bash
cargo run -p reticulumd --bin reticulumd
```

Useful command entry points include:

```bash
cargo run -p lxmf-cli --bin lxmf -- --help
cargo run -p lxmf-cli --bin lxmd -- --help
cargo run -p rns-tools --bin rnsd -- --help
cargo run -p rns-tools --bin rnstatus-rs -- --help
cargo run -p rns-tools --bin rnx -- --help
```

For SDK desktop/service integrations, the preferred typed ZeroMQ backend is
included by default. Enable its listener explicitly:

```bash
cargo run -p reticulumd --bin reticulumd -- \
  --zmq-rpc-endpoint tcp://127.0.0.1:9100
```

Continue with the [SDK quickstart](sdk/quickstart.md) for client configuration.
The [v0.14.0 migration guide](migrations/v0.14.0-zmq.md) covers the separately
enabled durable broker and its persistent-storage requirements.

### Optional `rngit` WebP conversion

`rngit` can convert image media to WebP while serving pages, but the Rust
package does not bundle or require a native image converter. Install one of
these executables and make it available on `PATH` to enable conversion:

- ImageMagick 7: `magick`
- ImageMagick 6: `convert`
- GraphicsMagick: `gm`
- FFmpeg: `ffmpeg`
- Libav: `avconv`

Without a converter, with `RNGIT_MEDIA_BACKEND` set to an unavailable backend,
or when conversion fails, `rngit` serves the original media bytes. Select a
specific backend by setting `RNGIT_MEDIA_BACKEND` to one of the executable
names above; automatic selection follows the built-in preference order. Use
`--no-media-conversion` to disable conversion. `--media-quality` (default 85)
and `--media-max-dimension` configure the WebP output. Conversion is bounded to
8 seconds and converted output is capped at 32 MiB.

For the complete command options, run `cargo run -p rns-tools --bin rngit --
--help`.

For a working daemon-and-client flow, continue with the
[checked examples](examples.md). For production operation, use the
[`reticulumd` deployment runbook](runbooks/reticulumd-operational-deployment.md)
or the [`lxmd` systemd guide](runbooks/lxmd-systemd.md).

## Add the Rust libraries

<!-- release:dependencies:start -->
<!-- Generated from docs/releases/release-record.toml by tools/scripts/release_docs.py; edit the record, not this section. -->
The umbrella crates provide the simplest dependency surface:

```toml
[dependencies]
lxmf = "0.20.0"
reticulum-rs = "0.20.0"
```

Applications that need narrower features can depend on component crates:

```toml
[dependencies]
lxmf-sdk = "0.20.0"
lxmf-wire = "0.20.0"
reticulum-rs-core = "0.20.0"
reticulum-rs-transport = "0.20.0"
reticulum-rs-rpc = "0.20.0"
```
<!-- release:dependencies:end -->

Use the [SDK quickstart](sdk/quickstart.md) for a minimal client, the
[SDK guide](sdk/README.md) for lifecycle and backend choices, and the
[workspace guide](project-layout.md) for package responsibilities.

## Validate a checkout

Start with the checks closest to your change:

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace --tests
cargo clippy --workspace --all-targets --all-features --no-deps -- -D warnings
tools/scripts/check-boundaries.sh
```

The repository also provides consolidated gates:

```bash
cargo xtask ci
cargo run -p xtask -- architecture-checks
cargo xtask release-check
```

Read the [contributor guide](../CONTRIBUTING.md) before submitting changes and
the [release-readiness runbook](runbooks/release-readiness.md) before treating
local results as release evidence.

## Next steps

- [SDK integration guide](sdk/README.md)
- [CLI quick reference](lxmf-cli.md)
- [Workspace and package guide](project-layout.md)
- [Current project status](status/current-roadmap.md)
- [Complete documentation map](README.md)
