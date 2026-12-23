# Network stamps: operator guide

Reticulum 1.6.2 (with LXMF 1.3.2) asks every node to attach a small proof of
work, a *stamp*, to the traffic that costs the network the most: announces,
path requests and Link requests. Stock RNS 1.6.2 nodes generate these stamps
and drop traffic that arrives without them.

`reticulumd` lets the operator choose both directions separately, in the
`[stamps]` section of the daemon config:

- **Generation** (`stamp_destinations`, `stamp_prs`, `stamp_lrs`,
  `always_stamp_lrs`): whether this node stamps what it sends. This decides
  whether enforcing peers accept the node.
- **Inbound enforcement** (`enforce_stamps`): whether this node drops what
  arrives without a valid stamp. This decides which peers the node accepts.

The same binaries serve public Reticulum networks and isolated emergency
meshes; only this section differs.

## Profiles

| Profile | `enforce_stamps` | Generation | Accepts unstamped peers | Accepted by RNS 1.6.2 |
|---|---|---|---|---|
| Public (default, no section needed) | `false` | on | yes | yes |
| Strict (as stock RNS 1.6.2) | `true` | on | no | yes |
| Isolated private mesh (explicit opt-in) | `false` | off | yes | no |

Ready-to-use files: [public](examples/network-stamps/public.toml),
[strict](examples/network-stamps/strict.toml) and
[private mesh](examples/network-stamps/private-mesh.toml). Copy the
`[stamps]` section into your `reticulumd` config, or start from the file.

**The default is upstream-compatible.** Without a `[stamps]` section,
`reticulumd` stamps everything it sends, so RNS 1.6.2 peers accept it, and
it keeps accepting peers that do not stamp yet. Choose it for any network
that mixes versions, including an isolated mesh where some nodes run RNS
1.6.2: RNS 1.6.2 cannot turn its own enforcement off, so those nodes only
hear stamped traffic.

**The private mesh profile is an explicit opt-in.** It turns generation off
so slow or battery-powered devices never mine, and new nodes announce and
open Links at once. Use it only when every node on the mesh is a Fabric node
or runs RNS 1.6.1 or earlier, and the mesh has no path to public networks.

**Strict** matches stock RNS 1.6.2. It turns away Fabric before 0.19, RNS
1.6.1 and earlier, embedded mini nodes that have no announce stamp yet, and
the Rust tools when run with `--no-stamps`.

## Settings

All keys are optional. Names match RNS 1.6.2 `Reticulum.py`; costs are
floats, clamped to `0..=100` as upstream does. An unknown key stops the
daemon at startup, so a misspelt `enforce_stamps` cannot leave a node open.

| Key | Default | Direction | Affects |
|---|---|---|---|
| `enforce_stamps` | `false` | inbound | Announces and path requests without a valid stamp are dropped; Link requests whose key misses the destination's Link cost are refused. |
| `destination_cost` | `23.5` | inbound | Value an inbound announce stamp must reach. |
| `pr_cost` | `15.8` | inbound | Value an inbound path request stamp must reach. |
| `stamp_destinations` | `true` | outbound | Stamps this node's announces. |
| `destination_value` | `25.0` | outbound | Value own announce stamps are mined to. |
| `stamp_prs` | `true` | outbound | Stamps this node's path requests. |
| `pr_value` | `15.8` | outbound | Value own path request stamps are mined to. |
| `stamp_lrs` | `true` | outbound | Stamps Link requests to destinations that announced a Link cost. |
| `always_stamp_lrs` | `true` | outbound | Also stamps Link requests to destinations that announced none, to 12.5. Needs `stamp_lrs`. |
| `lr_stamp_timeout` | `15` | outbound | Seconds a Link request key search may run (at least 0.02). |

Link request costs come from the destination, not from this section: each
destination announces the cost it requires (12.5 by default, 3.25 for LXMF
delivery and propagation destinations, as LXMF sets them).

### Per-interface costs

An interface entry can set its own `destination_cost` and `pr_cost`, as in
RNS 1.6.2. Announces and path requests that arrive on that interface are
judged against those values instead of the `[stamps]` ones; `enforce_stamps`
still decides whether a miss is dropped. Clients a listener accepts inherit
the listener's costs, and the costs are what the node reports for that
interface in an extended tunnel synthesis. Use a lower cost for a trusted
local link whose devices cannot mine, or a higher one for an exposed
public listener.

```toml
interfaces = [
  { type = "tcp_server", name = "public", host = "0.0.0.0", port = 4242, destination_cost = 25.0 },
  { type = "tcp_client", name = "lan", host = "192.168.1.10", port = 4242, destination_cost = 8.0, pr_cost = 8.0 },
]
```

