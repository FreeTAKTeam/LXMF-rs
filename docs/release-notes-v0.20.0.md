# Fabric v0.20.0

This release contains the 28 changes merged since v0.19.0. The daemon, SDK
and public package manifests are aligned at `0.20.0`, and all 22 public
packages are on crates.io at `0.20.0`.

The macOS archives are built by a separate workflow and are attached to this
release after the other assets. Their checksums are in `SHA256SUMS-macos.txt`.

This is a major release. It moves Fabric from the RNS 1.6.1 stamps of v0.19.0
to the network stamps of RNS 1.6.2 and the stamp and cost rules of LXMF 1.3.2,
in the daemon, the Rust tools and the embedded mini node. It changes defaults
and one SDK type, so read "Upgrade notes" before you upgrade.

## Summary

- Fabric now sends every network stamp that a stamp-enforcing RNS 1.6.2 peer
  requires: on announces, path requests and Link requests.
- Operators control stamping and enforcement with a new `[stamps]` section,
  and can set costs per interface.
- LXMF stamps, propagation node costs and peering keys follow LXMF 1.3.2,
  including fractional costs.
- `rncp`, `rnsh`, `rngit` and the embedded mini node stamp their traffic.
- A Python RNS 1.6.x client can form a tunnel with a Fabric transport, and a
  Python LXMF 1.3.x propagation node accepts Fabric uploads.
- Fixes for a transport deadlock, a six-minute announce hold, duplicate
  receipts and leaked custody reservations.
- New release qualification, benchmark, hardware summary and demo tooling.

## RNS 1.6.2 network stamps

### The daemon stamps everything it sends (#818, #820)

`reticulumd` stamps announces, path requests and Link requests. A destination
with no stamp yet announces unstamped at once, and announces again, stamped,
when the stamp is mined. Fabric mines the 20-round discovery stamp form and
also accepts the non-expanded form that RNS 1.6.2 sends.

### Operator control: the `[stamps]` section (#827, #833)

Before, `reticulumd` always stamped what it sent and never enforced stamps on
what it received, with no setting for either. The new `[stamps]` section uses
the RNS 1.6.2 key names:

- Generation: `stamp_destinations`, `stamp_prs`, `stamp_lrs`,
  `always_stamp_lrs`.
- Inbound enforcement: `enforce_stamps`.

There are three profiles, with ready-to-use files in
`docs/examples/network-stamps/`:

| Profile | `enforce_stamps` | Generation | Accepts unstamped peers | Accepted by RNS 1.6.2 |
|---|---|---|---|---|
| Public (default, no section needed) | `false` | on | yes | yes |
| Strict (as stock RNS 1.6.2) | `true` | on | no | yes |
| Isolated private mesh (explicit opt-in) | `false` | off | yes | no |

The default is unchanged: stamp everything, enforce nothing. The daemon logs
the effective policy and the shared-instance ownership at every start. An
unknown key or a non-finite value in `[stamps]` stops the daemon, so a
misspelt `enforce_stamps` cannot leave a node open. `lr_cost`,
`pr_stamp_timeout`, `max_workers` and `worker_niceness` are accepted and
reported as ignored. See `docs/network-stamps.md` for every setting.

### Per-interface costs (#821, #849)

An interface entry can set `destination_cost` and `pr_cost`. Announces and
path requests that arrive on that interface are judged against its own costs
instead of the `[stamps]` costs, as in RNS 1.6.2. Accepted child interfaces
inherit them. An operator can ask less of a trusted local link whose devices
cannot mine, or more of a public listener. `enforce_stamps` still decides
whether a miss is dropped. Interface discovery records do not carry these
costs yet.

### Link request stamps (#821, #839)

- When the stamp search for a Link request runs past `lr_stamp_timeout`,
  Fabric now sends nothing and closes the Link with `STAMP_FAILURE` (`0x04`),
  as Python does. Before, it sent the request unstamped, which an enforcing
  responder refuses. The next attempt searches again.
- The Link cost that a destination announced is restored with the persisted
  path table. Before, it was lost on restart, so a request to a destination
  that announced more than 12.5 was refused until that destination announced
  again. Fabric restores the cost only for destinations with a stored path.

