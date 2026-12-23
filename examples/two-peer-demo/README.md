# Five-minute two-peer demo

See Fabric send an encrypted LXMF message, return a delivery receipt and
recover a message queued while the receiver was offline. You need no radio
hardware, no external network infrastructure and no Rust toolchain: the demo
downloads the published release binaries, checks them against
`SHA256SUMS.txt` and runs two peers on the loopback interface.

## Run it

From a checkout:

```bash
examples/two-peer-demo/fabric-demo.sh
```

Without a checkout, download the script first:

```bash
curl -fsSLO https://raw.githubusercontent.com/FreeTAKTeam/LXMF-rs/main/examples/two-peer-demo/fabric-demo.sh
bash fabric-demo.sh
```

A passing run takes about half a minute and ends like this:

```text
[   0.7s] downloading fabric_0.19.0_linux-x86_64.tar.gz
[   2.1s] checksum verified; binaries in a temporary directory
[   2.4s] receiver 99598fa8... listening on 127.0.0.1:44841; sender 8085cf27...
[   8.3s] sender has a path to the receiver
[  10.9s] online delivery: delivered in 376 ms, mode direct/link-packet, duplicates 0, encryption Curve25519
[  10.9s] stopping the receiver
[  14.0s] second message queued; not delivered while the receiver is offline (state unknown)
[  14.0s] restarting the receiver with the same identity and storage
[  24.1s] offline recovery: delivered in 10087 ms, mode direct/link-packet, duplicates 0, encryption Curve25519
[  24.1s] PASS: encrypted message, delivery receipt and offline recovery verified
```

## What it checks

1. **Isolated peers.** Two `reticulumd` daemons start in a new temporary
   directory, each with a freshly generated identity, its own database and a
   Unix RPC socket. The receiver listens on a random free loopback TCP port
   and the sender connects to it. `HOME` and the XDG directories point into
   the temporary directory, so your own Reticulum or LXMF configuration is
   never read or changed.
2. **Encrypted delivery with a receipt.** The sender waits for the receiver's
   announce, sends a message by direct delivery and polls until `lxmf status`
   reports `delivered`. The receiver's event stream must contain the message
   exactly once, marked as transport-encrypted.
3. **Offline recovery.** The demo stops the receiver, sends a second message,
   checks that it is not reported as delivered while the receiver is down,
   restarts the receiver with the same identity and storage, and waits for
   the queued message to be delivered exactly once.

For each delivery it reports the time (from sending, and for the recovery
step from the receiver's restart), the delivery mode from the sender's
receipt (`method/delivery_kind`), the duplicate count and the transport
encryption. `--report FILE` also writes these as JSON
(`fabric-two-peer-demo-v1`).

The demo exits with status 0 when every check passed and 1 when a check
failed or a step timed out (`--timeout SECS`, default 60 s per step); on a
failure it prints the end of both daemon logs. In every case, including
Ctrl-C, it stops both peers and deletes the temporary directory.

Use `--release 0.19.0` to pin a release, or `--bin-dir DIR` to run binaries
you already have, such as the `bin/` directory of an extracted archive or
`target/release` after `cargo build --release -p reticulumd -p lxmf-cli`.

## Supported platforms

| Platform | Release archive | Checked in CI |
| --- | --- | --- |
| Linux x86_64 | `linux-x86_64` | yes, daily and on every release |
| Linux aarch64 | `linux-aarch64` | yes, daily and on every release |
| macOS arm64 | `macos-aarch64` | yes, daily and on every release |
| Linux armv7 | `linux-armv7` | no runner; expected to work |
| macOS x86_64 | `macos-x86_64` | no runner; expected to work |
| Windows | - | not supported: the daemons' local RPC uses Unix sockets; WSL is untested |

The host needs bash 3.2 or newer, `curl`, `perl` (for its core `JSON::PP`
module) and `sha256sum` or `shasum`. All of these come with current Linux
distributions and macOS.

## Use it from Rust

[`consumer/`](consumer) is a minimal application outside the Fabric workspace
that depends on the published `lxmf-sdk` crate. It sends one message through a
running daemon and waits for the delivery event. Keep the demo's peers up with
`--hold`; the demo prints the three environment variables to set:

```bash
examples/two-peer-demo/fabric-demo.sh --hold
# in another terminal, with the exports the demo printed:
cargo run --manifest-path examples/two-peer-demo/consumer/Cargo.toml
```

```text
accepted message_id=sdk-...
delivered message_id=sdk-...
```

Acceptance only means the daemon queued the message; the program reports
success only when the daemon reports it delivered. Building it needs Rust 1.89
or newer.

## Next steps

- [SDK quickstart](../../docs/sdk/quickstart.md) and the
  [SDK guide](../../docs/sdk/README.md) for the full client API.
- [Checked examples](../../docs/examples.md) for the ZeroMQ backend and
  lower-level transport use.
- [`reticulumd` operations](../../docs/runbooks/reticulumd-operational-deployment.md)
  for running a daemon beyond a demo.
