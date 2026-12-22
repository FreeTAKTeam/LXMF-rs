# Upstream RNS 1.6.1 / LXMF 1.3.1 parity: network stamps plan (#768)

References (immutable): Python RNS 1.6.1 `cff4d03fdbd6`, Python LXMF 1.3.1
`7dfc8353541f`. This plan covers WP1 (RNS network stamps) and the stamp part
of WP2. It is a work plan, not parity evidence; no parity row changes until the
interop rows below pass in both directions.

## What upstream does (RNS 1.6.1)

| Primitive | Wire form | Stamp material | Defaults |
| --- | --- | --- | --- |
| Shared algorithm (`RNS/Stamps.py`) | fixed-point cost, 8 fractional bits; `TAB` mantissas; valid iff `SHA-256(material ‖ stamp) <= target` | — | `STAMP_COST_CAP` 100, `LINK_COST_CAP` 40 |
| Announce (`Destination.announce`, `Identity.validate_announce`) | signed `app_data` ends with 18 bytes: `0xC1`, flags `0x00`, 14-byte stamp, Link cost fraction byte, Link cost integer byte (bit 7 reserved) | destination hash ‖ 64-byte public key ‖ name hash | emit value 25.0, require 23.5, persisted once per destination (`stamps/<hash>.dstamp`) |
| Path request (`Transport.request_path`, `parse_path_request`) | `dst ‖ transport id ‖ tag ‖ 0xC1 ‖ 0x00 ‖ stamp` (64 bytes); `0xFF` + zero stamp marks a relayed unstamped request; 32/48-byte legacy forms still parsed | destination hash ‖ tag | value and requirement 15.8, cache of 256, 15 s timeout |
| Link request (`Link.__init__`, `Link.validate_request`) | no new bytes: the request's X25519 key is a stamped key | destination hash ‖ requester Ed25519 key | cost announced by the destination, else 12.5; 15 s timeout |
| Identity value (`Identity(value=n)`) | X25519 key stamped over the Ed25519 key | Ed25519 public key | off unless asked |

Policy in 1.6.1: stamps are checked and emitted by default, not enforced
(`STAMPS_ENFORCED`, `LR_STAMPS_ENFORCED` false). Per-interface
`destination_cost`, `pr_cost` and `lr_cost` override the defaults. Failed
announce checks are cached and counted as filtered announces. 1.6.2 is planned
to enforce by default.

LXMF 1.3.1 now values its stamps with the same fractional `stamp_value` and,
during the transition, accepts propagation stamps and peering keys over the
unexpanded workblock before trying the expanded one.

## Pieces (one PR each)