### LXMF destinations use a 3.25 Link cost (#768 WP2, #815)

`reticulumd` announces and requires a Link request cost of 3.25 on its LXMF
delivery and propagation destinations, as `LXMRouter` does, in place of the
RNS default of 12.5.

### The Rust tools stamp their traffic (#821, #844)

`rncp`, `rnsh` and `rngit` stamp as the RNS 1.6.2 tools do: own announces to
25.0, path requests to 15.8, and each Link request to the destination's
announced Link cost, or 12.5. Two new options on all three tools:

- `--stamp-store DIRECTORY`: where mined announce stamps are kept. By default
  they go in `stamps/` beside `--identity`, so the 25.0 search runs once per
  destination. With `--identity-seed` or a random identity the stamp is mined
  in memory at every start.
- `--no-stamps`: send everything unstamped, as RNS 1.6.1 and earlier did.

### The embedded mini node stamps its announces (#821, #850)

`rns-embedded-mininode` attaches an announce stamp once it holds one. Until
then it announces unstamped as before. There are two ways to get a stamp:

- `MiniNode::set_announce_stamp(stamp)` takes a stamp mined elsewhere over
  `MiniNode::announce_stamp_material()`. It refuses a stamp below 23.5.
- `MiniNode::search_announce_stamp(rng, max_rounds)` runs a bounded search
  toward 25.0, so a device can search in short idle slices.

The stamp is saved in `NodeSnapshot::announce_stamp`. `rns-embedded-runtime`
and `rns-embedded-ffi` do not change: they speak their own framing to a
host-side peer and send no Reticulum announce.

### Stamped re-announce carries the latest data (#854)

A node that changed its announce data while its first stamp was being mined
sent the old data again with the stamped announce. `lxmd` did this at every
first start: the stamped announce brought back the default propagation cost,
and a Python sender then mined a far more expensive stamp than needed. The
stamped announce now carries the data of the latest announce.

## RNS 1.6.x tunnels and Resources (#822, #823)

- **Tunnel synthesis.** A Python RNS 1.6.x client sends its tunnel synthesis
  in an extended form. Fabric dropped it on a length check, so the tunnel
  never formed and paths were not restored on reconnect. Fabric now accepts
  the extended form and answers it once with its own (implementation name,
  version, transport flag and ingest costs). Fabric still synthesizes first
  in the legacy form, which RNS 1.5.x requires and 1.6.x accepts.
- **Resource `app_flag`.** Propagated uploads now set the Resource `app_flag`
  as LXMF does. Without it, a Python LXMF 1.3.x propagation node with
  `from_static_only` refused them.
- **`HASHMAP_IS_EMPTY`.** A Python sender that advertised a Resource without
  a hashmap got an answer it treats as a sequencing error. Fabric now sends
  and accepts `0xFE` for this case.

A Fabric propagation node does not yet gate inbound Resources by static peer
or `app_flag`.

## LXMF 1.3.1 and 1.3.2

### Stamp values and announce costs (#768 WP2, #815; #818, #819)

- Delivery stamps, propagation stamps and peering keys are valued with the
  RNS fractional primitive. They are judged over the non-expanded workblock
  first, then the expanded one. Before, Rust counted leading zero bits over
  the expanded workblock only, and would have refused stamps from peers that
  use the non-expanded form.
- Fabric mines LXMF stamps at the exact fractional cost, and mines
  propagation stamps at the cost the relay announced.
- Delivery and propagation announces from LXMF 1.3.1 and later are read
  through their exact cost slots (delivery slot 3, propagation slot 7). Float
  costs are accepted where Python accepts them.

### Propagation node costs (#821, #836)

- The propagation node defaults are now those of LXMF 1.3.2: stamp cost 22.5,
  flexibility 3.0, peering cost 23.2, and a new `remote_peering_cost_max` of
  31.5. Before they were 16, 3 and 18, with no remote peering maximum.
- `[propagation_node]` in `reticulumd` and the `lxmd` config accept
  fractional costs. Before, a value such as `22.5` silently fell back to the
  default.