A cost of `0.0` still needs a stamp when enforcement is on: an announce or
path request with no stamp at all is dropped whatever the cost, as upstream
does.

### What each setting reaches

| Traffic | Settings | Effect on messaging |
|---|---|---|
| Announces | `stamp_destinations`, `destination_value`; inbound `enforce_stamps`, `destination_cost` | An enforcing peer that drops this node's announce never learns its identity or path, so no LXMF method reaches the node through it. |
| Path requests | `stamp_prs`, `pr_value`; inbound `enforce_stamps`, `pr_cost` | An enforcing node does not answer an unstamped path request, so the requester cannot find a path through it. |
| Link requests | `stamp_lrs`, `always_stamp_lrs`, `lr_stamp_timeout`; inbound `enforce_stamps` and the destination's Link cost | Direct LXMF delivery, propagation node sync and every other Link-based service need the Link to come up. |
| LXMF opportunistic delivery | none directly | A single packet, no Link; it still needs the announce and path above. |
| LXMF delivery and propagation stamps | none | Separate LXMF stamps: the per-destination delivery stamp cost and `[propagation_node] stamp_cost`. This section does not change them. |

### What does not change

Turning enforcement or generation off never relaxes:

- Announce signatures. Every announce is verified against its identity
  before its stamp is looked at; a forged or altered announce is refused
  in every profile, and a stamp is covered by the signature.
- Encryption. Link and packet encryption, ratchets and LXMF signatures are
  the same in every profile.
- Access controls. IFAC network names and keys, interface modes, remote
  management and blackhole lists apply as before.

### Anonymous Link setup and remote peer requirements

A Link request carries only fresh ephemeral keys, never the initiator's
identity. The Link request stamp is a property of that ephemeral key: the
initiator draws X25519 keys until one meets the destination's Link cost.
Stamping a request therefore reveals nothing about who sent it, and an
initiator identifies itself, if at all, only inside the established Link.

The remote peer sets the requirement. An RNS 1.6.2 destination refuses a
request whose key misses the Link cost it announced, or 12.5 when it
announced none. With the defaults this node stamps to the announced cost, or
12.5 for a destination that announced none, which also meets the lower LXMF
costs. The announced cost is restored with the path table after a restart, as
upstream keeps it with its known destinations, so a destination that asked
for more than 12.5 is still stamped to its cost. If the key search runs past
`lr_stamp_timeout`, no request is sent and the Link closes with
`STAMP_FAILURE` (`0x04`), as upstream does; the next attempt searches again.

## Effective settings after startup and restart

`reticulumd` reads the section from its config file at every start and logs
the result before any interface comes up:

```text
[daemon] network stamps: inbound enforcement off (announce 23.5, path request 15.8, link request destination cost); outbound announces 25.0, path requests 15.8, link requests always (12.5 without an announced cost) (15 s key search); standalone transport: applies to this daemon only
```

With `share_instance` on, the line ends `shared instance owner: applies to
every attached local program`: the daemon owns the transport, and programs
attached to it send and receive through it, so the owner's section decides
for all of them. In particular, with `enforce_stamps = true` the owner also
drops unstamped announces and requests from local programs that do not
stamp (older Python clients, Rust tools run with `--no-stamps`). Attached programs do not
have a policy of their own.