1. **Shared stamp primitive** — `rns_core::stamp`: fixed-point costs and byte
   codec, targets, fractional and legacy values, validity, single-threaded
   cancellable stamp and stamped-key search, stamp material helpers. Pinned
   Python vectors via `tools/scripts/generate_rns_1_6_1_stamp_vectors.py`.
   `no_std` (`alloc`) compatible. *Status: merged (#801).*
2. **Announce stamps, ingest** — decode the 18-byte trailer; judge it after
   the signature check (which still covers it); strip it from `app_data` only
   when valid; report value and Link cost on `AnnounceEvent::stamp`; optional
   enforcement through `TransportConfig::set_announce_stamp_policy` (off by
   default), dropping quietly rather than as a protocol violation. Pinned
   Python vectors via `tools/scripts/generate_rns_1_6_1_announce_stamp_vectors.py`.
   *Status: branch `corvo/rns-announce-stamps`.* Not yet: per-interface
   `destination_cost`, the invalid-announce cache and filtered-announce counters.
2b. **Announce stamps, emission** — mine one stamp per own destination on
   half the cores at niceness 16, one destination at a time (upstream uses
   every core; a daemon keeps the rest for links), keep it in a Python-compatible `<hash>.dstamp` file,
   reuse it while it meets the target, and append the trailer with the
   configured Link cost. On by default in `reticulumd` (stamps under
   `<storage>/stamps`), off in the bare `TransportConfig`. *Status: branch
   `corvo/rns-announce-stamp-emit`, on top of piece 2.* Deliberate difference:
   a destination's first-ever announce goes out unstamped at once and its
   next scheduled announce carries the stamp (upstream holds the announce),
   so non-enforcing peers hear a new node without waiting and no announce
   goes out off schedule. Not yet: path
   responses sent before the first stamp exists are unstamped; `reticulumd`
   options come with piece 5.
3. **Path request stamps** — stamped 64-byte form and the legacy forms;
   per-interface requirement; mine with a bounded cache and timeout; relay
   marker `0xFF` handling; enforcement flag. *Status: branch
   `corvo/rns-path-request-stamps`.* Requests are parsed as Python 1.6.1 does
   (64, 48 or 32 bytes, anything else dropped), judged against 15.8 and
   dropped only under `TransportConfig::set_path_request_stamp_policy`
   enforcement. Own requests always carry the transport id now (1.6 format)
   and are stamped to 15.8 when `set_path_request_stamp_emission` is set, on
   by default in `reticulumd`. Relays keep the origin's stamp and add the
   `0xFF` marker to unstamped requests while they stamp. Pinned Python vectors
   via `tools/scripts/generate_rns_1_6_1_path_request_stamp_vectors.py`.
   Differences: the search runs inline with a round limit (about 70 times the
   expected work) and sends the request unstamped if it runs out, instead of
   a cache and a 15 s timeout, since tags are random per request. Not yet:
   per-interface `pr_cost`, stamps on requests forwarded to local clients.
4. **Link request stamps** — stamped request keys when the destination
   announces a cost (or always, by option); responder-side value check behind
   `lr_stamps_enforced`; timeout and cancellation. *Status: branch
   `corvo/rns-link-request-stamps`, on top of piece 3.* The transport keeps
   the Link cost of each destination's latest validated announce and, with
   `TransportConfig::set_link_request_stamps` (`stamp_requests`, on in
   `reticulumd`), searches off the runtime for an X25519 key that meets it,
   for up to 15 s. A responder values every request key against its own Link
   cost (the announced one, else 12.5) and refuses misses only under
   `enforced`. Pinned Python vectors via
   `tools/scripts/generate_rns_1_6_1_link_request_stamp_vectors.py`.
   Differences: a search that times out sends an ordinary request instead of
   failing the Link, and a restarted Link draws an ordinary key. Not yet: the
   value on `Link` and status output (piece 5).
5. **Configuration, workers and evidence** — `reticulumd` options matching
   upstream names, a bounded worker pool with priorities, RPC/`rnstatus`
   fields, and the #768 interop matrix against Python 1.6.1 in transitional
   and strict modes, plus legacy-peer regression.
6. **LXMF 1.3.1 stamp values** (WP2) — move `lxmf-wire` stamp values onto the
   shared fractional primitive and add the transitional unexpanded check for
   propagation stamps and peering keys. *Status: branch
   `corvo/lxmf-1.3.1-stamp-values`.* Delivery stamps, propagation stamps and
   peering keys are judged by `stamp::validate_against_workblocks`:
   non-expanded workblock first, then the kind's expanded one, at a
   fractional `StampCost` (`validate_stamp_value`,
   `validate_propagation_stamp_value`, `validate_peering_key_value`; the
   `u32` functions wrap them and return the integer part). Announce parsing
   reads delivery slot 3 and propagation slot 7 (`stamp_cost_value_from_app_data`,
   `pn_stamp_costs_value_from_app_data`) and accepts float costs in slots 1
   and 5. `reticulumd` sets LXMF 1.3.1's 3.25 Link cost
   (`DELIVERY_LINK_COST`, `PROPAGATION_LINK_COST`) on its delivery and
   propagation destinations via `Transport::set_destination_link_cost`,
   which both the announce trailer and the responder check use.
   Differences: Rust mines whole costs over the expanded workblock (a
   fractional target announced by a peer is rounded up, which the stamp then
   exceeds), and its announces carry whole costs without the transitional
   exact slots, which LXMF 1.3.1 readers fall back from. RPC status still
   shows the whole costs of slots 1 and 5. The same branch adds the first
   strict-peer evidence for piece 5: a Verify step runs the six Direct,
   Opportunistic and Propagated messaging cases against Python RNS 1.6.1 /
   LXMF 1.3.1 with `[stamps] enforce_stamps = yes`
   (`LXMF_COMPAT_ENFORCE_STAMPS=1` in `python-lxmd-rust-lxmd-smoke.sh`, which
   checks the setting with the reference's own config parser).

Pieces 2 to 4 depend only on piece 1; 2b and 4 also need the Link cost that 2 records.

## RNS 1.6.2 / LXMF 1.3.2 follow-up (#818)

RNS 1.6.2 (`88bbf939`) enforces announce, path request and Link request
stamps by default and sets `ALWAYS_STAMP_LRS`; discovery stamps move to the
non-expanded workblock. LXMF 1.3.2 (`15ca16f`) mines every LXMF stamp kind
over the non-expanded workblock and keeps the expanded ones only on ingest.
The strict-stamp CI matrix now pins these two releases.

- LXMF: the propagation-node ingest path in `lxmf-propagation` validates
  both workblocks (it checked only the 1000-round one, so LXMF 1.3.2 clients
  and peers were refused); `lxmf-runtime` mines to the relay's announced
  cost; Rust mines to exact fractional costs but keeps the expanded
  workblocks, which LXMF 1.3.2 still accepts and 1.2.x/0.9.6 require, until
  upstream drops the legacy check.
- RNS: a destination with no stamp yet still announces unstamped at once
  (Rust and pre-1.6.2 peers hear it without waiting) and now announces again,
  stamped, as soon as its stamp is mined, instead of at its next scheduled
  announce (1.6.2 peers drop the unstamped one; upstream holds it);
  `TransportConfig::enable_network_stamp_emission` turns on all emission
  with `ALWAYS_STAMP_LRS`, used by `reticulumd`; discovery
  ingest accepts the 1.6.2 non-expanded stamps before the 20-round ones,
  while Rust keeps mining the 20-round form RNS 1.5.x requires.
- Still open: ingest enforcement defaults and the `[stamps]` section
  (piece 5), stamping in the Rust tools (`rncp`, `rnsh`, `rngit`, interop
  node: needs a persistent stamp store, since mining 25.0 per run slowed the
  tools' Python interop tests past their timeouts on CI), stamp code in
  `rns-embedded-*`, persisted announced Link costs
  above 12.5 across restarts, the unstamped fallback after a Link request
  stamp search times out (upstream fails the Link), and LXMF 1.3.2 default
  propagation-node costs (22.5 / 23.2 / 31.5).

## RNS 1.6.x tunnel synthesis and Resource `app_flag` (#822)

- Tunnel synthesis: Rust accepts the RNS 1.6 extended form (a signed
  msgpack map after the signature with implementation, version, transport
  status and destination / path request costs), validates it as
  `tunnel_synthesize_handler` does, keeps it per interface
  (`Transport::remote_transport_info`), answers it once with an extended
  synthesis of its own, and does not record a tunnel for the answer to its
  own synthesis. Rust still synthesizes first in the legacy form, which RNS
  1.6.x accepts and RNS 1.5.x and older require. Python RNS 1.6.x client
  tunnels used to be dropped on the length check.
- Resource: bit 6 (`app_flag`) is parsed and can be set on a send
  (`send_resource_observed_with_app_flag`,
  `send_resource_on_link_with_completion_and_app_flag`), on every segment of
  a split resource. Propagated LXMF uploads from `reticulumd` and
  `lxmf-runtime` set it, as LXMF does, so a `from_static_only` Python
  propagation node accepts them. A receiver whose advertisement carried no
  hashmap now asks with `HASHMAP_IS_EMPTY` (`0xFE`), and the sender answers
  it with segment 0.
- Still open: a Rust propagation node does not gate inbound Resources by
  static peer or `app_flag`; Rust never sends an advertisement without a
  hashmap; per-interface costs in the synthesis come from the transport-wide
  ingest policies until per-interface `destination_cost` / `pr_cost` exist.