- A stamp cost target below 13.0 is raised to 13.0, as `LXMRouter` does.
- The node announces ceiled costs in slot 5 and exact costs in slot 7.
- Fabric no longer ignores a Python 1.3.2 propagation node that announces
  float limits (`256.0`), which is what `lxmd` sends.

### Follow-up fixes (#845)

- Automatic peering compares the peer's exact fractional peering cost with
  `remote_peering_cost_max`. Before, it compared the ceiled value and
  rejected valid peers that announced a cost above 31.0 and up to 31.5.
- Propagation stamp mining in `lxmf-runtime` runs on a blocking thread, so it
  no longer stalls an async worker.
- `lxmd --status` shows the fractional flexibility.
- `NaN` and infinite costs are rejected in the `lxmd` config and in the SDK
  `PropagationEnableRequest`.

## RNS 1.5.5 `recursive_prs` (#649, #814)

An interface can set `recursive_prs`. Virtual and accepted child interfaces
inherit it, and it makes an unknown path request search from any interface
mode. It is read at startup and on hot-apply.

## Delivery, storage and diagnostics

- **Atomic message files (#648, #813).** `WireMessage::pack_to_file`,
  `pack_storage_to_file` and the `lxmd` inbound file sink write a temporary
  file and rename it over the target. A crash or a write error can no longer
  leave a truncated message file.
- **Blackholed senders (#648, #813).** Inbound LXMF delivery drops a message
  when its source identity is blackholed, over a Link, as an Opportunistic
  packet or through a propagation node. Before, blackholing covered announces
  and paths only. The daemon emits `inbound_dropped` with reason
  `source_blackholed`.
- **Unknown recipient (#817, #847).** A send to a destination whose announce
  was never heard now ends as `failed: Recipient identity unknown (no announce
  received)`, with reason code `recipient_identity_unknown`, for Link and
  Opportunistic delivery. Before, it ended as `failed: Link delivery attempts
  exhausted`, which hid the cause.
- **One custody receipt (#838, #847).** A repeated propagation custody for a
  message outside the durable ZeroMQ broker produced a second identical
  receipt. SDK event streams now carry one. The custody reservations that
  leaked for superseded or unowned publications are released.

## Transport reliability

- **Deadlock in `send_announce` (#843, #848).** `Transport::send_announce`
  held the destination lock while it waited for the handler lock, and inbound
  processing takes them in the other order. A periodic announce that met an
  incoming path request stopped the transport for good. The destination is now
  released first.
- **Announce ingress limits (#855).** Two announces within 0.57 s on a new
  interface counted as a burst, and Fabric then held announces from unknown
  destinations on that interface for up to six minutes. A Python transport
  node that echoed Fabric's own announce was enough to trigger it. The limits
  now match Reticulum 1.5.2: a burst needs three close announces, and the hold
  lasts up to 30 seconds. Interfaces that set `ic_burst_*` or
  `ic_held_release_interval` keep their values.
- **Stamp and tunnel hardening (#846).** An out-of-range `lr_stamp_timeout`
  no longer panics the daemon at start (it is bounded to one day). Tunnel
  synthesis state for removed interfaces is pruned, so it no longer grows
  without limit. The 30-second Link grace task is spawned only for Links the
  daemon tracks.

## Tooling, CI and documentation

- **Release qualification (#825, #832).** A new *Fabric release
  qualification* workflow runs 12 daemon scenarios against one exact
  downloadable archive, identified by its SHA-256, with stamp-enforcing Python
  RNS 1.6.2 and LXMF 1.3.2, and publishes a table with a verdict. See
  `docs/runbooks/release-qualification.md`.
- **Cross-implementation benchmarks (#826, #834).** A pinned harness measures
  Fabric against rns-rs and Python LXMF and records every attempt. See
  `docs/performance/cross-implementation.md`.
- **Hardware validation summary (#828, #835).**
  `docs/status/hardware-validation.md` shows, per radio target, the last
  attempt and the last pass, and marks old results as stale.
- **Two-peer demo (#829, #837).** `examples/two-peer-demo/fabric-demo.sh`
  downloads a release, runs two peers, checks a delivery and an offline
  recovery, and needs no Rust toolchain.
- **Generated release docs (#830, #831).** The version-dependent sections of
  the README and guides are generated from
  `docs/releases/release-record.toml`, and CI fails when they drift.
- **CI (#851, #853, #840).** Jobs that GitHub never gave a runner are re-run.
  The macOS interface runtime job is advisory. One timing-sensitive storage
  test is fixed.

## Upgrade notes

Back up configuration, identities, databases and consumer state before
upgrading. Do not open migrated databases with older binaries.

**Changed defaults**

- A propagation node now asks for a stamp cost of 22.5 and a peering cost of
  23.2 (before: 16 and 18). Senders and peers mine longer. Set the costs in
  `[propagation_node]` or the `lxmd` config to keep the old values.
- An `lxmd` config with `propagation_stamp_cost_target = 0` now runs at 13.0.
- A propagation node refuses a peer whose peering cost is above 31.5
  (`remote_peering_cost_max`).
- `rncp`, `rnsh` and `rngit` mine a 25.0 announce stamp at first start. This
  takes seconds on a desktop core. Use `--no-stamps` to keep the old
  behaviour, or keep the default stamp store so that the search runs once.
- LXMF delivery and propagation destinations announce a Link cost of 3.25.
- Messages from a blackholed identity are dropped on delivery.

**Configuration**

- An unknown key in `[stamps]` stops `reticulumd`. Older builds ignore the
  section, so a rollback needs no file change.
- `destination_cost` and `pr_cost` on an interface entry were ignored before
  and now take effect.

**API changes**

- `lxmf-sdk`: propagation cost fields are `f64` instead of integers (config,
  enable request, recovery state, remote status, peer sync). Code that sets
  them needs a source change.
- `rns-embedded-mininode`: `NodeSnapshot` gains the public field
  `announce_stamp`, and `MiniNodeError` gains `InvalidStamp`.
- `reticulum-rs-transport`: `LinkCloseReason` gains `StampFailure`.
- Delivery status text: clients that match on `failed: Link delivery attempts
  exhausted` should also handle `failed: Recipient identity unknown (no
  announce received)`.

## Known limitations

- A destination with no stamp announces unstamped first and stamped later.
  Upstream holds the first announce until the stamp is mined.
- The stamp policy is per daemon. There is no list of peers exempt from
  enforcement.
- The stamp miner's worker count and priority are not configurable.
- A daemon panic found by the new tooling is not fixed here: `reticulumd`
  panics at start when its RPC Unix socket path is too long (for example under
  the macOS per-user `TMPDIR`).
- `lxmf_sdk::app::Error` implements `Debug` but not `std::error::Error`.

## Qualification and remaining work

This release adds the stamp behaviour of RNS 1.6.2 and LXMF 1.3.2 and does
not claim full parity with those versions. The canonical release reference
remains Python Reticulum 1.5.2 with Python LXMF 0.9.6.

Compatibility with stamp-enforcing Python peers: the *Fabric release
qualification* run on the published archive `fabric_0.20.0_linux-x86_64.tar.gz`
(SHA-256 `d886345ab6ff1db69a1adc0be9dc4a673d06db61b93421183e9bdf3ee723cbad`)
gave the verdict **qualified**. All 12 daemon scenarios passed against Python
RNS 1.6.2 and LXMF 1.3.2 with `enforce_stamps = yes`: Direct, Opportunistic
and Propagated delivery in both directions, path discovery, Link setup and a
restart. The report is the release asset
[`fabric-release-qualification.md`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.20.0/fabric-release-qualification.md)
([run](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/51424640053)). It
covers the Linux x86-64 archive only, and it does not run the Rust tools or
the embedded crates. The remote propagation cases that fail intermittently in
the Python compatibility lane are tracked in #824.

Physical radios, production memory stability and long-duration field
acceptance are not established here. The hardware validation page shows every
physical radio row as stale, because no nightly run has reached the physical
rig.