Upstream keys this build does not implement are accepted and named in a
warning at startup (see [Unsupported settings](#unsupported-settings)).

Mined announce stamps are kept under `<storage>/stamps/<destination>.dstamp`,
the layout upstream uses, so after a restart the first announce already
carries its stamp; nothing is mined again unless the identity changes.

## Rollback

- To stop enforcing: set `enforce_stamps = false`, or delete the line, and
  restart. Stored stamps stay and are reused.
- To return to the default: delete the `[stamps]` section and restart.
- To run a build from before this section existed: older builds ignore
  `[stamps]` and behave like the default profile, so the same file can stay.
- To leave the private mesh profile: turn generation back on and restart.
  The first announce of each destination goes out unstamped at once, then
  stamped as soon as its stamp is mined (see the timings below).

## Measured connection times

Measured with
`cargo test --release -p reticulumd --test stamp_policy_e2e -- --ignored --nocapture`
(two transports back to back in one process, default costs). Mining time
depends on the CPU and varies from run to run, since it is a random search.

Five runs on a 4-vCPU x86-64 cloud container, release build, no network
latency (so these are the stamp costs alone; add your links' round trips):

| Step | Fastest | Slowest | Typical |
|---|---|---|---|
| Cold announce (no stored stamp): first announce an enforcing peer accepts, mined to 25.0 | 0.02 s | 2.1 s | 0.5 to 1.6 s |
| Warm announce (stamp loaded from `<storage>/stamps`) | 0.3 ms | 0.8 ms | under 1 ms |
| Link established with a stamped request (12.5) | 11 ms | 362 ms | 25 to 240 ms |
| Link established with an unstamped request | 6 ms | 6.5 ms | 6 ms |

A cold announce happens once per destination identity; every later start is
warm. The first announce of a new destination is sent unstamped at once, so
nodes that do not enforce hear it without waiting; enforcing peers hear the
stamped one that follows. Link request stamps are mined for every Link,
because each request uses a fresh key. Slow devices (single-core ARM boards,
phones in power saving) take many times longer; measure on the target
hardware with the command above before choosing a profile.

## The Rust tools

`rncp`, `rnsh` and `rngit` stamp as RNS 1.6.2 tools do: own announces to
25.0, path requests to 15.8 and every Link request to the destination's
announced Link cost, else 12.5. They have no `[stamps]` section; two options
replace it:

- `--stamp-store DIRECTORY` keeps mined announce stamps there. Without it a
  tool started with `--identity FILE` keeps them in `stamps/` beside that
  file, so the 25.0 search runs once per destination; a tool started with
  `--identity-seed` or a random identity mines again on every start.
- `--no-stamps` sends everything unstamped, as RNS 1.6.1 and earlier did.
  Peers on those releases lose nothing; a peer that enforces stamps (RNS
  1.6.2 by default) drops the tool's traffic.

The `git-remote-rns` helper always stamps its path and Link requests; it
announces nothing. A tool that never sees an enforcing peer can still pay
for the 25.0 search on every start: about 15 s of up to half the cores in a
debug build, a few seconds in a release build.

## Embedded nodes

`rns-embedded-mininode` is the embedded crate that puts Reticulum announces
on the wire itself. Once it holds an announce stamp, every announce carries
it, signed as RNS 1.6.2 signs it, with the default Link cost (12.5) in the
trailer. Python RNS 1.6.2 accepts such an announce with enforcement on.

An announce stamp depends only on the destination, so one stamp serves the
node for good, and it is kept in the node's snapshot. A 25.0 search takes
seconds on a desktop core and much longer on a microcontroller, so there are
two ways to get one:

- Provision it: mine a stamp elsewhere over `MiniNode::announce_stamp_material()`
  and hand it to `MiniNode::set_announce_stamp`. It must reach 23.5, the
  value an enforcing RNS 1.6.2 peer requires by default; anything less is
  refused.
- Search on the device: `MiniNode::search_announce_stamp(rng, max_rounds)`
  tries a bounded number of candidates toward 25.0 and keeps a stamp when it
  finds one. Each call is independent, so the node can search in short
  slices whenever it is idle.

Until it has a stamp, the mini node announces unstamped, as before, and a
strict node drops those announces. It sends no path requests or Link
requests, so nothing else needs a stamp. Announces it receives are judged
against 23.5 and a valid stamp's trailer is removed from the app data, as
Python does.

`rns-embedded-runtime` and `rns-embedded-ffi` are not affected: they exchange
their own frames with a host-side peer (such as `rnx`), and their announce
frame carries the stored identity, not a Reticulum announce. They send no
Reticulum announces, path requests or Link requests, so RNS stamps do not
apply to them.

## Unsupported settings and limitations

- `lr_cost`, `pr_stamp_timeout`, `max_workers` and `worker_niceness` are
  accepted and ignored, with a warning. Link costs come from each
  destination; path request stamps are searched inline with a round limit
  instead of a timeout; the miner's worker count and priority are not
  configurable.
- Announced Link costs survive a restart only for destinations whose path is
  restored from the persisted path table; upstream also keeps them for known
  destinations without a path.
- An embedded mini node announces unstamped until it is given or finds a
  stamp (see "Embedded nodes").
- A destination with no stamp yet announces unstamped at once and again,
  stamped, once its stamp is mined; upstream holds the first announce. The
  stamped announce carries the app data of the latest announce, so a name or
  stamp cost changed while it was mining is not brought back.
- The policy is per daemon, not per peer: there is no allow list of peers
  exempt from enforcement.

## Evidence

- `crates/apps/reticulumd/tests/stamp_policy_e2e.rs`: transports configured
  from `[stamps]` exchange real announces, path requests and Link requests.
  Covers legacy, default, strict and closed nodes; shows inbound acceptance
  and outbound compatibility changing independently; refuses unstamped Link
  requests at an enforcing responder with no fallback; and shows the
  settings and mined stamp surviving a restart.
- `crates/apps/reticulumd/src/config_parts/stamp_policy_tests.rs`: parsing,
  defaults, clamping, refused typos, ignored upstream keys and the example
  files above.
- Interoperability with the pinned Python RNS 1.6.2 and LXMF 1.3.2 reference
  in strict mode runs in the Python compatibility matrix (#825).
