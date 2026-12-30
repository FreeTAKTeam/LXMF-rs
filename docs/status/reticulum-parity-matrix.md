# Reticulum Parity Matrix

The durable ZeroMQ announce projection now supports bounded latest-per-peer
keyset sweeps. Repeated announces from busy peers cannot evict quiet peers from
the consumer view; completed sweeps reconcile intervening updates and replay
safely after restart. The legacy latest-32 history response remains available.
Storage regressions cover bursts, timestamp ties, retention, reopening, and
oversized records; this is state reconciliation, not delivery of every historical
announce event. External-client delivery remains a separate acceptance check.

Last reassessed: 2026-10-15
MeshChat POC evidence added: 2026-09-27

This is the maintained row-level status for Python Reticulum compatibility.
Repository-level posture and execution order live in
`docs/status/current-roadmap.md`.

Parity is recorded on two independent axes:

- implementation: `complete`, `partial`, or `not-applicable`;
- evidence: one or more of `unit`, `simulated`, `pinned-python`,
  `cross-implementation`, `prepared-host`, `third-party-client`, `hardware`,
  `public-network`, or `hardware-unverified`.

`hardware-unverified` is an evidence boundary, not an implementation failure.
Evidence labels describe validation scope independently of implementation status;
they do not downgrade a complete software surface.

The item 4 checkpoint stabilization keeps generated Type 1 path-request header
state consistent with its wire representation: no transport header field, with
the requesting transport identity retained in the payload. This matches pinned
`RNS/Transport.py::request_path` and preserves the strict admission filter.
The new packet-shape regression, all eight daemon transport-policy tests, and
the full broad CI integration selection pass locally. Existing implementation
statuses and hardware/release evidence boundaries remain unchanged.

The issue 663 path-persistence increment keeps a bounded, single-storage-root
fingerprint set for current route announces. Unchanged cache files skip encoding
and filesystem access; initial and five-minute verification still repair
missing/corrupt files, and changed packet headers/interfaces are persisted.
Concurrent saves, restart/restore and failure handling have local regressions.
Full path/tunnel snapshots are still written, and production memory/swap and
public-network acceptance remain separate. See
[the resource regression record](../performance/rch-resource-fixes-663.md).

The #678 retention increment continues reference-aware cache sweeps in bounded
batches using the last successful route/tunnel snapshot, protecting current
references and recently written files. Idle maintenance avoids rewriting the
snapshots. The #663 allocation increment shares immutable cached packets during
saves and preserves copy-on-write response changes. These are software resource
protections; they do not promote public-network or sustained memory acceptance.

The 2026-10-28 #663 cache-lifetime increment removes expired recipient identities
while preserving locally registered destinations, endpoint/relay links and
prepared SINGLE proof contexts. Random-blob storage capacity now follows the
64-blob reference window, and raw hashlist persistence encodes current-generation
hashes directly. Occupancy and removal counters accompany the existing fingerprint
save gauge. Local regressions cover these lifetimes; sustained production
resource acceptance remains open.

The #663 readiness increment sends systemd READY only after configured RPC and
ZeroMQ binds; SIGINT/SIGTERM send STOPPING before graceful shutdown. Datagram
regressions cover filesystem/abstract sockets, delayed readiness and cancellation.
Direct daemon service ordering is separate from combined-launcher behavior.

The #663 durable-dispatch retry index excludes future-deferred operations before
message loading. Native SQLite tests cover bounded empty-poll work, unchanged
due-message timestamp/id ordering and old-profile startup migration. This local
software check does not certify sustained production resource or delivery gates.

The #709 daemon provider publishes outstanding requested Rust allocation bytes
at `providers.heap.rust_allocated_bytes`, including startup without transport or
ZeroMQ. Safe unlimited Cap wraps the existing daemon-only mimalloc allocator;
native C allocations and resident-page ownership remain separate. The registered
provider regression and live fixture endpoint pass. The 3,600-second default
fixture passes requested-byte flatness but fails RSS-window stability. A second
full-hour trial with both purge settings at zero passes both stability criteria
with matched steady ingress; warmup, cached reads and both-process environment
changes limit causal attribution. Raw traces and frozen analysis replay are
committed in the #709 evidence bundle. Production defaults remain unchanged;
the separate tagged full-hour run resolves the local >=80% mapping-owner target
(minimum 91.203% across 593 post-second-pass captures), while +2.328 MiB RSS-window
growth keeps #709 open. The 2026-12-15 increment adds per-table byte estimates
to `providers.transport_tables`, releases drained announce-queue capacity and
recycles duplicate-filter generation tables (Python 1M budget unchanged); see
the roadmap's RCH resource section. The user canceled synthetic pager-cache candidate validation
and requested real Linux testing. Source `132c692e` is packaged as a draft Linux
x86-64 daemon-only release; candidate RSS/performance and production resource
acceptance stay open. PR #711 merged on 2026-10-30 (`ac7fc4b1`); the merge
does not establish memory acceptance. Do not restart the canceled soak.
Offline replay now rejects nonfinite/boolean timing, overlapping captures and
maintenance-counter resets, and anchors on successful phase completions; all
717 stored captures reproduce the existing resident summary under these checks.
This evidence-validation correction does not change the RSS/stability verdict.

Durable-broker-only daemon bootstrap initializes the identity-capable transport
without opening a Reticulum listener or creating network interfaces. A focused
daemon regression imports an SDK identity and verifies its delivery destination
while the interface inventory remains empty; this is bootstrap integration
evidence, not network interoperability evidence.

Established Link data, RTT, packet delivery proofs and Resource proofs now follow
the opposite recorded interface in either direction on a validated Link, even
without a destination path-table entry after shared-owner handoff. Unit
regressions cover both proof contexts and reject unrelated ingress and pending
Links. The pinned-Python
two-relay restart regression checks sender-confirmed LXMF delivery in both
directions; broader reverse-delivery and network evidence remain separate.

## Reticulum 1.5.5 changed-feature release

The v0.13.0 release adds partial discovery, named interface management, and
rngit behavior against the separate, exact 1.5.5 feature tag; it does
**not** change the generated 1.5.2
baseline callable counts below. Discovery announce metadata, IFAC `None`
sanitation, safe-default Backbone auto-connect planning, and `rnstatus`
stale/unknown display filtering have focused Rust tests. Auto-connect is not
wired into the production daemon. Rngit `.md` to `.mu` download and readable
workdoc counts have focused Rust tests; a pinned Python 1.5.5 Link verified one
converted download and filename. The built-in Markdown converter is currently
a common-syntax subset, not full Python MarkdownToMicron parity. Named live
controls are bounded to four existing hot-apply kinds, with focused local
attach/detach/reload, child teardown, failure, rollback, RPC, and CLI tests.
Other kinds remain open; exact-head CI, Verify, and tag-level independent
interoperability passed, and the GitHub release is public. The local release
check passed on the code-identical candidate. See
[`rns-1.5.5-delta.md`](rns-1.5.5-delta.md).

Forward-candidate #610 Resource boundary evidence: pinned Python treats 64 MiB
as its automatic-compression limit, not an outbound admission limit. The Rust
reader-backed sender now follows that boundary, advertises a 64 MiB + 1 source
uncompressed, and reads only its first segment during preparation. The focused
unit regression and exact validation record are in
`docs/goals/reticulum-reference-parity-605/evidence/610-resource.md`; no full
mixed-peer transfer at that size is claimed, and broader #610 gaps remain.

Workspace paths are used for navigation. Published package names are
`reticulum-rs-core`, `reticulum-rs-transport`, and `reticulum-rs-rpc`.

v0.9.5 exposes software-controlled daemon operations through capability-gated
`RnsSdkRuntime`, `RnsSdkTransport`, `RnsSdkInterfaces`, and
`RnsSdkDataPlane` traits over both HTTP/Unix and canonical ZeroMQ. Pure
cryptography/wire behavior remains local-library access. Physical equipment and
human-operated validation remain the explicit v1.0 boundary.

## 2026-09-20 behavioral parity correction

The generated inventory below measures mapped callables, not unconditional
behavioral equivalence. Known software exclusions make the Transport,
Interfaces and Utilities rows partial even when their callable mappings say
complete. See [`rns-1.5.4-delta.md`](rns-1.5.4-delta.md) for the implemented
BLE cleanup/EOF, HDLC framing and rngit permission/work-transition increment,
its tests, data-migration requirement, one pinned-Python work-item persistence
trace across a Rust `rngit` process restart, and the remaining acceptance
gates.
The stable reference pin is unchanged; physical evidence remains independent.

The forward candidate's executable byte-level reference lane is recorded in
[`evidence/623-wire-conformance.md`](../goals/reticulum-reference-parity-605/evidence/623-wire-conformance.md)
and reproduced by `cargo xtask interop`. It is intentionally a bounded
encoded-wire/negative corpus and does not replace the live compatibility matrix
or the separate Resource, utility, restart, multi-hop, platform, and hardware
evidence axes.

## MeshChat TCP/RNode proof of concept (separate evidence axis)

The opt-in MeshChat API adds no forwarding algorithm. This branch makes RNode
serial preflight accept the device's 508-byte payload configuration and exposes
the live `enable_transport` value in daemon status. The companion MeshChat
launcher enables transport and configures one TCP client plus one serial RNode;
its measured radio bitrate and 2% announce cap pace rebroadcasts for the
tested profile. Those launcher settings are outside this repository.
The API now reads and edits saved daemon interfaces and the saved transport
switch when `--config` is supplied; it preserves both supported TOML layouts
and requires a daemon restart for changes to take effect. Focused local API
tests cover these writes and import/export. They do not expand live Reticulum
forwarding evidence or change the software-parity rows below.

In one manual session, TCP stayed connected, the RNode stayed online, and the
route to the LoRa peer remained one hop over the RNode during about four idle
minutes. The next message was reported delivered. This is physical-device
evidence for one configuration, but it does not isolate or prove end-to-end
forwarding between the TCP and LoRa interfaces, long-running reliability, or
other RNode firmware/radio profiles. The Transport and Interfaces row statuses
below remain unchanged. See the [runbook](../runbooks/meshchat-api.md) and
[field-evidence record](real-world-interoperability.md).

## RNS 1.5.2 baseline update

The pinned Python baseline is RNS `1.5.2` at
`ea98db4f53dcf0defc0e71a16e60d28b1229c4e6`. Regenerating the strict public
surface inventory produces **1,857 complete, 0 partial, and 1
not-applicable entry across 1,858 entries**.

The focused work preserves the completed 1.5.0 surface and closes the RNS 1.5.1
and 1.5.2 maintenance deltas: stream-resource initialization behavior is
compatible with the Rust owned-buffer boundary, empty HDLC keepalives are
discarded before packet admission, shared LocalClient interfaces bypass
Backbone dataplane control, queue defaults match the new upstream values, and
IFAC/profiling helpers are parity-tested. The RNS 1.5
ingress scheduling/filtering, path batching, telemetry, timeout, discovery, and
Channel/Buffer deltas. The generated inventory has no remaining partial or
unmapped entries; the one not-applicable entry is the provenance-backed absent
`CRNS` package.

The historical v0.10.0 release record retains its own release-boundary inventory.
Current development `main` supersedes it with this 1,857/0/1 software
inventory. The Rust resource sender enforces the Python
`receiver_min_consecutive_height` serving window, deterministically regenerates
collision-free map hashes, and has pinned Python release-profile transfer
evidence from empty payloads through 50 MiB in both directions. The forward
#610 row remains partial for wider Resource behavior; the callback/status
criterion now has a complete local terminal-event audit, awaiting updated PR
checks. Daemon completion-consumer regressions verify
receipt metadata, peer byte accounting, duplicate-notification suppression,
exactly-once emission, persisted success status, and tracking cleanup. Selected
daemon rejection, cancellation, timeout, and inbound teardown paths also assert
terminal error statuses and no fabricated success or delivered content.
Pinned-Python traces now prove
timeout failure and fresh-Link Resource recovery in both Rust- and
Python-initiated roles; pinned-Python tests prove cancellation terminal events
in both directions, exact
50 MiB peak-RSS values in both
directions under a fixed release-profile process budget, a pinned-Python
split reader-backed transfer covers the Rust reader/file adapter success path,
and a pinned-Python file-like-reader fault reaches terminal failure.
No hardware, public-network, or third-party-client claim is inferred from the
software inventory.

SDK negotiation exposes an optional typed `software_parity` orientation, and
daemon `status`, `daemon_status_ex`, and `rns.runtime.status` expose the same
structure under `reticulum.parity`. The existing overall, Reticulum, and LXMF
checkpoints remain the active 1.5.2 callable inventory; their `complete` values
do not imply forward behavior completion. The additive `forward_behavioral`
checkpoint reports the frozen 1.5.4-dev contract separately. It is currently
`partial` / `incomplete` with 0 verified of 9 applicable requirements at
`99de23c040d507e3fefca19e87b182302902725d`. The advisory does not replace
capability negotiation, runtime feature checks, or the separate
hardware-evidence axis.

## RNS 1.5.4-dev feature update and forward parity follow-ups

Closed issue #605 updated the working 1.5.2-compatible system for features in
the immutable development revision
`99de23c040d507e3fefca19e87b182302902725d`, recorded as `1.5.4-dev` in the
canonical parity-target manifest. The identified HDLC, BLE, and rngit feature
delta is integrated and tested, but does not replace the active 1.5.2 release
baseline or certify full Reticulum parity. A detached scan against the target
finds
1,868 callable/manual rows, including ten new callable IDs; inherited mappings
are deliberately provisional `partial` rows because wildcard matches and
callable presence do not prove behavior.

The generated Python surface artifact also carries the broader behavioral
contract for child issues #607–#616. The contract remains `incomplete`; its
scoped #615 software-acceptance requirement is verified, while the remaining
forward behavior and operational rows remain separately tracked. This is the
authoritative broad-parity status; it does not change #605's completed scope.
The baseline rows below remain historical/current-release claims. See
[`rns-1.5.4-delta.md`](rns-1.5.4-delta.md) for the exact target, measured delta,
evidence fields, and acceptance boundary.

The bounded software acceptance tracked by #615 is complete at PR #626 head
`b863e1d115395232a41445dbdfe1ccb08ee6abeb` (merged as
`a649f51e9671007c08aeff469877038e2db7a716`): local release-check passed with
2,684 tests and one skip, hosted PR HIL passed `23/23`, the exact pinned matrix
passed `30/30`, and the Independent and CI gates passed. This does not complete
the broader forward contract: remaining behavioral child rows stay incomplete,
while the physical/platform/client/public-network/long-soak axis remains
explicitly excluded from #605 under #616.

## Surface Matrix

| Python surface | Rust surface | Implementation | Evidence | Implemented baseline | Residual gap |
| --- | --- | --- | --- | --- | --- |
| `RNS/Reticulum.py` | `crates/libs/rns-transport`, `crates/apps/reticulumd` | complete | unit, simulated, pinned-python | Deployable daemon, configuration, propagation-node activation, persistence, RPC, graceful shutdown with signed-UDP same-interface route restoration after final pre-retirement checkpoint and a post-retirement replay-hash checkpoint, unified legacy `status`/`daemon_status_ex` runtime visibility, path-table restore status, blackhole state and cached-path eviction, runtime mutation, discovered-interface state, live interfaces, hot-apply policy, typed runtime accessors, and lifecycle helpers. | No generated callable software gap remains; broader runtime/application-policy scenarios and hosted evidence remain separate follow-ups. The final route snapshot covers capture before interface retirement, not later native arrivals; retained-state hours-long #663 resource acceptance remains open ([checkpoint evidence](../performance/path-shutdown-checkpoint-663.md)). |
| `RNS/Identity.py` | `crates/libs/rns-core` | complete | unit, pinned-python | Identity material, hashing, signing, encryption, recall, and key conversion. | No confirmed parity blocker. |
| `RNS/Destination.py` | `crates/libs/rns-core`, `crates/libs/rns-transport` | complete | unit, pinned-python | Destination hashing, descriptors, announces, proof generation and validation, ratchets, known-key stability checks, and bounded request/response enforcement. Single-destination Data delivery proofs are correlated through the packet cache before identity verification. | No generated callable software gap remains; broader scenario and external-client evidence is tracked independently. |
| `RNS/Packet.py` | `crates/libs/rns-core`, `crates/libs/rns-transport` | complete | unit, pinned-python | Framing, serialization, contexts, proofs, receipts, public post-encryption packet-hash correlation, explicit and implicit proof-destination correlation, Python-default link proof context, and header semantics. | No confirmed parity blocker. |
| `RNS/Transport.py` | `crates/libs/rns-transport`, `crates/apps/reticulumd` | partial | unit, simulated, pinned-python | Path and announce handling, bounded four-class priority ingress, early filtering, protocol accounting, same-destination request batching, gravity-aware replacement, dynamic path rebalancing, boundary path requests, path replacement/state/await semantics, routed links/resources/receipts/tunnels, RNS 1.6 extended tunnel synthesis (validated and answered once; Rust synthesizes in the legacy form RNS 1.5.x requires, #822), next-hop formulas, interface lifecycle, discovery and blackhole state, persistence with byte-identical Python path/tunnel snapshot encoding and signed-UDP shutdown/restart coverage, runtime jobs, graceful shutdown, RNS 1.5.2 shared-instance dataplane control, queue defaults, IFAC helpers, profiling results, `announces_from_internal`/`announces_to_internal` policy propagation, per-interface paced-announce queue capacity (pinned 1.5.4: 4,096) and 3-hour queued-announce life, per-kind Python `BITRATE_GUESS` announce-pacing defaults for interfaces without a configured `bitrate`, and focused scoped-request, pacing, duplicate-suppression, MTU, restore/restart, transport-disabled, Rust local-client timing, pinned-Python parent/child predicate plus production announce-ingress queue/cache differential, shared-boundary receive-hop, direct application/restart, and announce-table-admission and shared-transport receipt-handler evidence. | No generated 1.5.2 callable software gap remains; the forward local-client implementation slice now has focused timing and parent/child classification regressions plus pinned TCP/Unix attach-and-fanout, direct application/restart, two-carrier Python Channel/split-Resource forwarding, multi-hop Channel duplicate-delivery and link-request-proof duplicate filtering, application-link reconnect, link-establishment-timeout, scheduled-to-cached announce persistence/restart, same-interface TCP carrier redial with bidirectional packet traffic, two-peer shared-instance path/link/raw-packet recovery with one queued OPPORTUNISTIC LXMF message delivered after Rust daemon replacement, and a mixed Python/Rust two-relay recovery regression that verifies cold route state, fresh bidirectional path rediscovery, resumed LXMF delivery, and fresh raw Resource transfer in both directions after upstream relay restart. A separate isolated pinned-Python test verifies in-flight large DIRECT LXMF Resource retry after upstream restart, exactly-once message delivery, and distinct Link and Resource IDs. Broader reverse-delivery stability, packet/proof duplicate handling, and network evidence remain separate. Focused shared-instance regressions also prove that the parent predicate queues only announces received on accepted/virtual children of a shared owner, while ordinary/shared-owner/ordinary-child announces are cached; a valid announce for a locally hosted destination is neither learned as a remote route nor fanned out with transport enabled or disabled, and local LinkRequests from a virtual child with transport both disabled and enabled each receive exactly one proof back on that child with no sibling/transit packet. Deliberate difference (#889): a relay holds a Link request that has no live path for up to 6 seconds while it asks for a new one, where Python drops it (`tests/held_link_requests.rs`). These are individual software matrix cells only. |
| `#746` local LinkRequest MTU and AutoInterface registration | `rns-transport/src/transport/path.rs`; `rns-transport/src/iface/auto_parts/module_prelude.rs`; daemon `bootstrap_interface_startup_parts/startup_udp.rs` | complete | unit; author-reported LAN trace | Local LinkRequests clamp signalled MTU to the ingress interface before Link construction/proof. AutoInterface host channels register 1196 bytes and virtual peers inherit it. The two `local_link_request_proves_ingress_mtu.rs` regressions cover 262144-to-500 clamping and unchanged 1196-byte requests. The [PR author reports](https://github.com/FreeTAKTeam/LXMF-rs/pull/746) a Pixel 8 Rust host delivering a 1327-byte page to a Python RNS 1.5.4 Mac mini on Wi-Fi after the prior Resource-advertisement decode failure. | The live trace is attributed to the PR description and was not independently repeated by this documentation change. Other platform/carrier combinations, larger Resources, reconnects and sustained operation remain separate; broader Transport/Interfaces row statuses are unchanged. |
| `RNS/Transport.py` local-hop Plain/Group duplicate filtering | `crates/libs/rns-transport/src/transport/inbound_processing.rs` | verified | unit, pinned-python | Production ingress admits repeated non-announce Plain and Group packets at 0–1 hops, rejects mismatched transport IDs before the duplicate bypass (except for shared-instance attachments), and rejects transported packets and invalid announces earlier. | Other packet/proof routing and production-shape cases, queued Link-state behavior, and broad #609 acceptance remain open. |
| `#609` outbound replay membership and generations | `rns-transport` dispatch/cache; daemon replay tests | verified locally | unit, pinned-python, process restart | Failed ordinary, recursive and prepared dispatches preserve proof context without poisoning duplicate membership; accepted standalone dispatch still remembers, while attachments defer to their owner. Frozen packet-class and 21-context differentials, native two-generation threshold/displacement, and Data/LinkRequest/Proof restart replay are named in Verify. | This does not complete the broader shared-instance/routing/recovery matrix or certify production delivery stability. |
| `#609` disabled shared-daemon ordinary Data/proof return | `rns-transport/src/transport/wire_parts/destination_data.rs`; `wire.rs`; `tests/shared_child_data_return.rs` | partial | unit, pinned-python source block | Native Single Data/proof roundtrip covers both local-child directions, implicit/explicit proofs, ordinary-transit rejection, failed handoff, expected ingress, gate-before-consume and one-shot return. Pending reverse routes expire with source contexts and count in occupancy. Verify names the frozen policy regression. | Source-block execution is not live Python socket evidence; other packet classes and broader #609 shared-instance/recovery acceptance remain open. |
| `RNS/Transport.py` announce cache on disk (#780) | `crates/libs/rns-transport/src/transport/announce_table/cache.rs`; `reticulum_path_store/announce_files.rs`; `tests_parts/announce_cache_on_disk.rs`; `crates/apps/reticulumd/src/config_parts/reticulum_runtime_policy.rs` | partial | unit | After a successful path-table save a cached announce is kept only as its packet hash; a path request (and `cached_announce`) reads back the file named by the live path row's packet hash, as pinned `Transport.get_cached_packet` does, without re-verifying the signature. Restore keeps restored announces on disk. Unsaved and retransmission-queued announces stay in memory until written. Cleanup is unchanged and keeps the files current path and tunnel rows name; a regression covers a hash-only entry whose own tunnel file was cleaned while its active row stays answerable. `[reticulum] announce_cache_capacity` bounds the cached count (default 100,000, 0 rejected). | Rust still writes cached announces only in periodic saves (Python writes at receipt), and has no pinned-Python process test or live daemon memory measurement for this change. |
| `RNS/Reticulum.py` `[stamps]` section (#827, #821) | `crates/apps/reticulumd/src/config_parts/stamp_policy.rs`; `crates/apps/reticulumd/src/bin/reticulumd/bootstrap_transport_stamps.rs`; `crates/apps/reticulumd/tests/stamp_policy_e2e.rs`; `docs/network-stamps.md` | partial | unit, simulated | `reticulumd` reads `enforce_stamps`, `stamp_destinations`, `stamp_prs`, `stamp_lrs`, `always_stamp_lrs`, `destination_cost`, `destination_value`, `pr_cost`, `pr_value` and `lr_stamp_timeout` under upstream names, clamps costs like `Reticulum.py`, refuses unknown keys, and logs the effective policy and shared-instance ownership at every start. Generation and enforcement are separate and can each be turned off; enforcement defaults off (upstream: on, and not configurable off). End-to-end tests between configured transports cover announces, path requests, Link requests (no unstamped fallback at an enforcing responder) and restart with the stored stamp reused. | `lr_cost`, `pr_stamp_timeout`, `max_workers` and `worker_niceness` are accepted and ignored; per-interface `destination_cost` / `pr_cost` judge announces and path requests arriving on that interface, reach accepted children and hot-applied reloads, and are reported in extended tunnel synthesis (#821), but discovery records do not carry them yet; a Link request whose key search times out fails the Link with `STAMP_FAILURE` and announced Link costs are restored with the path table after a restart (#821); no RPC/`rnstatus` field shows the policy; strict-mode Python evidence lives in the compatibility matrix (#825). |
| `RNS/Transport.py` cached path restore | `crates/libs/rns-transport/src/transport/reticulum_path_store.rs` | verified | unit | Production path-table save/replacement-transport restore rejects a valid cached announce when its recovered identity is already blackholed, matching the pinned startup predicate; the restore report counts the skipped active route. | One deterministic software cell only; broader #609 restart/retry and Python↔Rust process-level recovery remain open. |
| `RNS/Link.py` | `crates/libs/rns-transport` | complete | unit, pinned-python | Establishment, the per-hop-sized establishment timeout and watchdog close, `Link::request_payload` and `Link::identify_payload` construction, proof validation, bounded request/response correlation, bound-interface enforcement for data/channel fan-out, RTT-derived liveness, protocol close, role-specific close reasons, pinned-Python clean-close and Channel retry-exhaustion traces over TCP, cleanup, and the focused dynamic path-rebalancing slice. Plain Link data is proven only as the receiving destination's `ProofStrategy` (or the Link's own) asks (#860). | No generated callable software gap remains; cross-implementation and external-client evidence is separate. |
| `RNS/Resource.py` | `crates/libs/rns-transport` | complete | unit, simulated, pinned-python | Bounded receive allocation, advertisement validation, retries, receiver-minimum collision-guard serving window, window-local fragment admission and hashmap exhaustion gating, deterministic collision-list regeneration, bz2 compression, adaptive fragment scheduling, timeout/failure events, cancellation, cleanup, split-resource sequencing, ordered reassembly, per-segment metadata, reader-backed source retention, one split segment prepared ahead off the transport and Link locks (#863), whole-resource completion, and the RNS 1.6 `app_flag` (bit 6, set on every segment and on propagated LXMF uploads) and `HASHMAP_IS_EMPTY` request for advertisements without a hashmap (#822). | The active 1.5.2 baseline has its software contract; forward #610 remains partial. The bounded #615 software gate passed the hosted Resource/HIL and exact pinned compatibility lanes, but it does not promote #610 to complete. A bounded independent `rns-rs` profile covers 1 MiB direct/multi-hop transfers, loss recovery, terminal timeout, and latency; pinned-Python cancellation terminal events—including cancellation after data in split segment 2 with production-path `InboundFailed(remote_cancelled)` and Python `FAILED`—bidirectional loss/duplication/reordering and missing-fragment terminal evidence, two-carrier split-Resource forwarding with an exact remote callback, receiver-shutdown terminal outbound failure, reader-backed loss/duplication/reordering and cancellation, terminal source-read failure, a real file-backed split transfer, a real-file truncation terminal-failure trace, a pinned-Python file-like-reader exception/terminal-failure trace, a keepalive-triggered in-flight `OutboundFailed` and successful fresh-Link Resource retry with exact digest, reciprocal Python-initiated timeout/failure/recovery, exact 50 MiB peak-RSS values in both directions under a fixed release-profile process budget (rerun at PR #630 head `0d9b5dd6` with matching SHA-256), and `lxmf-runtime` handling for `OutboundFailed`, `OutboundRejected`, and `OutboundCancelled` are now covered. Python RCL now maps to outbound rejection while ICL maps to inbound failure; local cancel remains distinct. Wider timeout/reconnect fault combinations and broader hosted/physical/soak evidence remain separate from the locally proven #610 terminal-event consumer criterion; physical testing is excluded from this goal. |
| `RNS/Resource.py` receiver retry budget | `crates/libs/rns-transport/src/resource/receiver.rs` | verified | unit | An accepted part or a matching hashmap update restores the inbound retry budget, as `receive_part` and `hashmap_update_packet` do, so only stalls in a row end a transfer with `retry_limit_exhausted`. | Duplicate and unmatched parts do not restore it, while Python restores it for any part on the Link. No live slow-link trace. |
| `#610 Resource sender serving-window anchor` | `crates/libs/rns-transport/src/resource/sender.rs` | verified | unit | A deterministic second-hashmap-boundary request advances `receiver_min_consecutive_height` to the reference formula, emits the matching global hashmap segment/slice, and verifies requests just below, at the inclusive lower bound, and at the exclusive upper bound. | Focused regression evidence only; the broader #610 contract remains partial. |
| `#610 daemon Resource retry-failure consumer` | `crates/apps/reticulumd/src/bin/reticulumd/inbound_worker_parts/inbound_propagation_payload_is_inges_sections/resource_terminal_consumer.rs` | verified | simulated | `production_daemon_consumer_reports_resource_retry_failure_and_cleans_tracking` holds a Resource request through retry exhaustion and verifies the correlated generic `resource-failed` receipt, tracking cleanup, and persisted failure status. `OutboundFailed` is not labeled timeout because the event has no cause and also covers Link teardown/dispatch/construction failures. | One deterministic failure path; broader timeout/reconnect and callback/status coverage remain partial. |
| `#610 Resource compression default and split selection` | `crates/apps/reticulumd/tests/python_channel_interop_parts/resource_size_matrix.rs` | verified | pinned-python | Production Rust/Python Resource paths in both directions verify default compression for compressible input, no compression for incompressible input, explicit compression disablement, and two-segment compressible/incompressible payloads at `2 * MAX_EFFICIENT_SIZE`, with assembled digests, logical size, and sender compression choices. The mixed-peer matrix also composes split transfer, first-segment metadata, and compression; Python verifies exact assembly and metadata, while a focused Rust test confirms the first segment is advertised compressed and the final 15-byte tail remains uncompressed. Pinned Python and Rust agree that uncompressed segment sizing precedes per-segment compression. | The 64 MiB + 1 admission/first-segment correction is unit-tested locally but not transferred in a full mixed-peer run; the broader #610 transfer/callback/failure contract remains partial. |
| `#610 later split-segment cancellation` | `crates/apps/reticulumd/tests/python_channel_interop_parts/resource_faults.rs` | verified | pinned-python, unit | Pinned Python cancels after sending data in split segment 2; production TCP/Link/Resource emits `InboundFailed(remote_cancelled)` and Python reports `FAILED`. `remote_cancel_clears_the_partial_split_assembly_and_reports_failure` asserts active receiver and split-assembly cleanup. | Focused fault regression only; the broader #610 segment/callback matrix remains partial. |
| `#610 Link response packet/Resource selection` | `Transport::send_response` and `crates/apps/reticulumd/tests/python_channel_interop_parts` | verified | pinned-python | Applies the pinned `RNS/Link.py::handle_request` rule to the packed response envelope: packet at or below negotiated MDU, response Resource above it; metadata-bearing file responses always use Resource. Mixed-peer production tests verify exact `mdu - 1`, `mdu`, and `mdu + 1` envelope sizes against the negotiated MDU, packet/Resource selection, and exact response bytes/digests. Since 2026-11-01 `reticulumd` propagation/control request responses (including LXMF `/get`) also use `Transport::send_response`; they previously sent envelopes up to 256 KiB as one packet, which Python drops above the negotiated MDU (`inbound_control_response_tests.rs`; local Python RNS 1.5.7 / LXMF 1.2.1 600-message sync, 0 to 600 delivered). | This selection boundary is verified; broader #610 Resource transfer, callback, failure, and hosted/physical acceptance remain partial. |
| `#610 daemon Resource event observability` | `crates/apps/reticulumd/src/bin/reticulumd/inbound_worker_parts`, `bridge_remote_control_link.rs` | verified locally | unit, simulated | Full terminal-event audit: inbound/outbound completion, generic failure, receiver rejection, local cancellation, remote ICL, SDK deadline, inbound retry exhaustion, Link close, decode failure, and partial split cleanup. SDK results preserve distinct errors and attempt cleanup; daemon receipts/statuses clean outbound tracking; inbound failures log correlation/reason/progress without `Complete`, content, or receipt; terminal-aware bridge waiters return `BrokenPipe` rather than hiding inbound failure behind request timeout. Failed-segment and retry-exhaustion cleanup tests assert one original-hash failure and no retained assembly; daemon tests verify same-Link recovery. | Locally proven by focused and package tests; update the #610 checkbox and close only after the updated PR #638 required checks pass. Wider fault-combination and physical/soak evidence remain separate; physical testing is excluded from this goal. |
| `RNS/Channel.py` | `crates/libs/rns-transport` | complete | unit, pinned-python | Channel packet handling, retry scheduling, negotiated full-link MDU, buffering, ordered receive delivery, callback ordering/short-circuit/panic containment, delivery-on-proof, timeout retry, exhaustion cleanup, and live Rust/Python channel sequence tests. | No confirmed channel parity blocker. |
| `RNS/Buffer.py` | `crates/libs/rns-core`, `crates/libs/rns-transport` | complete | unit, pinned-python | Packet buffers and stream readers/writers use the negotiated Channel MDU minus the two-byte stream header while retaining compression bounds. | No confirmed parity blocker. |
| `RNS/Interfaces/*` | `crates/libs/rns-transport`, `crates/apps/reticulumd` | partial | unit, simulated, prepared-host, pinned-python, hardware-unverified | Configuration, framing, startup, reconnect, runtime status/mutation, management, teardown, interface gravity, live IFAC flag-policy accounting, packet decoding from one locked IFAC context for both authentication and verified-wire provenance across reconfiguration, configured TCP carrier ingress/egress with pinned Python Channel/Resource and daemon LXMF bidirectional evidence, plus Backbone listener IFAC ingress/egress with pinned-Python daemon LXMF bidirectional evidence, accepted-client IFAC inheritance, and wrong-credential rejection before peer admission after restart; authenticated Python/Rust UDP Channel traffic and Resource transfers in both directions on a Rust-initiated Link, separate-process `lxmd`/`reticulumd` UDP IFAC traces for bidirectional direct LXMF delivery with an active Python link and zero violations, wrong-credential rejection before peer/message admission, plaintext, invalid-tag, truncated, and valid-authenticated-but-tampered frame rejection before route/message admission, plus live UDP credential rotation, old-key rejection, daemon restart, identity continuity, and a Python-owned IFAC UDP shared instance with an attached Rust client and separate Python peer; invalid IFAC hot-apply returns a static `CONFIG_INVALID_IFAC` RPC response without displacing the active authenticated configuration, while plaintext remains rejected after restart; malformed IFAC startup credentials and invalid tag size are rejected without starting the interface and expose safe `list_interfaces` diagnostics; IFAC-enabled UDP bind failure is reported safely in best-effort startup and rejects strict startup before a daemon context is returned; IFAC-configured TCP listener bind failure is exposed as a sanitized `tcp.listener_status.bind_error` with zero accepted clients; focused virtual-child ingress policy, Pipe worker authenticated HDLC loopback, serial-stream wrong-key rejection plus authenticated ingress/egress, and KISS/AX.25 stream wrong-key rejection, authenticated ingress/egress, and runtime-counter regressions. Backbone child traffic/limiter aggregation and blocked-IP statistics, loopback carriers, fake-SAM, PTY/fake-TCP, deterministic Meshtastic faults, BLE mocks, device-management state machines, per-interface `announces_from_internal`/`announces_to_internal` policy carried through startup and hot-apply onto virtual children, and pinned-Python interface probes. | TCP/UDP, Backbone, Pipe, serial and KISS streams, and the tested shared-instance/virtual-child software paths are evidenced; IFAC invalid-credential/size configuration and hot-apply rejection now have focused safe-diagnostic/error/rollback evidence; other carrier-family/support-matrix acceptance remains open, as do general configuration-parse reporting, physical-device and public-network rows (`hardware-unverified`). |
| `#614 Pipe subprocess lifecycle` | `crates/libs/rns-transport/src/iface/pipe_tests.rs`; `tools/scripts/pipe-fake-subprocess-smoke.sh`; `.github/workflows/verify.yml` | verified | unit, process smoke, PR Verify automation | The Linux production Pipe worker observes child exit, respawns once, and reaps on normal cancellation. A worker-abort regression verifies Tokio child `kill_on_drop` terminates the subprocess when task cancellation bypasses explicit cleanup. Configured `reticulumd` startup reports running status; a local peer echoes an actual scheduled HDLC-framed announce with nonzero daemon RX/TX counters; SIGINT shutdown exits and reaps the peer. The PR-level Verify workflow runs the smoke and uploads its report/logs. | Linux software evidence only; the updated-head hosted rerun is pending, and Windows/macOS Pipe behavior, independent remote-peer interoperability, and physical acceptance remain unverified. See `docs/goals/reticulum-reference-parity-605/evidence/614-pipe-lifecycle.md`. |
| `#614 UDP worker cancellation teardown` | `crates/libs/rns-transport/src/iface/udp_tests.rs` | verified | unit, simulated | `udp_interface_cancellation_closes_worker_and_releases_bound_port` starts the production UDP worker on loopback, observes `bound`, cancels it, verifies `closed`, and immediately rebinds the released port. | This row covers worker cancellation only; configured daemon packet flow and restart are recorded in the adjacent #614 UDP loopback row. Other platforms and the wider #614 interface-family matrix remain partial. |
| `#614 configured UDP packet loopback and restart` | `tools/scripts/udp-configured-packet-smoke.sh`; `.github/workflows/ci.yml` | verified | daemon process smoke, loopback | Strict configured `UDPInterface` startup sends a valid packet to a local peer, returns the exact datagram bytes to the daemon, observes positive live RX/TX counters, shuts down cleanly, and restarts on the same configured ports. The focused Linux CI job runs this smoke and uploads its JSON report. | Linux software evidence for one unicast loopback trace only; multicast, multi-host, cross-platform, mobile, physical, and wider #614 interface-family acceptance remain open. See `docs/goals/reticulum-reference-parity-605/evidence/614-native-interfaces.md`. |
| `#614 TCP client carrier reconnect ingress` | `crates/libs/rns-transport/src/iface/tcp_client/tests/issue_614_reconnected_stream.rs` | verified | unit, loopback | A stable loopback TCP client stream is closed, the production worker reconnects and emits its reconnect event, and a valid HDLC packet sent on the replacement stream reaches the interface receive channel with exact payload and positive runtime RX bytes; cancellation reports `closed`. | Focused software data-plane recovery only; no Python socket-pair trace, cross-platform, public-network, physical, or full #614 acceptance claim. See `docs/goals/reticulum-reference-parity-605/evidence/614-native-interfaces.md`. |
| `RNS/Discovery.py` | `crates/libs/rns-transport`, `crates/apps/reticulumd` | complete | unit, simulated, pinned-python | Python-shaped interface-discovery persistence, filtering, age status, expiry and ordering; announce MessagePack encoding/decoding, the RNS 1.5 default stamp value, ingest of RNS 1.6.2 non-expanded discovery stamps before the 20-round LXStamper workblock (pinned-Python vector) that Rust still mines for RNS 1.5.x peers (#818), source/endpoint/operator validation, TCP-client publication, live daemon publication and ingestion of authorized plain or shared-network-identity encrypted discovery announces, deterministic announce scheduling, autoconnect/monitor/teardown planning, blackhole-update scheduling/merge/atomic persistence, and live AutoInterface discovery and peer runtime. Rust maps Python thread-owned side effects to deterministic lifecycle plans consumed at daemon/transport boundaries. | No generated public-callable software gap remains in `Discovery.py`; physical carrier and public-network evidence stay outside this implementation axis. |
| `RNS/Resolver.py` | `crates/libs/rns-transport`, `crates/apps/reticulumd` | complete | unit, pinned-python | The pinned Python surface contains only the intentionally no-op `resolve_identity`; the active Python-reference workflow probes that behavior. Rust additionally provides cache lookup, restored path-table identity lookup from cached announces, cacheless path save filtering, Python-format stale path-table row suppression, missing/malformed/mismatched cached-announce tolerance for active and tunnel restore, persisted announce-identity lookup, daemon `path_status`/already-known `request_path` visibility, and `_runtime.reticulum.path_table_restore` status. | No confirmed parity blocker. |
| `RNS/Cryptography/*` | `crates/libs/rns-core` | complete | unit, pinned-python | Required Reticulum primitives used by identities, packets, links, and receipts. | No confirmed parity blocker. |
| `#609 Resource after mixed-relay restart` | `crates/apps/lxmf-cli/tests/python_lxmd_remote_relay_parts/shared_instance_daemon.rs` | verified | pinned-python | After upstream Rust relay replacement and fresh multi-hop path/Link recovery, pinned Python endpoint A transfers a 131,101-byte production `RNS.Resource` to endpoint B and B sends a 98,317-byte Resource back; each receiver verifies exact size, SHA-256, and metadata, and each sender observes `Resource.COMPLETE`. The combined bidirectional DIRECT-message test establishes B's active backchannel to A after A-to-B and before B-to-A, then verifies each sender's delivered state without requiring the unused reverse backchannel after the last send. This test-ordering barrier changes no production behavior; the final form passed three consecutive isolated runs (22.40s, 50.42s, 22.41s) after an earlier barrier form later reproduced a 50%-progress timeout. | At code head 28587bf46f12fa00c3ca3f0c76fba5925123f4f0, hosted PR HIL run 36104934995 and independent evidence run 36104935067 passed. Deeper relay replacement and the remaining #609 acceptance matrix remain open. |
| `#609 queued DIRECT delivery after upstream restart` | `crates/apps/lxmf-cli/tests/python_lxmd_remote_relay_parts/direct_restart.rs` | verified | pinned-python | A focused production-path test queues one DIRECT LXMF message while the upstream Rust relay is stopped, clears its route state, restarts it, relearns Python routes, and verifies terminal `delivered` plus exactly one exact-payload receiver entry. Two consecutive isolated ignored runs passed against pinned Python Reticulum/LXMF. | One deterministic DIRECT queued-message recovery shape only; broader restart, duplicate/proof, and transport-matrix acceptance remains open. |
| `#609 queued OPPORTUNISTIC retry after Rust relay replacement` | `crates/apps/lxmf-cli/tests/python_lxmd_remote_relay_parts/shared_instance_daemon.rs`; `crates/apps/lxmf-cli/tests/support/python_lxmf_endpoint.py` | verified | pinned-python | In a production shared-instance path, a deterministic one-shot fault drops the first outbound LXMF DATA/NONE packet. After one attempt the message remains retryable; the Rust relay is replaced, paths are relearned, a matching retry crosses the replacement relay, the receiver stores exactly one message, and the sender observes `delivered` after at least two attempts. The focused regression passed twice against pinned Python RNS/LXMF. | One opportunistic message and one relay replacement only; DIRECT/Resource variants, deeper relay replacement, and broader #609 acceptance remain open. |
| `#609 Python LXMRouter delivered-ID cache after process restart` | `crates/apps/lxmf-cli/tests/python_lxmd_remote_relay_parts/python_router_restart.rs`; `crates/apps/lxmf-cli/tests/support/python_lxmf_endpoint.py` | verified | pinned-python | The reference Python endpoint delivers a Rust message, gracefully flushes `LXMRouter` state, then restarts with the same identity/storage while the Rust daemon remains alive. The exact transient ID remains a production `has_message()` hit after restart, and fresh Rust→Python and Python→Rust production-path messages complete; the post-restart Rust send reaches terminal `delivered` and exactly one Python callback. Verified on LXMF `727830cefda83d9c6e3982b48675425f3f988f9c` and Reticulum `99de23c040d507e3fefca19e87b182302902725d`. | Confirms delivered-ID cache restoration, not replay of the same network packet/proof; queued outbound messages are not persisted by the Python reference. Broader #609 retry, duplicate-packet, and multi-relay acceptance remains open. |
| `#609 exact packet/proof replay after standalone restart` | `crates/libs/rns-transport/src/transport/packet_cache.rs`; `crates/libs/rns-transport/src/transport/packet_disk_cache.rs`; `crates/libs/rns-transport/src/transport/tests_parts/packet_replay_restart.rs`; `crates/apps/reticulumd/src/bin/reticulumd/{announce_persistence.rs,tests_parts/bootstrap_restores_path_cache.rs}`; `crates/apps/reticulumd/tests/packet_replay_process_restart.rs` | verified | unit, pinned-python-source | The pinned Python Reticulum `99de23c040d507e3fefca19e87b182302902725d` reloads and persists concatenated 32-byte hashes in `packet_hashlist.raw` and filters exact hashes including ordinary proofs. Rust bootstrap restores the cache before ingress and preserves its legacy MessagePack reader. Three standalone `reticulumd` process tests independently admit Proof, Data and LinkRequest and filter duplicates, gracefully stop, restart on the same storage, and filter exact replay at production TCP ingress; shutdown also attempts path-table persistence if hashlist saving fails. A separate regression now verifies ResourceProof retransmission admission per the pinned context exception. | Exact Proof/Data/LinkRequest restart and ResourceProof duplicate admission; native generation rotation is covered separately above. Broader production retransmission and #609 routing/recovery acceptance remain open. |
| `#609 in-flight DIRECT Resource retry after upstream restart` | `crates/apps/lxmf-cli/tests/python_lxmd_remote_relay_parts/inflight_resource_retry.rs`; `crates/apps/lxmf-cli/tests/support/python_lxmf_endpoint.py` | verified | pinned-python | A test-only Resource request gate leaves a 1.5 MB DIRECT LXMF Resource transferring but incomplete; after the upstream Rust relay restarts with its route store cleared, endpoint paths are relearned and the message arrives exactly once using distinct Link and Resource IDs. The isolated ignored test passed twice locally (32.87s, 32.91s). | Focused retry evidence only; broad reverse-delivery stability, deeper relay replacement, and the remaining #609 acceptance matrix remain open. |
| `#609 unknown shared-owner LinkRequest handoff` | `crates/libs/rns-transport/src/transport/path_parts/unknown_owner_local_link_request.rs`; `crates/libs/rns-transport/src/transport/tests_parts/shared_owner_unknown_link_request.rs` | verified | unit | A transport-enabled connected shared-instance client forwards an unknown LinkRequest only to its unique outgoing shared interface as Type 1, clamps advertised MTU, and stores the pending proof return route; an identity-less proof is accepted only from that recorded owner interface, while ordinary transit, wrong-interface, and non-Link-destination proofs remain rejected. | Focused handler/link-table regressions plus pinned-Python tests for post-restart opportunistic delivery, bidirectional Resources, and isolated in-flight Resource retry; broader #609 acceptance remains unverified. |
| `#609 ResourceProof retransmission admission` | `crates/libs/rns-transport/src/transport/inbound_processing.rs`; `crates/libs/rns-transport/src/transport/tests_parts/module_prelude.rs` | verified | unit, pinned-python | Repeated Link ResourceProof packets pass the production duplicate filter, matching pinned `RNS/Transport.py::packet_filter`'s unconditional `RESOURCE_PRF` exception so the resource state machine can validate retransmitted proofs. | One retransmission class only; frozen Cartesian/context and native generation coverage is recorded separately above. Broader production proof/routing combinations remain unverified. |
| `#609 Resource retransmission admission` | `crates/libs/rns-transport/src/transport/inbound_processing.rs`; `crates/libs/rns-transport/src/transport/tests_parts/module_prelude.rs` | verified | unit, pinned-python-source | Repeated identical Link Resource packets pass the production duplicate filter, matching pinned `RNS/Transport.py::packet_filter`'s unconditional `RESOURCE` exception. The regression failed before the fix. | One production packet context only; frozen Cartesian/context and native generation coverage is recorded separately above. Other production retransmission/routing combinations and broader #609 acceptance remain open. |
| `RNS/Utilities/*` | `crates/apps/rns-tools`; `crates/apps/rns-tools/tests/rncp_strict_stamps_python_interop.rs` | partial | unit, process, simulated, pinned-python, hardware-unverified | `rncp`, `rnsh` and `rngit` stamp announces (25.0, stored beside `--identity` or in `--stamp-store`), path requests (15.8) and Link requests as RNS 1.6.2 tools do, and `--no-stamps` turns it off; `rncp` sends to and receives from strict Python RNS 1.6.2 with pre-mined stamps (#821). Canonical `rnx`, `rnsd`, `rnstatus`, `rnpath`, `rnodeconf`, `rncp`, `rnid`, `rnir`, `rnpkg`, `rnprobe`, `rnsh`, and `rngit` binaries cover daemon/status delegation, scoped path requests, gravity display, blocked-IP statistics, radio management, identity persistence, binary-safe copy, probe status, isolated shell execution, and transport-neutral repository/release/permission/work-item/Git-bundle workflows. Production Rust `rngit fetch` and one explicit-ref `push` path now exchange real Git bundles with the pinned Python service; focused process tests verify commit IDs and binary blob bytes in both directions. The Rust `git-remote-rns` helper also passes real Git capability discovery/list and fetch against the pinned Python service, with the exact fetched commit and blob verified; remote-helper push is not claimed. Native `rnsh` TCP/Link/Channel evidence covers authentication, command policy, stream forwarding, timeout and remote-child reaping, channel-window retry and queue failure handling; the listener now creates a controlling PTY for terminal requests, applies initial rows/columns/pixel size and later `WindowSize` updates, and binds child I/O/exit/cancellation to its Link-owned task. Production process tests also cover PTY-stdin/piped-outputs and piped-stdin/shared-PTY-outputs, while all-pipe requests retain pipe-backed stdio. `rncp` has two-process Resource send/fetch and save-failure tests, authenticated pinned-Python transfer roles (including compression, overwrite and metadata-driven save), concurrent clients, restart persistence, interrupted transfers and adaptive timeout evidence. `rnpath` has live daemon RPC discovery against a pinned-Python peer. `rngit` has pinned-Python list/fetch/push/delete/create/sync/fork/mirror service coverage with bundle/ref/repository effects. `nomadnet` compatibility covers pinned-Python page/file requests, denial, rendered content, raw media Resources and live PNG-to-WebP conversion. | #611/#612/#613 remain partial pending broader failure/restart and reverse-listener roles, Python allow-list/jail/overwrite roles, remaining `rngit` page/media/error and network workflows, Reticulum-source cloning, signature validation, other rendering/conversion backends, and the complete utility behavior matrix. Remote-helper push/deletion, batching, configured initial-branch variation, and broader #611 acceptance remain open. Two mixed descriptor combinations are now verified, but mixed controlling-terminal semantics, other combinations, public/multi-hop behavior and physical evidence remain open or excluded. See `evidence/611-utilities.md`. |
| `#611 rngit production CLI and Git remote-helper fetch` | `crates/apps/rns-tools/tests/rngit_cli_python_fetch.rs`; `rngit_parts/network_fetch.rs`; `rngit_parts/remote_helper.rs` | verified | process, pinned-python | Separate Rust CLI/helper and pinned Python service processes exchange Git bundles over Reticulum. The production `git-remote-rns` helper is discovered by real `git ls-remote` and `git fetch` commands; the helper lists the Python ref, imports the fetched bundle into Git's object store, and checks the requested object. Tests verify exact advertised/fetched commit IDs and binary blob bytes. The existing direct CLI path also verifies push. Reference is pinned to Reticulum `99de23c040d507e3fefca19e87b182302902725d`. | Remote-helper push/deletion, batching, force updates, configured initial-branch variation, and broader #611 utility acceptance remain open. |
| `#611 rnsh listener PTY and resize` | `crates/apps/rns-tools/tests/rnsh_process.rs`; `rnsh_parts/pty.rs` | verified | unit, process, simulated | A controlling-terminal child observes initial `31x101` and resized `42x120` dimensions; the PTY-reported size also verifies initial and updated pixel dimensions. The loopback test exercises ExecuteCommand terminal flags, client SIGWINCH, listener WindowSize handling, output, and exit. | The resize/controlling-terminal case is all-terminal mode; mixed descriptors have separate bounded coverage, and the wider #611 rnsh matrix remains open. |
| `#611 rnsh mixed per-stream stdio modes` | `crates/apps/rns-tools/tests/rnsh_process.rs`; `rnsh_parts/process/mixed.rs` | verified | process, simulated, frozen-python-source | Separate Rust CLI and listener processes cover PTY stdin with stdout/stderr pipes, and piped stdin with stdout/stderr sharing a PTY. Assertions check each child descriptor with `isatty`, input delivery, output routing, and remote exit status. The second case verifies builder-owned PTY descriptors are released and Linux PTY-master EIO ends the output stream. Frozen Python `99de23c040d507e3fefca19e87b182302902725d` independently assigns each requested child descriptor. | Two Unix mixed modes only; not an exact Python-process differential and does not verify controlling-terminal/session/process-group/termios parity for mixed descriptors. Other flag combinations and the wider #611 rnsh matrix remain open. |
| `#611 rnsh denied identity CLI failure` | `crates/apps/rns-tools/tests/rnsh_process.rs`; `rnsh_parts/network.rs` | verified | process, simulated | A separate Rust CLI client identifies over the production TCP/Link path; the authenticated listener returns the frozen Python fatal error `Identity not allowed` before Link teardown. The client exits 1, reports the reason on stderr, and does not execute the requested command. | One authorization rejection on software loopback only; other #611 failure cases and the wider utility matrix remain open. |
| `#611 rncp slow-path timeout` | `crates/apps/rns-tools` | verified | process | A delayed/rate-limited TCP proxy delays the first server response by two seconds and each 256-byte chunk by 25 ms in both directions; an 8 KiB send completes with `--timeout 1` and exact saved bytes. | Software-shaped loopback evidence only; it does not claim carrier-specific or physical timing and does not complete the broader #611 utility matrix. |
| `#611 rncp path-discovery timeout output` | `crates/apps/rns-tools/tests/rncp_process.rs` | verified | process | The Rust CLI pins the requested-destination progress line on stdout, `rncp: path discovery timed out` on stderr, and exit status `1`. | Rust process evidence only; the separate exact-target Python/Rust transcript comparison records reference-specific output/status differences, and the broader #611 matrix remains open. |
| `#611 rncp missing save directory status` | `crates/apps/rns-tools/tests/rncp_process.rs` | verified | process, frozen-python-source | Missing `--save` directory returns `Output directory not found` and status `3`, matching pinned `rncp.listen`'s `RNS.exit(3)` branch. | Missing-directory startup only; writable and permission-denied cases plus broader #611 utility parity remain open. |
| `#611 rnid binary file signing` | `crates/apps/rns-tools/tests/rnid_python_sign.rs`; `crates/apps/rns-tools/src/bin/rnid.rs` | verified | process, pinned-python | Reference-style `--identity <file> --sign <path>...` (`-i`/`-s`) writes default SHA-256/MessagePack `.rsg` files for multiple binary inputs. Pinned Python and Rust no-force processes leave the existing second output unchanged and return status `11` with the exact unprefixed diagnostic on stdout. `--force` replaces it; Python validates both Rust signatures and rejects one-byte payload tampering with status `10`. | `--raw`/alternate encodings, Rust verification, imports/exports, network identity requests, encryption, and the broader #611 utility matrix remain open. |
| `#611 rnid signed-file validation` | `crates/apps/rns-tools/tests/rnid_python_validate.rs`; `crates/apps/rns-tools/src/bin/rnid.rs` | verified | process, pinned-python | Native `--validate <payload-or-.rsg>` validates the frozen Python binary signed envelope. Python and Rust both accept the unchanged binary payload and both reject a changed byte with status `10`; Rust accepts either path form. | `--raw`, identity import/export, network identity requests, encryption, and the broader #611 utility matrix remain open. |
| `#611 rnpath daemon unavailable` | `crates/apps/rns-tools/tests/rnpath_daemon_unavailable.rs` | verified | process | The production CLI targets a reserved-then-closed local RPC endpoint and returns failure with empty stdout and a connection-refused diagnostic. | Daemon-boundary only; no transport or Python peer is involved, and the broader #611 utility matrix remains partial. |
| `#611 rnpath path-table listing` | `crates/apps/rns-tools/tests/rnpath_python_table.rs`; `crates/apps/reticulumd/src/bin/reticulumd/tcp_client_path_table.rs`; `crates/libs/rns-transport/src/iface_parts/interfacemanager_management.rs`; `crates/libs/rns-transport/src/transport/tests_parts/path_table_api.rs`; `crates/libs/rns-rpc/src/rpc/daemon/tests/path_rpc.rs`; `crates/apps/reticulumd/src/bin/reticulumd/bridge_path_lookup_extra_tests.rs`; `crates/apps/rns-tools/src/bin/shared/rnpath.rs` | verified | unit, mock-rpc, pinned-python, simulated | `get_path_table` returns Python-shaped route fields, applies `max_hops`, and the CLI sorts by interface then hop count; positional destination filters human output while JSON retains all rows like pinned Python. The ignored live loopback differential compares a non-empty Rust CLI JSON row with frozen-Python `get_path_table()` after a Python peer announces: destination, via, one-hop count, and the exact TCP-client `interface` string match; expiry values are numeric. Formatter unit tests cover IPv4 and IPv6 bracket behavior; hot-apply tests verify endpoint replacement refreshes metadata without changing the ordinary display name. | Only configured TCP clients with explicit name and endpoint are represented as `TCPInterface[name/host:port]`; other interface families/incomplete metadata retain the existing fallback and are not claimed as Python-equivalent. Broader #611 acceptance remains open. |
| `#611 rnprobe invalid probe count` | `crates/apps/rns-tools/tests/rnprobe_python_interop.rs` | verified | pinned-python | The Rust and frozen Python `rnprobe` processes both reject `--probes not-an-integer` with exit status 2 and their corresponding invalid-integer diagnostics. | One malformed-option case only; the broader #611 utility matrix remains partial. |
| `#611 rnprobe missing destination` | `crates/apps/rns-tools/tests/rnprobe_python_interop.rs`; `crates/apps/rns-tools/src/bin/rnprobe.rs` | verified | pinned-python, process | With only `rnstransport.probe` supplied, frozen Python and Rust both print CLI help and exit 0 without starting network activity; the regression checks both success statuses, help output, and empty stderr. Exact help formatting remains parser-specific. | One missing-argument behavior only; broader `rnprobe` option and #611 utility parity remain partial. |
| `#611 rnprobe successful path discovery` | `crates/apps/rns-tools/tests/rnprobe_python_interop.rs` | verified | pinned-python, simulated | Native Rust `rnprobe` starts through live daemon RPC before the separate pinned-Python `rnstransport.probe` responder announces; the isolated TCP workflow then verifies the destination, two sent probes, two delivered replies, per-probe statuses, and bounded process completion. Verify pins and checks out Reticulum `99de23c040d507e3fefca19e87b182302902725d`. | Software loopback success only; CLI option/failure, broader restart coverage, multi-hop, public-network, and physical evidence plus the broader #611 matrix remain open. |
| `#611 rnprobe shared-daemon reuse` | `crates/apps/rns-tools/tests/rnprobe_python_interop.rs` | verified | pinned-python, simulated, process | Two separate native `rnprobe` client processes run sequentially through one live Rust daemon against one pinned-Python responder. The first discovers the late announce; both invocations deliver two probes and report per-probe success, demonstrating reuse of the daemon's learned production-transport path. Verify pins the peer to `99de23c040d507e3fefca19e87b182302902725d`. | Sequential shared-daemon use only; daemon restart is covered by a separate bounded regression, while concurrent clients, multi-hop/public networks, and physical evidence remain open. |
| `#611 rnprobe after Rust daemon restart` | `crates/apps/rns-tools/tests/rnprobe_python_interop.rs` | verified | pinned-python, simulated, process | A native `rnprobe` process delivers two probes through a Rust daemon, which is gracefully stopped and restarted against the same state database and TCP RPC endpoint while the pinned-Python destination remains live. After the restarted daemon is ready, a fresh Python announce is released and a second `rnprobe` process again reports two delivered probes. Verify pins the peer to Reticulum `99de23c040d507e3fefca19e87b182302902725d`. | One graceful software-loopback restart with an announcing Python peer; no crash recovery, concurrent clients, multi-hop/public networks, physical evidence, or broad utility parity claim. |
| `#611 rnprobe known-path/no-proof production failure` | `crates/apps/rns-tools/tests/rnprobe_python_interop.rs` | verified | pinned-python, simulated | A pinned Python destination announces without proving probes; native Rust `rnprobe` exercises live daemon RPC and transport dispatch, then returns one `timeout`, zero replies, 100% loss JSON, and exit status 2. The CLI exit mapping separately has unit coverage; frozen `rnprobe.py` confirms timeout/loss behavior and exit status. Verify pins and checks out Reticulum `99de23c040d507e3fefca19e87b182302902725d`. | One known-path/no-proof production failure case only; other `rnprobe` failures, additional restart scenarios, multi-hop, public-network, and physical evidence plus the broader #611 matrix remain open. |
| `#611 rnprobe daemon authorization rejection` | `crates/apps/rns-tools/tests/rnprobe_cli.rs` | verified | mock-rpc, process | A mock daemon rejects the probe as unauthorized; the production CLI exits 1, prints contextual failure on stderr, and emits no stdout result. | CLI-to-daemon error-boundary evidence only; no live authorization/transport or Python comparison, and the broader utility matrix remains partial. |
| `#611 rnstatus -R remote management` | `crates/apps/rns-tools`; `crates/apps/reticulumd` | open gap | frozen-python-source | Frozen Reticulum `99de23c040d507e3fefca19e87b182302902725d` uses an authenticated Link to the distinct `rnstransport.remote.management` destination. Remote service enablement and the `remote_management_allowed` identified-identity ACL gate `/status`; the response contains interface stats and optional link-count/profiling fields. Rust has the enable flag but lacks the allow-list, destination registration, and request route. The propagation-control endpoint and broad daemon status are not parity substitutes. [Pinned client](https://github.com/markqvist/Reticulum/blob/99de23c040d507e3fefca19e87b182302902725d/RNS/Utilities/rnstatus.py#L66-L157), [service](https://github.com/markqvist/Reticulum/blob/99de23c040d507e3fefca19e87b182302902725d/RNS/Transport.py#L3325-L3343), [destination policy](https://github.com/markqvist/Reticulum/blob/99de23c040d507e3fefca19e87b182302902725d/RNS/Destination.py#L381-L398). | Not implemented; software gap recorded only. No acceptance completion is claimed; #611 remains partial. |
| `#611 rnsd example configuration` | `crates/apps/rns-tools/tests/rnsd_python_example_config.rs`; `crates/apps/rns-tools/src/bin/rnsd_example_config.txt` | verified | process, pinned-python | Rust `rnsd --exampleconfig` prints the frozen Python configuration example byte-for-byte and exits successfully without launching `reticulumd`; the differential pins Reticulum `99de23c040d507e3fefca19e87b182302902725d`. | One utility option only; daemon launch modes and the broader #611 utility matrix remain partial. |
| `#612 rngit permission-update failures` | `crates/apps/rns-tools/src/bin/rngit_parts` | verified | unit | A failed configured-policy refresh after malformed sidecar input, resolver execution failure during refresh, and failed atomic sidecar replacement preserve the loaded policy/cache. | Local failure-path evidence only; the broader #612 network, storage-fault, and behavioral matrix remains partial. |
| `#612 rngit malformed persisted work view` | `crates/apps/rns-tools/src/bin/rngit_parts` | verified | unit, pinned-python | Rejects invalid MessagePack and trailing bytes, and returns the reference-compatible `REMOTE_FAIL` / `Error loading document` response through a production Link to the pinned Python CLI. | Bounded view-path evidence only; other corrupt-document operations and the broader #612 matrix remain partial. |
| `#612 rngit binary comment content` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_mutations.rs,issue_612_comment_binary_content_differential_tests.rs}` | verified | pinned-python | Authorized `comment` requests with MessagePack binary content match pinned Python's success response and ASCII-whitespace trimming; both production handlers persist the same byte-valued comment content. Verify runs the differential against the pinned reference. | One binary-content case only; other comment shapes/errors and the broader #612 operation/permission matrix remain open. |
| `#612 rngit work metadata shapes` | `crates/apps/rns-tools/src/bin/rngit_parts` | verified | unit | Missing metadata uses Python's `Untitled`/`markdown` defaults; missing `edited` is zero in list/view/comment even when `created` is present; malformed comment metadata is skipped, malformed root metadata fails view with `Remote error` and is skipped by list, and an empty root fails view with `Error loading document`. | Local handler fixtures only; mixed-peer shape/error coverage and broader #612 acceptance remain open. |
| `#612 rngit complete authorization and request errors` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_complete_authorization_differential_tests.rs` | verified | pinned-python | Production `handle_work` comparisons match exact status/body and active/completed directory state for denied write access, missing `doc_id`, and malformed `doc_id`. | Three bounded `complete` failure cases only; other operation-specific gates, broader permissions, and live-Link evidence remain open. |
| `#612 rngit successful work completion` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_complete_success_differential_tests.rs` | verified | pinned-python | With repository read/write/interact access and an active document authored by the requesting identity, pinned Python and Rust production handlers return byte-identical status/body and move `active/7` to `completed/7`. | One successful `complete` state transition; other operation cases and the full #612 operation/permission matrix remain open. |
| `#612 rngit activate proposed work success` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_activate_success_differential_tests.rs`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | The production Python `handle_work` and Rust `handle_work_request` handlers return `RES_OK` with exact MessagePack body bytes for `{id: 9, scope: "active"}` and move `proposed/9` to `active/9`; permission resolvers are stubbed to isolate the transition. | One successful activation transition from `proposed`; other activation authorization/error cases and the full #612 matrix remain open. |
| `#612 rngit concurrent work mutation contract` | pinned RNS 1.5.4 `RNS/Link.py` and `RNS/Utilities/rngit/server.py`; Rust `rngit_parts/network.rs`, `work_documents.rs`, `issue_612_concurrency_tests.rs` | verified | source, unit, pinned-python | Python dispatches packet and Resource requests on independent daemon threads; its work ID allocation is scan-then-use and document writes share a fixed `<path>.tmp`, with no work-storage lock. Rust serializes Git handlers within one server process and reserves create directories with exclusive `create_dir`; eight concurrent cloned local nodes and four concurrent Python clients to one Rust service verify unique created roots. | Python provides no atomic concurrent-update contract; same-document edits/comments and comment-ID races are unspecified. Multiple processes sharing a work root are unsupported/undefined because neither implementation has a cross-process storage lock or transaction contract. This resolves only acceptance row 3's contract; it does not establish broad #612 acceptance. |
| `#612 rngit malformed work request envelope` | `crates/apps/rns-tools/src/bin/rngit_parts` | verified | unit, source | Missing/wrong-typed numeric repository keys and a missing operation return exact error codes/bodies through `handle_request` without changing repository/work/permission filesystem state. Missing operation is validated before read authorization, matching pinned Python `handle_work`. | Local handler-only regression plus pinned-source comparison; no new mixed-peer request trace, and broader #612 acceptance remains open. |
| `#612 rngit work view missing document ID` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,issue_612_view_missing_id_differential_tests.rs}` | verified | pinned-python | An authorized `view` request without `doc_id` returns `INVALID_REQ` / `No document ID specified` in both frozen Python `handle_work` and Rust `handle_work_request`; neither creates work storage. | One focused local production-handler differential; other operation-specific malformed requests and broad #612 acceptance remain partial. |
| `#612 rngit create/propose missing-signature precedence` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_documents.rs,issue_612_create_signature_precedence_differential_tests.rs}` | verified | pinned-python | For both operations with empty title/content and no signature, pinned Python and Rust production handlers return `INVALID_REQ` / `No signature provided` and leave the work root absent; Rust now validates signatures before required-content fields. | One bounded request-error ordering case; other create/propose validation branches and broad #612 acceptance remain open. |
| `#612 rngit float work-view document IDs` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,issue_612_view_float_id_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | The ignored production-handler differential matches Python's `int()` coercion and exact status/MessagePack body for `doc_id=7.9` resolving to document `7` and `doc_id=-0.1` resolving to document `0`. | Only these two float values are covered; non-finite and out-of-range values, other fractional/negative boundaries, other numeric representations, and broad #612 acceptance remain unverified/partial. |
| `#612 rngit complete float document ID` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_mutations.rs,issue_612_complete_success_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | The production-handler differential submits `complete` with `doc_id=7.9`. Python's `int()` conversion completes document `7`; Rust now reuses the shared document-ID coercion and matches the exact status/body and active-to-completed directory transition. | One operation and fractional ID only; other transition ID shapes, authorization/error combinations, and broad #612 acceptance remain open. |
| `#612 rngit unknown work-list scope` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,work_documents.rs,issue_612_list_unknown_scope_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | An ignored production-handler differential for `operation=list, scope=unknown` returns `RES_OK` and byte-identical MessagePack containing empty `active`, `completed`, and `proposed` arrays in Rust and pinned Python. | One request-shape edge only; other list scopes, operation authorization/errors, and broad #612 acceptance remain open. |
| `#612 rngit document-admin work completion` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_permission_refresh_tests.rs`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | unit, source | A production-handler regression creates work under repository read/write/interact rights, applies a document-scoped admin sidecar, then completes the item as that admin and checks the completed-root side effect. Pinned source confirms the corresponding completion authorization rule. | Local unit/source evidence, not an executable Python differential; other permission combinations and broad #612 acceptance remain open. |
| `#612 rngit unreadable work completion` | `crates/apps/rns-tools/src/bin/rngit_parts` | verified | unit | Completing an existing work directory with an unreadable root returns `REMOTE_FAIL` / `Error loading document` and leaves the directory in place, matching the pinned Python handler. | One local failure path; other corrupt-document operations remain open. |
| `#612 rngit delete scope lookup` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,work_storage.rs,work_mutations.rs,issue_612_executable_python_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | Production `handle_work` differential confirms delete validates but does not use `scope` to select the document: when the ID exists only in `active` and the request says `completed`, an author deletes it, a non-author is denied with `No access, not author`, and an absent ID returns `REMOTE_FAIL` / `Remote error` via Python's caught `None`-scope path. Rust now searches active/completed/proposed in the same fixed order for delete only and matches these responses. | One existing-item scope mismatch plus denied and missing-ID cases; broader #612 request, storage-fault, and behavioral acceptance remains partial. |
| `#612 rngit delete missing permission sidecar` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,work_mutations.rs,issue_612_work_storage_failure_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | unit, source | Python unconditionally unlinks `<work-root>/<id>.allowed`; when absent, it returns `REMOTE_FAIL` / `Remote error` and leaves the work directory in place. Rust's production `handle_request` now matches this order, response, and no-delete side effect. | Local production-handler regression plus frozen-source comparison; no live Python differential for this edge; broader #612 work-operation acceptance remains partial. |
| `#612 rngit malformed comment content response` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_mutations.rs,issue_612_comment_malformed_content_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | An authorized production `comment` request with array-valued `content` matches Python's caught `.strip()` error response: `REMOTE_FAIL` / `Remote error`. Both handlers leave the seeded root unchanged and create no comment file. | One malformed content shape only; broader #612 operation/error acceptance remains partial. |
| `#612 rngit missing comment content` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,issue_612_comment_missing_content_differential_tests.rs}`; `.github/workflows/verify.yml`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | An authorized production `comment` request without `content` returns the same `INVALID_REQ / Content is required` response from Rust and Python, with no root mutation or comment file creation. The exact ignored differential is included in Verify. | One absent-field request shape only; broader #612 operation/error acceptance remains partial. |
| `#612 rngit view/edit/comment scope lookup` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_storage.rs,work_service.rs,work_documents.rs,work_mutations.rs,issue_612_scope_selection_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | An ignored production-handler differential requests an active-only work item with valid scope `completed`: view reports active scope; a validly signed edit changes the active root and returns the same status-only success as Python; comment is stored in active and both implementations return the same numbered-comment payload. The allowed scope remains validated before selection. | Focused success case for one existing active document; other locations, authorization/error cases, and broad #612 acceptance remain open. |
| `#612 rngit activate destination-scope creation` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,work_mutations.rs,issue_612_tests.rs,issue_612_activation_authorization_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | The differential authorizes the request in both fixtures to isolate activation when `active/` does not yet exist. Rust and Python handlers return byte-identical success MessagePack and both move the item to `active/4`, creating the scope directory; Python's document-permission resolver is stubbed, so resolver parity is not claimed. | One focused activation state-transition case; other activation authorization/error paths and broad #612 acceptance remain partial. |
| `#612 rngit configured group access merge` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_executable_python_differential_tests.rs` | verified | pinned-python | Configured group read access and a group `.allowed` administrator grant both load; both identities' read/admin decisions match pinned Python, including administrator read inheritance. | Focused group-loader differential only; broader permission combinations and acceptance remain partial. |
| `#612 rngit configured access after group permission refresh` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_permission_refresh_tests.rs` | verified | unit, pinned-python | A production `gperms` update replaces the group sidecar; configured read access and sidecar administrator read inheritance remain effective immediately after refresh in both Rust and frozen Python `handle_perms`. | One group-update transition only; repository/document permissions and the broader #612 matrix remain partial. |
| `#612 rngit administrator view of document-denied work` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_document_admin_differential_tests.rs`, `work_service.rs` | verified | unit, pinned-python | With group `read:all`, a repository administrator, and document `read:none`, the production work handlers return the same successful `view` response in pinned Python and Rust; Rust applies the reference handler's administrator fallback. | One document-view authorization case only; other document permissions, work operations, and broad #612 acceptance remain partial. |
| `#612 rngit view item zero with document read denial` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_document_admin_differential_tests.rs`, pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | With repository `read:all`, document `read:none`, and `doc_id=0`, Python's truthiness-based gate returns the item while Rust returns `NOT_FOUND`. Rust deliberately retains the stricter authorization result; this is a pinned, explicit security divergence, not parity. | One bounded ID-zero authorization edge only; other ID shapes and broad #612 operation/permission acceptance remain partial. |
| `#612 rngit malformed view document ID` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,issue_612_view_float_id_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | For an authorized view, a nonnumeric string document ID returns identical `INVALID_REQ / Invalid request` status/body in Rust and pinned Python; the adjacent float-ID cases continue to verify Python-compatible integer coercion. | One malformed string shape only; malformed types, authorization precedence, and broad #612 operation/permission acceptance remain partial. |
| `#612 rngit administrator document-read gate for comment/edit/delete/perms` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_document_admin_operations_differential_tests.rs`, `work_service.rs` | verified | pinned-python | Four production-handler differentials use document `read:none` and operation rights. Comment exposed the missing repository-admin read fallback; Rust now matches Python while retaining required interact permission. Edit/delete and permissions-get already match in response and side effects. For permissions-get, repository admin is both the operation right and read-gate fallback, so those gates cannot be isolated. | Four focused local cases only; broader permission/work-operation acceptance remains partial. |
| `#612 rngit non-author edit denial` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,issue_612_edit_non_author_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | A signed production-handler edit from a non-author with repository and document read/write/interact access returns `RES_DISALLOWED / No access, not author` in both implementations and leaves the root bytes and document file list unchanged. The test first exposed Rust's differing `Not allowed` body; Rust now matches Python. | One edit denial branch only; other authorization/error cases and broad #612 acceptance remain open. |
| `#612 rngit permissions get/set authorization gates` | `crates/apps/rns-tools/src/bin/rngit_parts/{work_service.rs,work_mutations.rs,issue_612_document_admin_operations_differential_tests.rs,issue_612_permissions_get_set_differential_tests.rs}`; pinned RNS 1.5.4 `RNS/Utilities/rngit/server.py` | verified | pinned-python | Eight production-handler scenarios confirm repository-admin plus repository write/interact prerequisites and the document author/admin gate for `perms/get` and `perms/set`. An explicit document `admin:none` denies a non-author repository admin without changing the sidecar; an author with manage access and an explicit document admin remain allowed. | Focused handler authorization cases only; other permission combinations, error/order edges, and broad #612 acceptance remain open. |
| `#612 rngit blocked identity at work-handler boundary` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_612_blocked_work_handler_tests.rs` | verified | unit, pinned-python | A blocked identity with group `read:all` receives the exact `Not found` response from both production work handlers; the pinned-Python differential confirms blocked denial survives the handler path, not only direct permission resolution. | One list request only; other operations, permission combinations, and broad #612 acceptance remain partial. |
| `#612 rngit permission target alias casing` | `crates/apps/rns-tools/src/bin/rngit_parts` | verified | unit | Permission names remain case-insensitive, while special target aliases are case-sensitive; `ALL` and `Everyone` do not produce an access grant as in the pinned parser. | Parser-focused unit coverage only; broader permission differentials and strict-validation differences remain open. |
| `#612 rngit comment persistence across process restart` | `crates/apps/rns-tools/tests/rngit_python_interop_typed_msgpack.rs` | verified | pinned-python | A pinned Python client creates a work item, writes its numbered MessagePack comment through the production Link, then verifies comment ID and content from `work_view` after the Rust `rngit` process restarts on the same root. | One comment and one process restart; broader storage-fault, concurrency, and network matrices remain partial. |
| `#612 rngit work MessagePack binary/integer compatibility` | `crates/apps/rns-tools/tests/rngit_python_interop_typed_msgpack.rs`, `rngit_parts/work_service.rs` | verified | pinned-python | Rust-seeded storage reaches a pinned Python `work_view` response with exact binary identity/signature values and integer ID/timestamps; a pinned Python-created record is decoded from Rust storage with exact author/public-identity/signature bytes and integer timestamps. New Rust timestamps now match Python integer seconds; old floating-point timestamps remain readable without migration. | Two focused local Link/storage directions only; broader #612 persistence, fault, and lifecycle matrix remains partial. |
| `#608 active-carrier IFAC credential rotation` | `InterfaceManager::set_shared_config`, `decode_packet_ifac` | verified | unit, simulated | A synchronized ingress probe on an active interface channel remains fail-closed while the production config-replacement path rotates valid credentials 2,000 times; no transient plaintext admission is observed. | Software-only channel test; all carrier-family, platform, and physical-device acceptance remains open. |
| `#608 SDK IFAC alias binding` | `reticulumd` interface mutation owner; SDK v2 canonical ZeroMQ command; production UDP worker | verified | unit, simulated | Three actual SDK-to-wire cases cover empty canonical network-name fallback, startup pass-phrase precedence, and legacy RPC aliases with byte-significant whitespace. Plaintext and wrong-key traffic are rejected and counted; matching ingress preserves IFAC provenance and the first outgoing frame authenticates under the expected key. | Two startup precedence rules plus one RPC-only legacy compatibility case; no new Python-process differential or full carrier matrix claim. |
| `#608 fallible policy publication and prepared activation` | `InterfaceManager::try_set_shared_config`, prepared spawn APIs, daemon configured bootstrap and TCP/UDP/multicast/Pipe hot-apply | verified | unit, simulated | Poisoned parent, inherited child or plaintext local-child state leaves healthy authentication and metadata unchanged. Multiple virtual aliases share one acquired lock. Preparation precedes worker construction/first poll, retains carrier defaults, control and lifecycle handles, and rejects invalid preparation without starting a worker. Configured roots now use this owner before carrier activation. | Common preparation and existing carrier startup tests are bounded evidence; remaining family-specific startup/error, reconnect and platform cells remain open. See TRANSPORT.md. |
| `#608 shared attachment activation and cancellation` | Native manager deferred spawn; `Transport::activate_shared_instance_interface`; configured TCP/Unix attachment | verified | unit, software-carrier | The existing manager owns the gated worker and its join handle. Actual held-handler tests verify pre-cancelled/in-flight cancellation, manager stop and dropped startup without constructing a worker. Failed gate handoff preserves either prior mode; successful handoff commits shared mode before actual TCP first traffic. Daemon TCP/Unix attachment tests verify routing-mode effects, IFAC/plaintext first ingress and owned cleanup. | Local software evidence only; successful activation is not a worker-liveness lease. Other carrier lifecycle and physical/platform cells remain open. |
| `#608 automatic versus explicit Local IFAC policy` | Trusted synthetic configuration marker; TCP/Unix listener accepted-child workers; configured daemon bootstrap | verified | unit, software-carrier | Native automatic shared clients opt into plaintext before their first traffic. Explicit Local clients retain IFAC and reject plaintext. Real TCP/Unix streams verify ingress/egress, wrong-key rejection counts, parent rotation for existing and new children, and listener/child worker joins. Daemon tests exercise synthetic TCP sidecar and synthetic/explicit Unix wiring through configured startup. | Preserves the frozen automatic shared-instance exception without treating every Local record as unauthenticated. No new Python-process, non-Linux or physical evidence. Common live child policy has its own row; family-specific lifecycle composition remains open. |
| `#608 native configuration commit reporting` | Existing interface mutation worker; `set_interfaces` and `reload_config`; daemon records/status and event replay | verified | unit, simulated | Queue acknowledgement is explicitly incomplete; only the native worker publishes installed policy and completion events. Regressions cover blocked/fast workers, ordered replacement, retained old policy on failure, inactive failed replacement copied from a live snapshot, disabled/unmanaged record retention, malformed caller runtime metadata, detach/reload continuation and existing TCP status schema. | Explicit Rust reporting correctness, not a Python wire-parity claim. Other transport/discovery/request acceptance remains open. |
| `#609 duplicate generations and hashlist authority` | Native PacketCache, membership/TTL jobs and production save/restore | verified | unit, simulated | Strict greater-than-500,000 rotation retains current/previous generations independently of proof/source TTL and retained Link keys. The native 250 ms job runs independently of 90-second cleanup. Save writes current only; disabled/attached saves leave owner bytes unchanged and create no files; restore creates membership without invented packet contexts. Attached outbound/prepared dispatch retains destination-bound proof validation while skipping local duplicate remembering. | Software/native owner evidence only. The following routing rows qualify bounded native Link cases; broader carrier/request/discovery/recovery acceptance remains open. Existing pre-dispatch outbound timing is not a new Python-exact failure/no-route claim. |
| `#609 ordered filter and atomic ordinary admission` | Production filter predicate, existing inbound queues and PathRequests | verified | unit, pinned-python | All 21 contexts match frozen Python across 18,144 predicate combinations. Ordinary final filtering, synchronous enqueue and remembering share one short guard using current mode. Competing candidates enqueue once; overload neither inserts/promotes membership nor invents proof context, and existing proof bindings remain intact. Ordinary proof replay/persistence tests commit through actual admission. | Predicate coverage includes invalid producer combinations; it does not establish all production shapes. Native Link destinations/LRPROOF defer to current drain state; the bounded routing and retained-receipt cases are qualified in the following rows. |
| `#609 local Link Data interface recovery` | Native Link-map lookup, drain admission and ResourceManager | verified | unit, simulated | Authenticated Resource rejection Data on the wrong interface leaves an actual outbound Resource pending for both inbound/outbound local Links and forgets duplicate membership. The identical packet on the correct interface reaches the existing Rejected terminal outcome. Source/proof context is not erased. | One native control-data path; no blanket Proof-interface restriction or full Link/routing acceptance claim. |
| `#609 generation-bound pending proof selection` | Native Link, actual request dispatch and local proof handler | verified | unit, pinned-python-source | First dispatch binds the current request ID to the selected distance, including unknown 128 and shared zero/one. Pending retries preserve binding and one-shot rebalancing; restart rejects delayed old requests/proofs. Equal-hop selection remembers before validation, while mismatched bad signatures, wrong modes and unsigned 97/98-byte shapes cannot rebalance. Valid first mismatch changes only an existing path's hop count. | Native owner and frozen-source evidence; the hop header is unsigned. Standalone Link primitives retain unbound compatibility. This does not establish current-dispatch MTU freshness or broad #609 acceptance. |
| `#609 transit proof replay and direction/hops` | Existing LinkTable and shared native dispatch tail | verified | unit, simulated, pinned-python-source | Actual request routing records remaining distance. Valid first proof can rebalance it; later mismatch is rejected. Repeated identical transit LRPROOF forwards without local membership. Data, ordinary proofs, Resource traffic and KeepAlive share validated interface/hop routing. Unknown shared-owner distance binds once through its explicit trust policy, and a known destination identity always requires signature validation. | Same-interface third-interface rejection is an explicit stronger Rust guard. This is native routing evidence, not a full Python process-level transit matrix. |
| `#609 queued Link-owner changes and retained receipts` | Production preprocess/admission/drain, LinkTable and retained LinkReceiptRegistry | verified | unit, simulated | Actual queues span table insertion, pending expiry, proof activation, local restart/replacement and a signed packet proof arriving after teardown/replacement and proof-context TTL expiry. Current drain state decides remembering/forwarding; the retained original proof key still completes its exact packet receipt. | Bounded native transitions only; request receipts have their own rows below. Carrier lifecycle and deeper mixed-process recovery remain open. |
| `#649 native RequestReceipt phases and retained outcomes` | Link request book; Transport exact-Arc packet/Resource request dispatch | verified | unit, simulated, pinned-python | Both request representations cross both response representations through native wire handlers. Registration precedes handoff; actual handoff anchors time before blocked Link bookkeeping. Full-hash signed packet ACK stops the packet timer while RequestReceipt stays SENT; Resource completion sets DELIVERED and starts its response timer. Timeout/reject guards exclude RECEIVING. The exact 1.5.5 controlled reference probe checks six pending guard rows, repeated callbacks, ACK and Resource completion separately. | Native/source and controlled-reference evidence are distinct. No general process-level Python state matrix, Python float-progress equivalence or new legacy Resource deadline is claimed. |
| `#649 response Resource admission and scoped cleanup` | ResourceManager admission, Link request book and common Resource cleanup | verified | unit, simulated | Limits use uncompressed total size across compressed/split Resources; exact encoded packet-body boundaries remain enforced. Duplicate, out-of-order, malformed and conflicting assembly advertisements cannot donate hashes to another request. Cleanup requires captured Link generation, request ID, response kind and accepted hashes. Ordinary and other-request transfers complete after negative controls/cancellation; malformed owned ordinary response envelopes fail InvalidResponse and cannot reopen. | Explicit stronger Rust identity/envelope guarantees, not a claim that Python rejects every malformed input identically. Metadata-bearing raw file responses retain their separate contract. |
| `#649 native request retirement and abandonable optional I/O` | Existing Link maintenance, ResourceManager event queue, reset/replacement/teardown and transport supervisor | verified | unit, simulated | Queued events stay manager-owned across cancellable lookups. Native application and publication do not yield; reset/replacement/transport drop settle retained receipts and clean captured-generation state before detaching owners. A full live carrier queue permits native cancellation to commit; abandoning optional I/O preserves unrelated transfer completion. | Native cleanup is mandatory; optional cancellation/teardown frames can be omitted after commit. A waiting caller still depends on native lock acquisition, and wire frame receipt is not implied. Broader carrier/discovery/recovery acceptance remains open. |
| `#649 retained native utility request clients` | rncp status waiter; NativeRngitClient; isolated RNS baseline and 1.5.5 peers | verified | pinned-python, separate-process | Exact baseline `99de23c` and target `7f2b3b9` traces pass actual rncp binary transfers/fetch/errors in both directions and Rust-client Git list/fetch/bundle/push plus release artifact operations against Python rngit. rncp preserves its separate ordinary-file Resource waiter. | Two focused utility workflows at each pin, not complete utility/rngit acceptance or the deeper relay matrix. Canonical release reference pins remain unchanged. |
| `#649 common live child policy` | Existing InterfaceManager subtree owner and four public setters; native dispatch/queue/routing consumers | verified | unit, simulated | Registered root, accepted/virtual/nested/plaintext-local descendants and later-created children receive mode/outgoing/gravity/pacing updates. Child-address and orphan/unknown-root controls preserve ancestors, siblings and unrelated trees. Direct dispatch and recursive path eligibility read changed outgoing/mode; queued release reads current outgoing/pacing while retaining mode admission and scheduling commitments. Repeating the exact signed equal-hop/equal-emitted announce proves live child gravity decides route ties without eager PathTable mutation. | Common native owner evidence, not every family lifecycle or Python process-level transition. Existing IFAC/shared-config publication remains separate; no new policy registry, timer or public configuration field. |
| `#649 discovery configuration and planner preparation` | Private daemon configuration loader; existing discovery lifecycle planner | verified | unit, pinned-python | One immutable configuration read feeds independently falling-back typed views; a malformed additive override leaves established settings intact. Policy-aware initial planning preserves old defaults, excludes invalid/onion/Yggdrasil endpoints and allocates collision suffixes. Exact 1.5.5 controlled comparison covers 78 qualification cases, nine endpoints and sequential names, including large numeric versions. | Controlled planner comparison; following rows qualify bounded native composition and the three Python process traces separately. |
| `#649 bounded native discovery and monitor composition` | Existing daemon interface mutation worker and managed map; native InterfaceManager status and blackholes | verified | unit, simulated, process | Initial, persisted live and periodic candidates use prepared installation with private origins, exact configured/discovered keys and bounded weak-queue admission. Native IPv4/IPv6 exact packet provenance, source/blackhole/name/endpoint/slot controls, contention-safe downtime, recovery, suppression, whole-tree stop and record retirement pass. Trusted bootstrap recipes cover four existing managed kinds plus private Backbone clients; retained UDP/TCP status refresh is tested. A local daemon process connects to a test-owned socket. | Bounded Rust owner evidence; the validated-event fixture starts after outer validation. Honest LXMF-rs publication is preserved. Other family recipes/lifecycle and whole-item integration remain open; this does not complete #608/#609/#649. |
| `#649 exact-target discovery process acceptance` | `reticulumd/tests/discovery_python_process.rs` and its native Python fixture | verified | process, pinned-python | Three fresh exact-target topologies pass: Rust default accepts Python; Python default rejects honest LXMF-rs while a qualified control carries exact traffic and three slots stay free for at least ten seconds; Python override accepts Rust. Real signed UDP discovery precedes native Backbone admission. Positives remove UDP, tie exact packed LXMF bytes/signatures/source/destination/content to the native receiving interface/parent and Rust route, and separately assert sender delivery receipts. | Linux loopback feature-lane evidence at RNS 1.5.5/LXMF 1.2; original bounds and production security limits retained. Broader family, deeper recovery, physical and public-network acceptance remain separate. Normal Verify is wired; hosted results pending. |
| `#609 three-relay middle replacement recovery` | `lxmf-cli/tests/deep_relay_recovery.rs` and native Python LXMF fixture mode | verified | process, pinned-python | Three fresh Python shared-owner → Rust A/B/C → Python-client topologies pass 24 unique Direct packet/131,101-byte Resource cells in both directions before/after replacing only B with fresh state/identity. Endpoint/edge processes, identities and native Link caches persist. Both remote edge routes bind the current B identity, all endpoint paths have three hops, exact signed callback content/source/destination/method and separate native sender representation/Link/Resource/receipt assertions pass; final recipient counts are exact. | Frozen 60-second readiness, 30-second path/reconnect and shared 60-second per-cell windows are retained. Final local set passes in 104.92 seconds; this qualifies the declared finite deeper gate, not other carrier, physical or public-network matrices. Normal Verify is wired; hosted results pending. |
| `#608 malformed IFAC startup reporting` | `reticulumd` config bootstrap, `list_interfaces` | verified | unit | Missing IFAC credentials keep the configured UDP interface out of transport startup and expose one fixed, credential-free failed-startup diagnostic. Below-minimum tag sizes are separately covered as a Python-compatible carrier-default case. | Covers the tested malformed IFAC credential case only; general config-parse/startup reporting and remaining carrier-family/platform/physical acceptance remain open. |
| `#608 IFAC TCP listener bind-error status` | `reticulumd` configured TCP listener startup, `TcpServer` initial bind result, `list_interfaces` | verified | unit | An occupied TCP bind port on an IFAC-configured listener is surfaced as sanitized `tcp.listener_status.bind_error`; the failed worker reports zero accepted connections and no admitted client interface. Strict startup waits for the worker's initial bind result and rejects the bind failure, while best-effort startup retains its existing deferred diagnostic behavior. | Software-only TCP listener bind-failure cases; no accepted-stream auth test is added here, and broad startup/configuration/carrier-family/platform/physical acceptance remains open. |
| `#608 IFAC UDP live replacement bind retry` | `reticulumd` interface hot-apply, production `UdpInterface`, `daemon_status_ex` | verified | unit, simulated | A valid live replacement whose UDP port is occupied reports a sanitized bind failure, stops the prior listener, retains the replacement IFAC policy, retries after the port is freed, and rejects/counts plaintext without packet admission after recovery. | One local UDP reconfiguration failure/recovery path only; other startup/error and carrier-family/platform/physical acceptance remains open. |
| `#608 TCP accepted-client IFAC startup ordering` | `InterfaceManager::spawn_inheriting`, `TcpServer::spawn` | verified | unit | The accepted TCP child receives parent IFAC configuration before its worker is scheduled; a first-poll regression confirms plaintext rejection. | Deterministic software-only startup-ordering coverage; does not close listener restart/configuration or remaining carrier-family/platform/physical acceptance. |
| `#608 accepted-child IFAC egress after parent rotation` | `InterfaceManager::inherit_runtime_config`, `InterfaceManager::set_shared_config`, `encode_packet_ifac` | verified | unit | The inherited child state rejects ingress under the previous parent key and admits the rotated key; a frame encoded by that child state is rejected by the previous-key context and authenticates under the rotated parent key. | Deterministic software transport-unit evidence; broader startup/configuration/carrier-family/platform/physical acceptance remains open. |
| `#608 below-minimum IFAC size startup compatibility` | `reticulumd` UDP/TCP startup, `InterfaceSharedConfig` | verified | unit | Pinned Python source treats signed bit sizes below `IFAC_MIN_SIZE * 8` as unspecified; Rust preserves the explicit setting for credential validation and selects the carrier default, including negative TOML values. Daemon regressions cover UDP and TCP startup, with transport/config tests checking default-size selection and missing-credential rejection. | Python source inspected but no Python/Rust packet differential; other startup/configuration errors, carrier-family/platform, and physical acceptance remain open. |
| `#608 non-byte-aligned IFAC size startup compatibility` | `InterfaceSharedConfig`, production `reticulumd` UDP ingress | verified | unit, simulated | Frozen Python `Reticulum.py` floors configured bits to bytes; a 9-bit Rust daemon UDP config binds and accepts a matching one-byte-tag packet with zero IFAC violations. The shared config regression checks 9→1 byte, 519→64 bytes, and rejects 520 bits. | Pinned startup semantics are source-audited; packet generation uses Rust's IFAC codec, not a Python process. Broader startup/error, carrier-family/platform, and physical acceptance remain open. |
| `#608 IFAC legacy alias startup fallback` | `InterfaceConfig::validate_ifac_configuration`; `bootstrap_uses_nonempty_legacy_ifac_name_when_canonical_alias_is_empty` | verified | unit, daemon bootstrap | With `networkname = "legacy-network"` and `network_name = ""`, Rust validates the same resolved non-empty credential used for startup; the production UDP listener binds and reports the legacy name, matching pinned Python alias fallback. | One alias/startup case only; broader startup/error, carrier-family/platform, and physical acceptance remain open. |
| `#608 pinned-Python TCP accepted-child lifecycle` | `reticulumd` TCP listener and accepted `TcpClient` IFAC child | verified | pinned-python, software-only | A separate pinned Python peer establishes its Link on the first accepted stream; wrong credentials are rejected before Link admission, live parent credential rotation rejects the old key and admits the new key, and a listener restart with rotated config preserves that admission boundary. | Focused TCP lifecycle evidence only; startup/error and carrier-family/platform/physical acceptance remain open. |
| `#608 accepted TCP child IFAC violation accounting` | `reticulumd` TCP listener traffic snapshot, accepted `TcpClient` worker | verified | pinned-python, software-only | The pinned-Python wrong-key peer sends bytes over an accepted child, creates no Link, and increments the listener's aggregated IFAC-violation counter. Frozen `TCPInterface.process_incoming` forwards bytes to `Transport.inbound`, whose IFAC failure path records a violation before packet admission. | One accepted-stream bad-key counter assertion; broader startup/error, carrier-family/platform, and physical acceptance remain open. |
| `#608 whitespace IFAC credentials at UDP startup` | `InterfaceConfig::ifac_network_name`, `InterfaceConfig::ifac_passphrase`, production UDP bootstrap | verified | unit, software-carrier | A production UDP interface starts with whitespace-only `network_name` and `pass_phrase`, preserves both values, and binds with IFAC enabled. Frozen Reticulum 1.5.4 compares aliases to `""` without trimming before deriving the IFAC key. | One startup-coercion edge; no packet-level Python/Rust differential, and broader startup/error, carrier-family, and physical acceptance remain open. |
| `#608 IFAC diagnostic after invalid carrier port` | `rejected_ifac_interface_records`, `bootstrap_reports_ifac_interface_rejected_by_invalid_carrier_port` | verified | daemon bootstrap | Credential-only UDP, I2P-local network/key aliases, a negative carrier-default size, and an explicit-size whitespace credential remain visible exactly once through `list_interfaces` with failed startup status and a fixed generic carrier-parse diagnostic. The entire RPC response excludes credential secrets; table-layout controls preserve I2P alias applicability. | Five rejected-startup configurations only; broader startup/configuration errors and carrier-family/platform/physical acceptance remain open. |
| `#613 rngit converted-media response bound` | `crates/apps/rns-tools/src/bin/rngit_parts/media_backend_tests.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/page_media.rs` | verified | unit | Converted WebP output is read with the existing 32 MiB media-response cap; exact-limit output is accepted and an over-limit file is rejected to the bounded raw-media fallback. | Unit-level boundary evidence only; live oversized encoder behavior, `avconv`, and broader #613 acceptance remain open. |
| `#613 rngit automatic WebP backend winner` | `crates/apps/rns-tools/src/bin/rngit_parts/media.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/media_backend_tests.rs`; `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_media_compression.rs` | verified | unit, pinned-python | Reuses the previous automatic backend while available, falls back to preference order if it disappears, and preserves explicit `RNGIT_MEDIA_BACKEND` precedence, matching pinned `media.py::_winner`; the direct pinned-helper regression passed against Reticulum `99de23c040d507e3fefca19e87b182302902725d`. | Selection-state parity only; `avconv` and broader #613 acceptance remain open. |
| `#613 rngit unavailable forced-backend no-fallback` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_page_media.rs`; `.github/workflows/verify.yml` | verified | pinned-python | With `RNGIT_MEDIA_BACKEND=magick`, the server runs on an isolated `PATH` where `magick` is absent and an `ffmpeg` sentinel is available; a production Link returns the raw filename/bytes and proves the sentinel was not invoked, matching the pinned helper's recognized-but-unavailable override behavior. Local test passed at PR commit `e7563fca`; Verify runs the regression. | Selection/fallback branch only; `avconv`, visual parity, and broader #613 acceptance remain open. |
| `#613 rngit stale-sweep cleanup retry` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_613_tests.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/page_link_cleanup.rs` | verified | unit | A real removal error is induced by replacing a tracked media directory with a regular file; `clean_stale_page_links` records the failure and retains tracking. After the directory is restored, a later sweep removes it and clears tracking. | One stale-sweep helper failure/retry path only; the timer and other filesystem faults remain unverified, so #613 stays partial. |
| `#613 rngit media temp-directory creation failure` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_temp_directory_failure.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/pages.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/page_media.rs` | verified | pinned-python | With the Rust service's `TMPDIR` set to a regular file, `next_media_directory` fails during a production `/media` request; the pinned Python Link still receives the original `image.png` Resource with exact filename, size, and SHA-256. No production fix was required. | Temp-path creation fallback only; metadata/stat races and broader #613 acceptance remain open. |
| `#613 rngit media conversion output-file write failure` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_output_write_failure.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/media.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/media_capture.rs` | verified | pinned-python, simulated | The Rust service runs with a 4 KiB file-size limit while a deterministic fake encoder emits a valid WebP header and enough output to trigger a real capture-file write error; the pinned Python production Link receives the original `image.png` Resource with exact filename, size, and SHA-256, and the service remains alive. Pinned `media.py` catches conversion errors and `pages.py` falls back to the original blob stream. No production fix was required. | Output-file write fallback only; metadata/stat races and broader #613 acceptance remain open. |
| `#613 rngit original media source-stream open failure` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_media_source_open_failure.rs`; `.github/workflows/verify.yml`; `docs/goals/reticulum-reference-parity-605/evidence/613-rngit-pages.md` | verified | pinned-python, deterministic-filesystem-fault | After successful `cat-file -s` plus the reference-equivalent `ls-tree` metadata lookup, a one-shot wrapper moves the fixture repository so the production Rust blob command cannot start with its working directory. The pinned Python Link observes no response; restoring the repository enables an exact-content/metadata response on the same Link, with the Rust service alive and no non-image conversion artifacts. This matches Reticulum `99de23c040d507e3fefca19e87b182302902725d` `pages.py::get_blob_stream` returning `None` on `Popen` failure, so no Resource is constructed. No production fix was required. | One source-process-open failure and recovery sequence; metadata/stat races and broader #613 acceptance remain open. |
| `#613 rngit media post-size blob-stream failure` | `crates/apps/rns-tools/src/bin/rngit_parts/{page_git.rs,page_media.rs,page_git_output.rs}`; `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_media_read_failure.rs` | verified | pinned-python source, production Link, subprocess fault | After the object-size probe succeeds, an injected failed blob-content command leaves the Git object type resolvable. Rust now returns a zero-byte Resource with response metadata, matching pinned Python's `git show` pipe and `Resource.py` zero-stat stream-proxy behavior. The test guards the pinned source and uses a Python Link client against the Rust service. | One deterministic stat-then-read case only; this is source-checked client evidence, not a Python-server differential; other races and broader #613 acceptance remain open. |
| `#613 rngit WebP executable backend discovery` | `crates/apps/rns-tools/src/bin/rngit_parts/media.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/media_backend_tests.rs` | verified | unit | Unix backend discovery skips regular `PATH` files without execute permission, matching pinned Python `shutil.which` eligibility and allowing preference-order selection to reach the next usable backend. | Filesystem-selection evidence only; `avconv` and broader #613 acceptance remain open. |
| `#613 rngit native WebP encoder production Links` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_configured_backend.rs`; `.github/workflows/verify.yml` | verified | pinned-python, hosted-verify, appimage-smoke | Hosted Verify run `36024299709` at PR #633 head `317cc142dde34ebcdf30a3c007f7d5a5568557aa` confirms real ImageMagick `convert` and GraphicsMagick `gm` receive quality/resize settings and return decoded 1x1 WebP Resources to pinned Python Links; a separate production-Link fixture covers `ffmpeg`. On the current local candidate, the official ImageMagick 7.1.2-31 AppImage checksum verifies, its `AppRun` encodes/decodes an 8x4 WebP recognized by `ffprobe`, and the pinned-Python production-Link fixture passes with `RNGIT_TEST_WEBP_BACKEND=magick`. The updated Verify job repeats the smoke and Link fixture on the next hosted run. | `avconv`, real-backend overflow, visual parity, and broader #613 acceptance remain open; the new hosted `magick` run is pending. |
| `#613 rngit runtime WebP CLI options` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_media_options.rs`; `.github/workflows/verify.yml` | verified | pinned-python, simulated, verify-configured | A production `rngit` process selects a deterministic stub `ffmpeg` and forwards configured quality and maximum-dimension CLI options; a pinned Python Link verifies the WebP Resource response and the stub-recorded argv. The exact ignored process test passed locally against Reticulum `99de23c040d507e3fefca19e87b182302902725d`; Verify now runs that exact filter, with hosted execution pending. | Runtime CLI-to-backend wiring only; real `convert`, `gm`, `ffmpeg`, and `magick` coverage is recorded separately; `avconv`, visual parity, and broader #613 acceptance remain open. |
| `#613 rngit selected avconv production invocation` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_media_options.rs`; `.github/workflows/verify.yml` | verified | pinned-python, simulated, verify-configured | A production `rngit` process explicitly selects a deterministic executable named `avconv`; a pinned Python Link receives its WebP-shaped Resource, and the test compares the complete NUL-delimited argv including quality 37 and the shell-sensitive max-dimension filter. The exact ignored test passed locally against Reticulum `99de23c040d507e3fefca19e87b182302902725d`; the workflow runs that exact filter, hosted execution pending. | Stub-only process-selection/argv evidence; no real avconv/libav encoding, decoded-image validation, or visual parity is established, so real avconv and the compound #613 acceptance remain open. |
| `#613 rngit [pages].media_conversion config` | `crates/apps/rns-tools/src/bin/rngit_parts/media_config.rs`; `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_media_compression.rs` | verified | unit, pinned-python | Reads the optional boolean from `--config <directory>/config`, defaults to enabled, rejects malformed values, and honors `--no-media-conversion`; a pinned Python Link confirms configured-off returns the original PNG bytes and filename. | One config/override branch only; `avconv`, full page/error cases, visual parity, and broader #613 acceptance remain open. |
| `#613 rngit WebP encoder failure fallback` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_media_options.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/page_media.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/media.rs`; `.github/workflows/verify.yml` | verified | pinned-python, simulated, verify-configured | A deterministic `ffmpeg` stub exits nonzero with a diagnostic; a pinned Python production Link receives the exact 68-byte raw PNG and original filename, server stderr retains the encoder detail, and the failed conversion directory is removed. The exact ignored process test passed locally against Reticulum `99de23c040d507e3fefca19e87b182302902725d`; Verify now runs that exact filter, with hosted execution pending. | Failure/fallback evidence for the stubbed path; successful real `ffmpeg`, `convert`, `gm`, and local `magick` runs are recorded separately; `avconv` and broader #613 acceptance remain open. |
| `#613 rngit /media decoded path edge slashes` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_media_url.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/page_media.rs` | verified | pinned-python | Matches pinned `serve_media` by stripping leading/trailing slashes from the decoded file path before Git lookup; production-Link regression checks matching binary Resource filename, size, and SHA-256. | Interior empty components remain rejected; this focused case does not complete #613. |
| `#613 rngit nested image markup encoding` | `crates/apps/rns-tools/src/bin/rngit_parts/issue_613_tests.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/page_media.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/page_git.rs`; `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_page_media.rs` | verified | unit, pinned-python | Markup leaves group/repository/ref literal and applies `quote_plus` only to the file path, matching frozen `pages.py`; unit fixtures cover literal group/repository/ref behavior, a nested path with a space, and pinned-Python `quote_plus` output for UTF-8, plus, percent, and `#`; the pinned Python production-Link trace covers nested-path rendering. | Focused markup-construction parity only; successful retrieval for unusual components, other rendering behavior, and broader #613 acceptance remain open. |
| `#613 rngit abrupt-exit response-send cleanup` | `crates/apps/rns-tools/src/bin/rngit_parts/network.rs`; `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_cleanup.rs` | verified | pinned-python | Matched abrupt-client-exit trace: pinned Python removes the media directory on disconnect; Rust now maps a failed Resource response's `ConnectionError` to `NotConnected` and closes the page Link, triggering existing `LinkEvent::Closed` cleanup. A marker-gated converter makes the regression deterministic. | Silent peer exits without a failed response and other filesystem-failure paths remain open; this does not complete #613. |
| `#613 Link-scoped cleanup preserves another active response` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_cleanup_isolation.rs` | verified | pinned-python, simulated | While a pinned-Python Link is paused at partial progress on a 32 KiB raw-media Resource, disconnects a separate Link with one converted-media directory, verifies the directory is removed before releasing progress, then checks the active response's exact size and SHA-256. | One deterministic two-Link case only; silent stale peers, remaining process/filesystem faults, and the compound #613 cleanup acceptance remain open. |
| `#613 rngit conversion child-status error cleanup` | `crates/apps/rns-tools/src/bin/rngit_parts/media.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/media_backend_tests.rs` | verified | unit | Injects a child-status polling error while both conversion pipeline children are live; the supervisor terminates and reaps both children before joining stderr readers, so the failure path remains bounded and can reach media-directory cleanup. | Injected local process-supervision error only; silent peer exits and other filesystem/process failures remain open, so the compound #613 cleanup criterion remains unchecked. |
| `#613 rngit oversized WebP process capture` | `crates/apps/rns-tools/src/bin/rngit_parts/media.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/media_backend_tests.rs` | verified | unit, subprocess | A live fake `ffmpeg` emits 32 MiB plus one byte while the input child remains live; capture stays capped at 32 MiB, the supervisor terminates/reaps both children, and partial output is removed for raw fallback. | Deterministic fake-backend over-limit evidence only; real production-backend overflow and broader #613 acceptance remain unverified. |
| `#613 rngit disconnect-cancelled conversion children` | `crates/apps/rns-tools/src/bin/rngit_parts/{network.rs,pages.rs,page_media.rs,media.rs,media_backend_tests.rs}` | verified | unit | The production request path polls the requesting Link's status during WebP conversion; an injected disconnect signal makes the supervisor promptly terminate and reap both live child processes. `webp_pipeline_disconnect_cancellation_terminates_and_reaps_children` verifies bounded completion and child reaping. | Process-level cancellation evidence does not independently prove end-to-end Link teardown/temp cleanup; silent peer exits and other filesystem/process failures remain open, so #613 remains partial. |
| `#613 rngit media zero-stat, tree paths, and bounded Git output` | `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_media_zero_stat.rs`; `crates/apps/rns-tools/src/bin/rngit_parts/{page_git.rs,page_media.rs,page_git_output.rs,page_git_output_tests.rs}`; `.github/workflows/verify.yml` | verified | pinned-python, subprocess | A pinned Python Link checks empty/nonempty blob streaming and a tracked directory request against pinned `pages.py`'s `cat-file -s` then `git show` flow. Git stdout is read only through `limit + 1`; an over-limit child is terminated and reaped. A self-spawned test-harness child writes indefinitely, and the unit regression confirms prompt bounded rejection and reaping without shell or platform-specific utilities. | Source-checked pinned-client comparison against the Rust server, not a Python-server differential; metadata/stat races and broader #613 acceptance remain open. |
| `#613 rngit dynamic-template process fallback` | `crates/apps/rns-tools/src/bin/rngit_parts/{compat.rs,bounded_executable.rs,pages.rs,issue_613_template_failure_tests.rs}`; `crates/apps/rns-tools/tests/rngit_python_interop/issue_613_template_launch_failure.rs`; `docs/goals/reticulum-reference-parity-605/evidence/613-rngit-pages.md` | verified | unit, pinned-python, production-link | Unit tests cover missing and unlaunchable interpreters falling back to the built-in template, plus preserving stdout when a dynamic template exits nonzero as Python's `subprocess.run(check=False)` does. A pinned Python client at the frozen revision requests `/page/index.mu` over a real TCP Reticulum Link from the Rust service with a missing interpreter; the built-in footer is served and the service remains alive. Rust bounds execution to two seconds and output to 256 KiB. | Other process/I/O/decode variants and safety-bound failures are not all independently exercised over Link; complete Markdown highlighting, diff/work-document rendering, and other template details remain open. |
| `#613 rngit tree and commit pagination` | `crates/apps/rns-tools/src/bin/rngit_parts/{page_git_pagination.rs,issue_613_pagination_tests.rs}` | verified | unit, pinned-source | Matches the frozen 1,000-entry tree and 100-commit page limits; sorts directories/submodules before files; renders child tree/blob links; retains tree path across page navigation; and applies file pathspecs to commit history and its navigation. Local regressions cover first/second pages, nested encoded paths, malformed/negative/overflow page values, and a file-scoped history result. | Deterministic Rust tests against the pinned source contract, not a Python-server or full visual-output differential; complete Markdown highlighting, diff/work-document rendering, other templates, and broader #613 acceptance remain open. |
| `CRNS/*` | none | not-applicable | pinned-python | No `CRNS` package exists in either pinned reference tree. | Provenance is resolved; no Rust implementation is required. |
| `#610 Link-establishment timeout recovery` | `crates/apps/reticulumd/tests/python_channel_interop_parts/python_resource_fault_reverse.rs` | verified | pinned-python | After a dropped request times out, the same carrier establishes a fresh Link ID and transfers a 256-byte one-part Resource; the Python peer acknowledges the exact digest. | Focused recovery evidence only; split-Resource timeout recovery and broader #610 failure coverage remain partial. |

The #613 frozen `pages.py::serve_front_page` gate renders `no_ident` only for
an absent remote identity when the pinned null-identity hash
`d7db22f63b453c23bb0688dde565b7c1` is in the blocked set. Rust matches this
exact predicate. Local tests cover blocked/unblocked anonymous clients and an
identified-but-blocked client; a pinned-Python real-Link trace confirms the
unblocked anonymous front page remains compatible, and a second production
Link trace asserts the exact `READY` no-ident body for a blocked anonymous
client without exposing private repository content.

The production-Link page/media trace also asserts the complete deterministic
rendered body for a repository request with a nonexistent ref: navigation,
`Not Found`, exact error text, base template, version footer, and generation
marker are checked from the response received by the pinned Python Link. This
adds response-fixture evidence for one page error only; other error/template
and visual rendering parity remain partial.

The #613 production-Link media-validation differential uses a single pinned
Python Link and first verifies the exact Resource name and bytes from valid ref
`main`. On the same Link, missing key/path, malformed/insufficient/empty paths,
denied private access, an absent blob, and a nonexistent ref each receive
scalar `False` with no Resource metadata or media bytes; the private fixture's
canary is also checked for leakage. The frozen `pages.py::serve_media` returns
`False` for these validation/access/object-info cases and pinned `Link.py`
sends non-`None` results as scalar responses. Rust preflights object info so
absent blobs map to `False`; a later content-read failure remains no-response.
The media-denial and updated URL/access/page-media interop tests passed against
the exact pinned checkout. A Unix-only production-Link regression now allows
object-info lookup and injects failure into the following blob read; the Python
client receives no response or failed callback before timeout, matching the
frozen handler's `None` return and `Link.py` send behavior. Rust already
matches, so no production change was needed; Verify runs the exact ignored
regression against the pinned reference. The broader #613 row remains
partial.
The frozen handler checks only whether `key` is present, so `key: None` with a
valid path must still return the exact media Resource and filename metadata;
the production-Link differential now proves that falsey-present case alongside
missing-key denial. Rust matches without a production change.
The same differential now covers component decoding: pinned `serve_media`
leaves group/repository/ref literal and decodes only the file-path tail, so
`%67roup` must not resolve the `group` repository; the Rust path parser follows
that behavior and the pinned-Python test expects scalar `False`.
An additional pinned-Python production-Link case sends the encoded file tail
`assets%2F..%2FREADME.md`, which the reference decodes to `assets/../README.md`.
The frozen handler's Git object lookup returns no blob, and Rust denies the
decoded dot-segment path; the observed response is scalar `False` with no
Resource metadata or bytes. This is a single traversal-shaped case, not a
complete path-validation audit; #613 remains partial.

The issue-specific #613 live trace also observes one WebP conversion temporary
directory while the pinned-Python Reticulum Link is active, tears that Link
down, and verifies the production Rust server removes the directory. This
proves graceful disconnect cleanup. A second pinned-Python production-Link case
forces `RNGIT_MEDIA_BACKEND` to an unavailable executable and verifies that the
successful `/media` Resource retains the original filename and all 8,192 raw
fixture bytes, matching the pinned handler's conversion-failure fallback.
Verify runs the exact ignored regression against its pinned reference.

The precompressed-media differential separately captures the actual Resource
response advertisement on a real pinned-Python Link for the deterministic
valid PNG: its compressed flag is false, and the response retains `valid.png`,
all 68 original bytes, and SHA-256
`431ced6916a2a21a156e38701afe55bbd7f88969fbbfc56d7fe099d47f265460`. This
matches the pinned `PATH_MEDIA` registration's `auto_compress=False`; image
conversion is disabled in this focused case. The assertion proves no
Resource compression flag/payload was emitted; it does not assert whether
compression was internally attempted. The periodic sweep now removes stale,
closed, and missing-link temp directories while retaining active-link media,
covered by a deterministic regression. The matched abrupt-client-exit trace
shows pinned Python cleans the directory immediately; Rust now closes the
page Link after a failed Resource response so existing link cleanup runs. A
marker-gated pinned-Python regression covers that path. Silent exits without
a failed response remain unverified. A failure-injection regression also
proves a failed directory deletion remains
tracked and succeeds on a later cleanup retry; the cleanup handlers log path
and Link ID, including under `--silent`. A focused Unix timeout regression
proves both WebP pipeline child processes are terminated and reaped. A new
separate-process pinned-Python test synchronizes on observed partial `/media`
Resource progress before tearing down the Link, then verifies no response
completion, receiver-side Resource state/files, server child processes on
Linux, or serving media temp directory remain; the Resource-manager link-close
unit test also verifies its tracked state is empty. A separate pinned-Python
production-Link case now proves a disconnected Link's conversion directory is
removed while another Link is paused mid-Resource, and that the second response
then completes with its exact digest. This covers one cross-Link isolation
case only. Abrupt-process stale
transition and other filesystem failures remain unverified; the broader #613
row stays partial.

The #611 `rncp` compression process matrix now instruments the frozen Python
Resource pack and Link advertisement callback to assert transfer/data sizes
and the compressed flag in both send directions and in default/disabled Python
fetch responses. PR Verify runs the exact-target focused test; this evidence
does not complete the wider Utilities row.

The exact-target Python fetch-client disk-error regression now verifies the
full payload digest at the pinned save callback, the local save exception, the
client's `Transfer complete` progress despite that exception, and its
unresolved process state. The Rust listener reports its production
`OutboundComplete` event, which records Resource delivery rather than the
client's filesystem outcome; the event hash matches Python's staged Resource
hash. The trace does not add a negative acknowledgment or complete the broader
#611 utility matrix.

Commit `8b29132c` adds a live pinned-Python sender-side file-like Resource
reader that raises after a partial split transfer. The focused release test
observes Rust's terminal inbound failure and a non-successful Python process
whose stderr retains both the injected reader exception and bounded timeout;
the forward #610 row remains partial because broader timeout/reconnect,
consumer-callback, and hosted/physical/soak evidence remain open.

The forward #612 rngit trace at `409ef98e` covers pinned-Python signed work
creation followed by Rust process restart and list/view persistence on the same
root and identity. A new four-client pinned-Python trace concurrently creates
signed work items over production Reticulum Links to one Rust service and
checks distinct IDs and persisted roots. The same Verify target now covers
malformed work-request responses and a pinned Python `rngit work` CLI lifecycle
through production Links using deterministic editor input. A follow-up storage
regression rejects invalid/trailing MessagePack and checks the Python CLI's
reference-compatible remote failure for a corrupt persisted view. Fault-
injection, broader restart/non-work CLI, and full utility-matrix evidence
remain open until the hosted result and remaining scenarios pass.

A focused #612 same-Link permission regression now changes repository read
permission through `/mgmt/perms`, verifies the next `/git/list` request is
denied without reconnecting, then restores access and verifies the next request
succeeds. The production Link regression passed locally; pinned Reticulum
1.5.4's per-request permission resolution and handler dispatch were inspected
and show the same refresh model. No runtime mismatch was found; broader
group/repository/document permission combinations remain open.

Commits `3dcd5259`, `869b8c84`, `02b75605`, and `f9c5b81e` add the reciprocal native
Rust-client request path through `NativeRngitClient` and
`ReticulumGitClient::attach_native_tcp`. Against a pinned Python
`git.repositories` server it verifies `/git/list`, raw `/git/fetch` Resource
handling with exact `git bundle verify`, an oversized `/git/push` bundle with
remote-ref verification, signed `/mgmt/work` creation and listing, identity
identification, a direct request packet, an oversized request Resource, and
the Python-compatible release create/init, artifact, finalize, list, view,
artifact-fetch, latest, and delete operations. This remains a bounded request
direction trace; restart/fault/concurrency, the complete Python CLI workflow,
Reticulum-source cloning, and public/multi-hop evidence remain open.

The forward #611 `rncp` evidence also verifies readiness-gated medium-timeout
selection after an active TCP interface connects (`27bb3fac`) and a
Python-listener/Rust-client restart trace with stable identity (`708dc980`);
the issue-specific process regression also forces a receiver-side save failure
and asserts the listener diagnostic after successful Resource delivery. The
exact-target `rncp_python_listener_reports_received_file_disk_error` trace
also verifies the Python listener's save-callback error after a successful
Rust-to-Python Resource send. Genuinely slow interface timing,
Python-peer receive-side cancellation, and application-level failure
acknowledgment remain open.

The forward #611 `rnprobe` increment at `98e4eb63` replaces the former
`rnpath` delegation wrapper with a bounded native packet-probe workflow:
named-destination resolution, configurable payload/count/wait/timeout options,
delivery-proof correlation, RTT/hops/loss results, TCP/Unix RPC, and the
opt-in `rnstransport.probe` responder are now covered by focused Rust daemon,
receipt, CLI, and mock-RPC tests. Commit `f86ecc1c` adds isolated TCP
pinned-Python→Rust and native Rust→pinned-Python process exchanges with two
delivered probes in each direction. This does not promote the broad
`RNS/Utilities/*` row to full forward parity: public/multi-hop/physical-link
evidence, fault/restart coverage, and the remaining utility families remain
open.

The forward #611 `rnsh` increment at `f24e0038`, hardened by `a32b6d71`, adds the frozen Python channel
message family, exact no-aspect destination hashing, authenticated and no-auth
TCP listener/initiator modes, root-scoped command launch, stream forwarding,
timeout, and mirrored exit status. Rust process/auth tests and reciprocal
pinned-Python initiator→Rust listener and Rust initiator→pinned-Python listener
tests (`e57afb99`, `662dcdbe`) cover the bounded software path, including
immediate non-TTY EOF. PTY/resize, native outbound compression, full
fault/restart/cancellation coverage, and public/multi-hop evidence remain open,
so the utilities row stays partial/unverified.

### Runtime and daemon compatibility

- `[reticulum] enable_transport` now controls the full Reticulum transport
  contract independently from interface startup: disabled instances do not
  retransmit announces/path responses or forward remote Link Requests and
  established-link traffic, while local destinations remain reachable.
  `panic_on_interface_error` remains a separate strict-startup policy.
- Legacy daemon RPC now exposes `next_hop`, `next_hop_if_name`,
  `first_hop_timeout`, and `link_count`, and tracks blackholed identity
  list/add/remove state with Python-compatible malformed-input behavior and
  restart-safe persistence of local entries and removals. Adding a blackhole
  also evicts every cached path whose recalled announce identity matches it.
- Shared-instance server/client/disabled state, final path-table flush, and
  path/tunnel restore skip accounting are visible through the daemon status
  surface and focused Rust regressions.
- `rnx` delivery discovery now follows durable `list_announces` state instead
  of treating delivery destinations as propagation peers. Mesh probes enable
  Reticulum forwarding and require every node to observe every delivery
  destination before exercising delivery. Full-wire packets and resources
  received over outbound LXMF delivery links resolve to the local destination,
  preserving bidirectional direct-backchannel delivery in two-node and
  multi-hop mesh runs.

## Interface Detail

Implemented interface families are active runtime code, not parser-only
placeholders:

Forward-candidate IFAC evidence now also includes a Unix subprocess loopback
through the spawned Rust `PipeInterface` worker, checking the reference
8-byte default tag, authenticated HDLC packet admission, and child shutdown.
The production serial and KISS stream workers also have deterministic duplex
regressions for wrong-key rejection and authenticated ingress/egress; KISS
asserts its default tag size and runtime counters. A pinned-Python serial-KISS
Channel request/reply and delivery-proof trace also runs the Python and Rust
workers over a raw two-PTY software relay, recording bidirectional interface
traffic and zero IFAC violations; it does not exercise a modem or radio. These
supplement (but do not replace) the broader pinned Python/Rust TCP and UDP
traces. The outbound I2P peer loop
also has fake-SAM regressions for wrong-key rejection, authenticated
ingress/egress, and shared parent IFAC rotation on an established virtual peer;
these are not public-I2P or prepared-router evidence. Additional deterministic
software fault injection now drives the actual RNode BLE KISS worker through a
private fake backend, covering wrong-key rejection/countering, matching-key
admission, and authenticated egress; this is not physical BLE verification.
Additional deterministic
worker tests now cover wrong-key rejection and authenticated ingress/egress for
Meshtastic tunnel reassembly, Weave streams, and incoming I2P accepted streams;
the I2P test uses a local stream pair, not a SAM router. These tests do not
replace pinned Python/Rust TCP and UDP traces. Additional local software
regressions cover AutoInterface peer-data, the LoRa production stream, an RNode
bearer with startup-gated egress, and RNodeMulti KISS vports. Physical-device
and remaining carrier-family/support-matrix requirements stay partial. A
pinned-Python daemon regression also selects the production Backbone listener
adapter and verifies bidirectional IFAC delivery, wrong-key rejection before
peer admission after restart, and successful delivery after restoring the
matching credentials; this covers the Backbone listener/accepted-client
software path only.
The transport ingress suite additionally rotates the parent IFAC credentials
of an attached accepted-stream child and verifies old-key rejection and
rotated-key admission using the child's wire decoder state; this does not
extend the physical or public-network evidence boundary.

### v0.9.0 interface evidence boundary

| Evidence slice | Applies here | Boundary |
| --- | --- | --- |
| LXMF send/receive | Consumed from the LXMF matrix when a named SDK scenario sends or receives over a Reticulum carrier. | Proves that scenario only; it does not close broad Reticulum interface parity by itself. |
| Carrier attach/announce software | LocalInterface TCP/Unix attach, AutoInterface carrier runtime, fake-SAM or real-SAM I2P attach, software loopback TCP/UDP/Backbone/Pipe/KISS/RNodeMulti/Weave smokes, and announce/path fanout with daemon/RPC status evidence. | Supports the implemented software carrier claims and release readiness for those carrier paths. |
| Optional HIL | RNode, RNodeMulti, Weave, VR-N76, BLE, prepared-host radio/device matrices, and long-running physical-carrier checks. | Adds operational confidence but remains optional for the v0.9.0 software-parity release and does not change implementation status by itself. |

- TCP client and server, including Python-style `fixed_mtu` handling where
  `0` keeps the default TCP MTU and non-zero values below the Reticulum MTU of
  500 bytes are rejected, plus KISS-framed client modes. TCP server and
  Backbone listener sockets set Python-style `SO_REUSEADDR` before bind.
  Plain TCP clients and accepted server streams set `TCP_NODELAY` by default,
  as Python's `TCPClientInterface` and `LocalClientInterface` do. Python also
  sets keepalive probes and a 24-second user timeout on plain TCP; Fabric
  applies those to Backbone and I2P-tunneled streams only.
  Python-style `i2p_tunneled` TCP clients and TCP server accepted streams use
  the Reticulum I2P socket profile (`TCP_NODELAY`, keepalive enabled, and on
  Linux/Android 45-second user timeout, 10-second keepalive idle, 9-second
  keepalive interval, and 5 probes), and `tcp_server` status settings preserve
  the accepted config flag. TCP/Backbone listeners refresh daemon/RPC runtime
  status with bind/listener state, accept counters, client liveness defaults,
  and the latest accepted stream snapshot. Ordinary TCP clients and Backbone
  clients emit reconnect events that re-synthesize tunnel state after
  reconnect, matching Python initiator-client behavior for non-KISS stream
  interfaces.
- BackboneInterface and BackboneClientInterface config compatibility over the
  existing TCP/HDLC runtime, including listener/client alias handling and
  Backbone's larger default MTU. Backbone listener child streams and outbound
  Backbone client streams apply Reticulum-style socket tuning through a
  dedicated hook: `TCP_NODELAY` on every platform and, on Linux/Android,
  `SO_KEEPALIVE`, TCP keepalive idle/interval/count, and TCP user timeout.
  Backbone streams also opt into the shared HDLC liveness watchdog, emitting
  idle keepalives, marking stale reads, and reconnecting after read timeout
  without changing ordinary TCP client/server defaults; focused watchdog tests
  now cover keepalive, stale, active-after-read, and read-timeout event order,
  and local slow-reader evidence proves the bounded HDLC tx queue backpressures
  instead of draining unbounded work while a Backbone peer stops reading. The
  pinned Python interop workflow now also runs a Python selector/epoll slow-reader probe
  with `backbone_selector_backpressure_probe.py`, requiring
  `EpollSelector` on Linux, plus a live pinned Python Reticulum
  `BackboneClientInterface` transmit-buffer probe with
  `backbone_python_reference_backpressure_probe.py`, comparing those results
  with the Rust `backbone_hdlc_stream_backpressures_when_peer_stops_reading`
  proof. The same ignored `python_channel_interop` workflow now also includes
  focused live Backbone channel, link-data, request/response, and resource
  roundtrips in both directions between Rust's Backbone-tuned TCP/HDLC path
  and Python `BackboneInterface`/`BackboneClientInterface`. Python
  `BackboneInterface` configs using `remote` now have focused daemon
  parse-to-bootstrap/status coverage as `backbone_client`.
- LocalInterface TCP-loopback listener/client-attach plus Unix filesystem and
  Linux/Android abstract AF_UNIX shared-instance listener/client-attach
  compatibility over the existing stream/HDLC runtime, including Python's
  global `[reticulum] share_instance` synthesis when no explicit local
  shared-instance interface is configured, Python's default
  `127.0.0.1:37428` endpoint, `@rns/<instance_name>` Unix naming, and
  262144-byte local MTU. Python-style `force_shared_instance_bitrate` pacing
  delays outbound shared-instance packet writes before HDLC framing on TCP and
  Unix client streams. Unix client-attach retries after initial connect
  failures and reconnects after stream disconnects; TCP and Unix attach
  reconnect signals re-synthesize tunnel state through `reticulumd`, and
  attached shared-instance clients wrap one-hop outbound packets in transport
  headers before handing them to the shared instance. When global
  `share_instance` synthesizes an implicit TCP `LocalInterface`, that listener
  can now coexist with another configured TCP or Backbone listener by starting
  as a daemon sidecar while explicit multi-listener TCP configs still use the
  primary single-bind selector. Software TCP and Unix shared-instance smokes now
  prove strict daemon startup, loopback listener status, attach-client status,
  filesystem Unix listener startup, Linux abstract Unix listener/client attach,
  Python local MTU and bitrate alias reporting, fake shared-instance attach,
  and `rnstatus-rs` JSON/human output without another local Reticulum process.
  The Unix report records
  `evidence_scope = "software_unix_shared_instance_local"` so it is not
  mistaken for multi-process Python shared-instance interop evidence. A pinned
  Python shared-instance smoke now records
  `evidence_scope = "python_shared_instance_tcp_unix_attach_announce_payload_and_lifecycle"` after
  `reticulumd` attaches to real Python Reticulum shared instances over TCP and
  Linux abstract Unix sockets. Pinned Python peers assert exact UTF-8 announce
  `app_data` in both directions on both transports, alongside traffic-client
  `announced_count` and shared-server `local_client_rxb_total`/`local_client_txb_total` counters; that
  process smoke now also SIGINT-stops `reticulumd`, observes its AF_UNIX client
  disappear from the Python shared instance, restarts the daemon, and checks
  the configured interface returns to `attached`. This remains selected Linux
  software evidence, not daemon application-level packet consumption, broad
  application-level shared-instance traffic, physical-interface, or cross-platform parity. Independent rns-rs evidence
  separately attaches a real local client to an LXMF-rs `reticulumd`, discovers
  an LXMF-rs endpoint across the daemon, exchanges encrypted packets and proofs
  in both directions, replaces the daemon, verifies client identity continuity
  plus interface-down/up reconnection, and repeats both traffic directions.
  That cross-implementation scenario also guards final-hop transport-header
  removal after a shared-instance hop. LocalInterface #384 evidence
  is included in the executable Reticulum interface parity audit at
  `target/reticulum-interface-parity-audit/report.json`, which records
  `evidence_scope = "reticulum_interfaces_384_385_parity_audit"`, accepts
  `RNODE_HIL_ARTIFACT_MANIFEST` for
  `schema = "reticulum_interface_hil_matrix_artifacts.v1"` SHA-256 checking,
  and lists `missing_full_parity` when paired RNode evidence is incomplete.
- PipeInterface subprocess stdin/stdout transport with Python-style command
  parsing, HDLC packet framing, respawn delay, default MTU, and live subprocess
  status reporting through daemon/RPC `_runtime.pipe.status`. A software
  fake-subprocess smoke now proves strict daemon startup and `rnstatus-rs`
  JSON/human reporting for a running `cat` subprocess without external devices.
  The Linux production-worker regression additionally verifies a valid packet
  roundtrip through the replacement child after respawn; cross-platform
  subprocess and independent remote-peer behavior remain unverified.
- UDP unicast and multicast with peer routing, multicast proof fallback,
  Python-style `device` broadcast-address defaults via host interface lookup,
  IPv4 broadcast socket sends, and Python `UDPInterface` alias semantics where
  shared `port` can default both listen and forward ports but `listen_port`
  alone does not imply forwarding. Daemon/RPC status now refreshes UDP bind
  state, role, last observed peer-route count, packet, byte, drop, and error
  counters into `_runtime.udp.status`, and `rnstatus-rs` renders those rows for
  operators. A software loopback smoke now proves Python-style alias parsing,
  strict startup, bound loopback status, and malformed-datagram
  `bytes_rx`/`decode_errors` telemetry without external network services.
  Runtime interface mutation now hot-applies host-bound and device-bound TCP
  server listeners, including loopback, `localhost`, IPv4 wildcard, concrete
  local addresses, hostnames, and device-selected IPv4/IPv6 addresses, plus explicit UDP listener, peer,
  multicast-bind, and multicast-forward records through `set_interfaces` and
  `reload_config`, while `device`-bound, non-local concrete, and broader TCP server
  startup-only interface families and UDP partial-target and out-of-range-target records remain
  restart-required or invalid. Device-bound UDP records resolve Python-style
  IPv4 broadcast defaults during hot-apply. Duplicate
  TCP server and UDP binds are rejected before mutation. Hot-applied explicit
  TCP server records attach live daemon/RPC `_runtime.tcp.listener_status`
  metadata, hot-applied explicit UDP records attach the runtime iface and
  refresh live daemon/RPC `_runtime.udp.status` counters under focused
  software tests; multicast-bind and multicast-forward hot-apply use the
  transport peer-routing helper.
- Serial now refreshes live daemon/RPC status with open/reconnect, HDLC frame,
  packet, byte, EOF, queue, decode, serialize, read, and write-error counters.
  Serial KISS and AX.25 KISS retain Python-compatible AX.25 UI header wrapping
  over the serial KISS runtime. Android-style KISS beacon aliases
  `beacon_interval` and `beacon_data` feed the same ID beacon runtime as
  Python `id_interval` and `id_callsign`. KISS/AX.25 KISS and KISS TCP now
  refresh live daemon/RPC status with packet, data-frame, command-frame, byte,
  flow-control, queue, AX.25 drop, and error counters, and `rnstatus-rs`
  renders those counters alongside configured bearer metadata. A software
  fake-PTY smoke now proves Python-style serial `KISSInterface` and
  `AX25KISSInterface` configs, strict startup, KISS startup command emission,
  fake READY handling, and refreshed daemon/operator status without attached
  modem hardware. The same smoke now sends Ctrl-C after capturing running
  status and requires both fake serial PTY slaves to close; its report is
  tagged `software_fake_pty_serial_kiss`. This proves software teardown of
  these two configured serial KISS runtimes only, not device-family coverage or
  physical serial behavior. Python
  `TCPClientInterface` configs with `kiss_framing = true` now have focused
  daemon parse-to-bootstrap/status coverage as `kiss_tcp_client` with
  `_runtime.kiss_tcp.status`, plus a software fake-TCP smoke proving strict
  startup, KISS startup command emission, fake READY handling, and refreshed
  daemon/operator status without a real Wi-Fi KISS bridge or TCP modem.
  BLE GATT now
  refreshes live daemon/RPC status with connection/subscription, packet, HDLC
  frame, notification byte, payload byte, write-chunk, reconnect, startup
  phase, queue, decode, serialize, read/write, buffer-drop, cleanup, and
  last-error counters alongside configured BLE UUID and lifecycle timeout
  metadata.
- AutoInterface discovery, authenticated peering, peer lifecycle, duplicate
  suppression, multicast announcements, data sockets, transport bridging, and
  live carrier-runtime status reporting, including polling reconciliation for
  already adopted link-local address replacements, supervised per-interface
  discovery and data-listener receive loops, adopted-interface add/remove/change
  diff planning with explicit state apply semantics, daemon-side add/remove
  lifecycle application for active and zero-initial AutoInterface runtimes,
  Python-style multicast echo freshness seeding when adopted interfaces are
  added at runtime, stale outbound route pruning after restart/removal, dynamic
  multicast/reverse announce source refresh after replacement, and Python-style
  fallback from unknown `multicast_address_type` values to `temporary`.
  Timed-out peer jobs now also stop the matching virtual interface and prune
  its outbound route, matching Python `peer_jobs()` teardown while retaining
  active peer routes.
- A daemon-binary loopback regression calls the same activation helper used by
  native startup, registers the daemon's multicast `InterfaceManager` channel
  and transport adapter, waits for runtime task/socket teardown and channel
  removal, then restarts on the same test-owned discovery/data ports. Native
  plan discovery and device filtering are unchanged. This is one software
  lifecycle slice. A failed activation after discovery bind also removes the
  host channel and releases that socket, as covered by a daemon-binary rollback
  regression. Full daemon process shutdown, native carrier loss, platform
  coverage, and the broader #614 interface-family matrix remain open.
- Serial, TCP/Wi-Fi, and feature-gated BLE LoRa/RNode with startup probes,
  Python and Android-style selector aliases, configuration validation,
  telemetry, flow control, teardown, display-capable BLE external-framebuffer
  disable before shutdown, frame-level helpers for blink, Bluetooth control,
  display/NeoPixel controls, interference-avoidance control, Wi-Fi settings,
  config save/delete, firmware-update metadata, and ROM/EEPROM read/write/wipe
  requests, and live daemon/RPC `rnode_status` refresh plus compact
  `rnstatus-rs` human summaries for probe and radio state, with an opt-in
  prepared-host smoke harness for serial, TCP/Wi-Fi, or BLE RNode devices.
  The bearer-neutral `RnodeBearerBackend` and single-attempt
  `RnodeBearerKissInterface` reuse that KISS/probe/configuration runtime for
  platform-owned BLE and Bluetooth Classic streams. Focused
  no-default-feature tests cover shared framing, notification preservation,
  empty-read backoff, cancellation-safe and idempotent close, and contextual
  close-failure status during aborted startup. Native Android callback/resource
  behavior, physical RNode BLE/SPP lifecycle cycling, and long-running hardware
  soak evidence remain `hardware-unverified` external mobile/HIL work.
- A private factory at the native BLE worker boundary supports deterministic
  software fault injection of missing `CMD_DETECT`: the actual worker reaches
  its configured bounded fallback, sends deferred configuration, and verifies
  cleanup followed by fresh-backend restart after an injected disconnect. This
  does not exercise native GATT or a
  physical BLE device; pinned Python `ble_detect_timeout` behavior is five
  seconds at Reticulum `99de23c040d507e3fefca19e87b182302902725d`.
- Meshtastic tunnel support includes the reference `RETICULUM_TUNNEL_APP`
  framing/reassembly layer, modem-preset pacing, missing-chunk requests,
  node/destination route learning, an injectable bearer handle, daemon config
  startup, runtime status refresh, and deterministic loopback simulation.
  Native serial/TCP/BLE device evidence remains hardware-unverified.
  The software row is implementation-complete with a committed 32-seed loss
  and reordering corpus plus malformed-command/error-state coverage.
- Shared serial/TCP RNodeMulti baseline with nested vport subinterfaces,
  `CMD_SEL_INT` KISS vport selection, direct routing to virtual child
  interfaces, Python-style child enabled/interface-enabled handling, broadcast
  fanout only to outgoing children, and startup probe validation for detect,
  firmware `>= 1.74`, platform, MCU,
  `CMD_INTERFACES` discovery, hardware-reported configured vports, and
  selected-vport radio command/status bookkeeping. Safe RNode management
  commands can be queued through daemon RPC by selecting the parent interface
  and providing a configured child `vport`; the transport writes `CMD_SEL_INT`
  before each queued management frame. Parent-level Python
  `id_callsign`/`id_interval` settings fan out raw callsign ID beacons on
  outgoing subinterfaces after first traffic. Software fake-TCP and fake-PTY
  smokes now prove Python-style TCP parent config, serial PTY parent config,
  strict startup probe/status refresh, `rnstatus-rs` JSON/human reporting, and
  `rnodeconf-rs` vport blink dispatch through the real daemon path without
  hardware. Strict startup mode preflights
  the configured serial or TCP parent endpoint and records startup failure
  instead of registering management targets when the endpoint is unavailable.
  Display-capable ESP32/NRF52 devices get Python-style external-framebuffer
  disable during teardown before per-vport radio-off and leave-host payload
  `0xff` frames. Daemon/RPC snapshots refresh over the `radio_status` runtime
  metadata schema, including stream/probe state, last-error reporting, and
  accepted or partial startup-probe firmware/platform/MCU/interface metadata
  from non-cancelled probe attempts, with an opt-in prepared-host smoke harness
  for serial or TCP RNodeMulti devices.
- Shared serial Weave baseline with WDCL over HDLC framing, discovery
  handshake response, endpoint event learning, virtual peer child interfaces,
  inbound endpoint packet routing, direct endpoint command writes,
  target-scoped remote-display frame capture with byte-coverage completion,
  CPU/task/memory stat parsing, and transport-side status bookkeeping refreshed
  into daemon/RPC `_runtime.weave.status`, with `rnstatus-rs` rendering remote
  switch ID, byte/frame counters, invalid-frame and last-log diagnostics,
  display progress/color, CPU/memory, and task-stat counts plus a
  `--weave-display` display-focused view and a Python-compatible
  `WDCL_CMD_REMOTE_DISPLAY` enable/disable frame primitive, live
  `weave_remote_display_control` RPC dispatch, and `weaveconf-rs`
  enable/disable commands, including software cancel/stop closure of link,
  WDCL-connected, and endpoint state. A software fake-PTY smoke now proves
  signed WDCL discovery, connected status refresh, endpoint/display/device-stat
  reporting, `rnstatus-rs --weave-display`, and live `weaveconf-rs`
  remote-display enable/disable dispatch through the real daemon path without
  hardware, with an opt-in prepared-host smoke harness for connected serial
  Weave devices.
- I2P SAM baseline, with transient stream sessions, `.i2p` name lookup, HDLC
  framing, virtual peer child interfaces, direct peer sends, broadcast fanout
  across configured peers, `STREAM ACCEPT` connectable sessions, and private
  destination key persistence under the daemon storage root by default or under
  explicit `state_path`/`storagepath` when configured,
  using Python-compatible hashed `.i2p` filenames with old-format key reuse and
  identity-bound new-format key names for generated destinations. Missing
  explicit SAM host/port config honors Python's `I2P_SAM_ADDRESS` `host:port`
  environment default before falling back to `127.0.0.1:7656`. Startup metadata
  reports the derived `.b32.i2p` endpoint for persisted keys and keys generated
  during startup, plus transport-side tunnel state, keepalive, stale,
  read-timeout, per-peer counter bookkeeping, and bounded closed-incoming-peer
  history refreshed into daemon/RPC `tunnel_status` runtime metadata. Local
  fake-SAM tests now cover outbound peer-loop session creation, lookup, stream
  connect, HDLC writes, connectable accept-loop incoming `STREAM ACCEPT`,
  virtual child registration, HDLC ingress, direct outbound egress over accepted
  streams, cleanup, and daemon/RPC status refresh for connected outbound and
  incoming peer rows without requiring a prepared I2P router. A production
  accept-loop fake-SAM regression now drives an expired STREAM session through
  session recreation and successful incoming-peer registration. This is local
  software evidence only; SAM session IDs now include the daemon transport
  identity when available to avoid cross-process ID collisions on a shared
  router, and expired accept-session IDs recreate the connectable session
  instead of retrying a dead ID indefinitely. A pinned-Python comparison also
  found the outbound peer waits `RECONNECT_WAIT` (15 seconds) after an
  established stream ends; Rust now waits its configured reconnect delay after
  stream teardown. A production-loop fake-SAM regression verifies the delay
  with a shortened test duration, and Verify runs that focused test. Local
  software only; real-router behavior and the broad #614 family/platform matrix
  remain unverified.
  The config parser accepts I2P-local IFAC aliases `ifac_netname` and
  `ifac_netkey`, preserves nonempty whitespace literally, and uses them when
  canonical credential aliases are empty. A configured fake-SAM regression
  checks first-traffic plaintext rejection and authenticated ingress/egress;
  public-router and remaining carrier-family lifecycle acceptance stay open.
- Feature-gated native RNode BLE and VR-N76 KISS-over-BLE. The VR-N76 native
  interface now exposes live daemon/RPC `_runtime.vrn76.status` metadata with
  connection, subscription, readiness, startup-write failure, and queued packet
  counters, and `rnstatus-rs` renders a compact human summary. An opt-in
  prepared-host smoke harness records VR-N76 daemon startup,
  connected/subscribed/ready, and counter evidence under `target/vrn76-hil/`
  with `evidence_scope = "prepared_host_vrn76_ble_readiness"`; broader write,
  indication, disconnect, reconnect, adapter, firmware, and channel-ID
  hardware evidence remains pending.

Python-style interface-driven `tcp_server` startup now works from config
without Rust-only transport overrides.

Cached remote path-response announces now carry `PacketContext::PathResponse`
when scheduled from a known path, matching Python's `PATH_RESPONSE` treatment
for direct path answers and keeping ordinary announce rebroadcast policy
separate from path-response delivery.
A remote announce with no next-hop interface on file is now blocked on every
outgoing interface mode, matching the non-mode-specific rung Python's
per-interface announce ladder opens with, where previously only roaming and
boundary rejected it. The rung is scoped to remote announces, so a destination
this node owns stays announceable.
When an ordinary announce is already queued for the same destination, a due
known-path `PATH_RESPONSE` now drains first and the ordinary announce
rebroadcasts afterward, matching Python's `held_announces` ordering.
A path response leaves when its grace period ends (400 ms, 1.9 s for a roaming
requester), also when its announce is read back from disk. RNS 1.6.2 has the same
grace periods and sends at its next check, up to a second later
([details](current-roadmap.md#path-answers-sent-when-they-are-due-2026-12-26)).
Unknown-announce ingress limiting now has harness-dispatchable local evidence
for Python-style per-interface holding and lowest-hop release, preventing one
bursty ingress interface from masking independently releasable held announces
on another software ingress. Its defaults are the pinned 1.5.2 `IC_*` values: a
burst needs three announces, holds for 15 s plus a 15 s penalty, then releases
one held announce every 5 s. Python starts the penalty with the burst, so it can
release up to 15 s sooner.
Unknown-path discovery requests now retain the requesting interface while
recursive discovery is forwarded, then answer that requester with an immediate
direct `PATH_RESPONSE` when a matching announce arrives.
Recursive path-request forwarding now respects Python's interface announce
pacing gates: queued announces and active announce-cap windows block recursive
requests, and admitted recursive requests advance the cap window.
Path-request duplicate/throttle scoping now has focused software coverage:
inbound duplicate request suppression is scoped by destination, requesting
transport, request tag, and ingress interface and expires after the request
timeout; local path-response suppression is scoped by destination, requesting
transport, request tag, and egress interface; recursive request caps and queue
limits are scoped per source interface; and expired recursive requests release
that interface capacity. This does not claim full transport parity; live mesh
and public-network behavior remain deferred.
For #614 BLE runtime evidence, the deterministic worker regression now covers
recovery after native-style notification EOF: it verifies session cleanup
before fresh-backend reconnect and cleanup of the recovered session on stop.
This is simulated software evidence only; native GATT, platform-specific
cleanup, and physical recovery remain open, so the broader native-interface row
remains partial and hardware-unverified.
The BLE worker also now selects interface cancellation while startup is
pending; a deterministic backend that blocks in `connect()` verifies the
startup future is dropped, the backend is closed, and the worker exits. This
does not cover forced task abortion or native GATT cancellation.
Unknown recursive path discovery now also respects Python's
`DISCOVER_PATHS_FOR` interface-mode gate, forwarding only from access-point,
gateway, and roaming interfaces and suppressing waiting discovery requester
state for full, point-to-point, and boundary interfaces.
Per-interface `announces_from_internal` and `announces_to_internal` now reach
the announce broadcast decision, parsed from an interface's own configuration on
both the startup and hot-apply routes. An interface that opts out of
`announces_from_internal` refuses a remote announce whose next hop is an
internal-mode interface, and an internal-mode interface refuses one that reached
this node over a boundary unless that boundary sets `announces_to_internal`.
Applying shared config to a live interface reaches the virtual children already
registered on it, so a discovered peer carries the new policy without being
recreated.
Per-interface `recursive_prs` now parses on the same two routes, is inherited
by virtual and accepted children as RNS 1.5.5 copies it onto spawned
interfaces, and makes an unknown path request search from any mode ahead of the
boundary-only filter, as in `Transport.path_request` (#649 residual,
[delta ledger](rns-1.5.5-delta.md#649-residual)). Fractional `announce_cap`
percentages below 1 remain unsupported by the Rust config parser.
A relayed unknown path request is paced per outgoing interface, as
`Transport.request_path(on_interface, recursive=True)` does, and a retry is
relayed when no interface could send the first one (#858; RNS 1.6.2 ignores
such retries until its 15-second discovery entry expires). A request over
budget waits for the budget, where RNS 1.6.2 drops it; what an interface sends
stays within `announce_cap`
([limits](current-roadmap.md#queued-lookups-and-shorter-waits-at-relays-858-2026-12-24)).
Duplicate filtering now matches two additional pinned-reference cases: attached
shared-instance clients defer duplicate rejection to their owner, while a
standalone transport suppresses an exact repeated `LinkRequest`. Both have
focused Rust regressions, and the latter also has a fault-injected Python→Rust→
Python forwarding trace in Verify CI. Other packet/proof duplicate classes
remain unverified; post-restart LXMF queue retry now has focused pinned-Python
evidence in the matrix below.
An ordinary single-destination `Proof` replay now has a production-ingress
regression: the first packet is admitted and its exact duplicate filtered,
matching the pinned Python generic hash-list rule; its ignored differential
passed against exact Reticulum `99de23c040d507e3fefca19e87b182302902725d`.
Other packet/proof duplicate classes and LXMF retry modes beyond the covered
OPPORTUNISTIC and DIRECT queued-message cases remain unverified.
Incoming announces now carry their Python-format random blob through validation
into the path table. The table preserves bounded random-blob history for
Python-format persistence, ignores duplicate/stale blobs, refreshes known paths
from fresh same-hop or better announces, and allows expired or newer higher-hop
announces to replace the route and downstream announce side effects.
Routed link-table proof timeouts now model Python's unresponsive-path
exception for one-hop paths and link requests that previously took a one-hop
route: Rust marks the existing path unresponsive, requests rediscovery while
blocking the ingress interface, and allows a same-timebase higher-hop announce
to replace the unresponsive route. The timeout is Python's, six seconds per
remaining hop plus one packet on the outgoing interface, checked every second.
Never-activated outbound links now expire their stale destination path and
schedule Python-style rediscovery path requests, with the 20-second
`PATH_REQUEST_MI` throttle and shared-instance client suppression.
A pending outbound link now reaches that handling by age rather than only when
a caller closes it: `Link` carries the establishment timeout `RNS.Link.__init__`
sizes from the first hop's own timeout plus `ESTABLISHMENT_TIMEOUT_PER_HOP` per
hop to the destination, and the check-links job closes a link that outlives it
with the closed-pending path expiry and rediscovery. Inside the timeout the
request is repeated as before. The clock measures an attempt, not its latest
retransmit, so an automatic repeat of a still-pending request leaves it running
while an explicit restart begins a new one. Python's `teardown_reason = TIMEOUT`
is surfaced to callers as `LinkEventData.close_reason`; a retry-exhausted
channel likewise preserves the role-specific teardown reason on its single
closed-link event and returns a LinkClose packet that closes a paired Rust peer
Link. A pinned-Python retry-exhaustion trace over a live carrier remains
unverified.
`Transport::set_receipt_handler` takes `&self`. The handler it installs already
lives behind the transport's own lock, so exclusive access bought nothing,
while a `Transport` is an `Arc` by the time a client is ready to install one
(`InProcessBackendConfig.transport` is `Arc<Transport>`); through `&mut self`
such a transport could never receive delivery proofs at all. Evidence installs
a handler through an `Arc<Transport>` and sees a receipt reach it.

The library now builds the two link payloads a client previously had to pack
itself. `Link::request_payload` packs `RNS.Link.request`'s
`[time, truncated_hash(path), data]` envelope and returns the resource-branch
request id with it, keeping Python's rule that the body is packed as its own
msgpack type and never as a byte string, since `Link.handle_request` hands
`unpacked_request[2]` to the service handler as it stands.
`Link::identify_payload` and its free-function form for a link known only by id
build `RNS.Link.identify`'s `public_key ++ verifying_key ++ sign(link_id ++
keys)`, and `unpack_response_envelope` reads the `[request_id, response]`
envelope. `reticulumd`'s own builders delegate to them. Evidence pins the
envelope's three elements and its body type, the resource request id, the
identify payload against the crate's own receive-side parser and its link
binding, and the response envelope's accept and reject cases.
Known-path requests received on a roaming-mode interface are no longer answered
when the learned next-hop interface for that path is the same interface,
matching Python's roaming-interface loop suppression.
Known-path requests that arrive on roaming-mode interfaces through a different
learned next-hop now apply Python's extra roaming response grace before sending
the direct path response.
Scoped daemon path requests now keep broadcast packet semantics while selecting
only the requested interface at dispatch time, and scoped/tagged refreshes still
issue when an unscoped cached path is already known. The local `rnx
rnpath-smoke` daemon mesh now exercises that path with `rnpath-rs --on-iface
--tag-hex` after the unscoped non-neighbor route is discovered.
Pinned Python path-discovery interop now covers Rust `reticulumd` requesting a
previously unknown Python delivery path over loopback TCP, observing found
route metadata through `path_status`, and confirming the route through
`rnpath-rs --json`. A sibling pinned Python case then reissues `rnpath-rs` with
`--on-iface` and `--tag-hex` over the learned interface, proving the
scoped/tagged daemon dispatch path and result metadata against a Python-learned
route instead of only local Rust daemons.
The mirror Python-origin path-request case suppresses Rust startup/periodic
announces, holds a quiet window where Python still has no Rust delivery path,
and then proves Python `RNS.Transport.request_path()` can discover the Rust
delivery destination over the same software loopback path.
Restored path-table cached announces are now kept as lookup/cache material
rather than scheduled as fresh announce rebroadcasts at startup, while still
serving known-path responses. Path-table save filters routes without cached
announce material, and restore ignores stale/expired Python-format active and
tunnel path-table rows before reintroducing resolver/cache state.
Malformed per-entry cached announce files and cached announces whose decoded
destination does not match the active/tunnel path row are skipped without
poisoning other valid restored routes, while malformed `destination_table` or
`tunnels` files still surface as daemon restore errors.
Daemon/RPC `_runtime.reticulum.path_table_restore.skipped` now reports
per-reason active/tunnel skip counters for unmapped interfaces, expired rows,
missing or invalid cached announces, mismatched cached destinations, duplicate
tunnel packet hashes, and identity conflicts.
Shared-instance clients now skip local path-table save and restore work like
Python Reticulum.
Tunnel-only restored announces are also retained as cache material, so paths
restored when a tunnel reappears can answer later known-path requests with
direct `PATH_RESPONSE` packets. Restored tunnel paths now preserve bounded
Python-format random-blob windows and compare them with any active path, so a
reappearing tunnel cannot replace a fresher active route unless the existing
path is expired or the tunnel path is at least as fresh under Python's
timebase rules, with active-preservation and fresher-tunnel replacement
evidence.
A node that will not retransmit no longer files the announces it hears into the
retransmission queue, matching Python's
`(transport_enabled() or is_from_local_client) and context != PATH_RESPONSE`
guard on the `announce_table` insert. Those announces are cached rather than
dropped, since path-table persistence rebuilds the announce packet from the
announce table instead of from a packet hash, and a cached announce that
supersedes a queued one refreshes it in place so persistence and later path
responses read the announce the path table accepted. Refreshing a destination
the cache already holds no longer evicts an unrelated one. A local-client
announce is drained on the first controlled production-worker tick after its
immediate deadline, including on a passive shared instance; the regression
proves no send before or at the strict deadline, exactly one broadcast just
after it to the receiving child, and no later retry. The pinned Python
differential executes the announce-job branch with a controlled clock and
verifies the same strict comparator, one-retry limit, 1.0 s announce check and
0.25 s jobs poll; the ideal polling bound remains 1.25 s. This is not a full
live daemon schedule trace. Parent-interface classification is covered
by the pinned-Python predicate differential. Pinned
shared-instance evidence currently covers TCP/Unix attachment and announce
fan-out plus a direct application/restart trace. A pinned two-carrier Python
Channel trace now covers discovery, link establishment, ordered delivery, and
the reply path through one forwarding Rust transport; a companion split
Resource trace waits for the remote endpoint's exact callback digest. Mixed
multi-hop duplicate-suppression, cross-peer persistence and carrier recovery,
physical, and public-network evidence remains open. Link close events now also
expose the pinned reference's `TIMEOUT`, `INITIATOR_CLOSED`, and
`DESTINATION_CLOSED` reason codes, covered by focused lifecycle and maintenance
regressions.

Enabled unknown interface kinds still parse so operators can see them in daemon
status, but daemon startup marks them as failed with explicit
`unsupported interface kind` runtime metadata instead of silently dropping the
record.

`RNS/Interfaces/*` includes implemented, tested carrier runtimes. The forward
candidate now exercises the daemon IFAC path on pinned Python/Rust TCP and UDP
and selected software carrier adapters, while remaining carrier-family
coverage is still a software parity gap, distinct from hardware evidence. Backbone
now has Python selector/epoll and live Python Reticulum BackboneClientInterface
slow-reader probes for the same qualitative backpressure workload, plus focused
live Rust/Python Backbone channel, link-data, request/response, and resource
roundtrips in both directions against the pinned Python Reticulum reference.
AutoInterface
now has daemon-side dynamic add/remove reconciliation for an active runtime
using the implemented diff plan plus discovery and data listener supervisors.
Zero-initial startup now keeps the polling reconciler and scheduler runtime
alive for later adopted devices, and the supervisors track replacement-stop
tasks so dynamically replaced listeners are drained during restart, removal, or
runtime shutdown. `_runtime.auto.carrier_runtime` now exposes the last peer
lifecycle job's expired-peer count, reverse peer announce count, missing
initial multicast echo count, carrier event summary, post-job peer count, and
peer-data admitted/delivered/decode-failed/RX-closed outcomes in software
daemon tests, making Python-style peer expiry/reverse-announcement state and
transport handoff failures visible without claiming public or hardware
discovery parity. A software-only smoke records the existing transport and
daemon AutoInterface regressions under
`target/auto-interface-software-smoke/` with
`evidence_scope = "software_auto_interface_runtime"`, explicitly excluding
Linux namespace churn, real Wi-Fi/Ethernet churn, public-network soak, and
external-client evidence.
An opt-in Linux namespace prepared-host smoke now records
zero-initial add, link-local replacement, and removal churn evidence through
refreshed `_runtime.auto` status with `evidence_scope =
"linux_namespace_dummy_churn"`; broader prepared-host interface churn evidence
across real Wi-Fi, Ethernet, and platform combinations remains pending.

`I2PInterface` is tracked as an in-progress family: configured outbound peers
and connectable sessions can run through SAM, and transport-side tunnel
watchdog/status bookkeeping is refreshed into daemon/RPC interface status, with
fake-SAM coverage for outbound peer-loop writes, connectable accept-loop HDLC
ingress, accepted-stream direct egress, cleanup, and runtime counter/status
updates. Separate fake-SAM tests cancel outbound setup via daemon and interface
tokens while HELLO is stalled; each confirms worker exit and socket closure.
This is software coverage, not real-router or public-network evidence.
Private destination keys now follow Python's default daemon-storage injection
and hashed key-file naming, including old-format fallback when an existing
Python key is present. Missing explicit SAM host/port config now uses Python's
`I2P_SAM_ADDRESS` environment default when it is set to `host:port`.
`rnstatus-rs` human output summarizes the live I2P tunnel status for
operators, including outbound, incoming, closed, and aggregate byte counters.
The software fake-SAM smoke exercises strict daemon startup, destination
persistence, a transient outbound `NAMING LOOKUP` failure followed by recovered
connected peer state with cleared last error, connectable accept status,
accepted incoming peer visibility, and `rnstatus-rs` JSON/human output without
a real I2P router, with `evidence_scope = "software_fake_sam_i2p_runtime"`.
The opt-in prepared-host smoke can also require configured
outbound peers to reach `connected` state when `I2P_PEERS` is supplied. Its
report explicitly records whether the run proved only `sam_connectable_only`
behavior or `sam_connectable_with_outbound_peers` behavior, so no-peer runs are
not mistaken for outbound peer production parity. The real-SAM pair smoke now
records `evidence_scope = "sam_connectable_with_outbound_peers_real_pair"`
with connected dialer outbound and acceptor incoming peer rows for two local
daemons sharing one router, and can optionally record
`sam_connectable_with_outbound_peers_real_pair_soak` with periodic
`rnstatus-rs` samples for bounded single-router stability. The nightly HIL
matrix includes that pair path through the `i2p-pair` profile and uploads
`i2p-prepared-host-pair-artifacts`. Broader public I2P peer-set and
long-running production evidence remain pending.
Ordinary serial/TCP and feature-gated BLE `RNodeInterface` now refresh transport-side probe/radio
state into daemon/RPC `_runtime.lora.rnode_status`, and `rnstatus-rs` renders a
compact human summary for operators. Python `RNodeInterface` alias configs now
have daemon parse-to-bootstrap/status coverage as `lora` with
`_runtime.lora.rnode_status`.
Serial RNode preflight uses the RNode-specific validator for its 508-byte
payload limit, with a focused regression; the manual MeshChat POC exercised
that path on one attached device. This does not change the broader
`hardware-unverified` interface-matrix boundary. An opt-in prepared-host smoke
harness now records serial/TCP/BLE RNode lifecycle evidence under
`target/rnode-hil/` with
bearer-scoped `evidence_scope` values (`prepared_host_serial_rnode`,
`prepared_host_tcp_rnode`, and `prepared_host_ble_rnode`) so one prepared
endpoint is not mistaken for broad hardware parity. The prepared-host gate also
queues safe `rnodeconf-rs query-radio-state` and `blink` management dispatch
through the live daemon binding, records the command JSON artifacts, and
requires a post-management status snapshot that remains online, radio-on, and
free of command or hardware errors. Transport-side serial/TCP LoRa runtime
status now also reports safe-management commands, guarded persistent/destructive
boundaries, queue depth/capacity, accepted and failed operation counters, the
last operation ID/command/state, and the last management error for SDK/daemon
status consumers.
Software-only RNode BLE fallback/management evidence now writes
`evidence_scope = "software_rnode_ble_fallback_management"` under
`target/rnode-ble-software-smoke/`, covering feature-gated identifier/alias
matching, configured Android peripheral fallback exclusion, command-monitor
status/degraded fallback, outbound RNode BLE MTU rejection and MTU-sized transmit,
management-frame chunking/queueing, `rnodeconf-rs` extended management
command-to-RPC coverage, feature-gated `reticulumd` daemon `RnodeBle`
management bridge dispatch, persistent/destructive CLI guard enforcement, and
shared closed-queue cleanup regressions. A fake TCP RNode smoke now records
`evidence_scope = "software_fake_tcp_rnode_prepared_host_management"` by
running the ordinary prepared-host path against a deterministic local KISS TCP
peer and verifying startup, radio configuration, radio-state query, and blink
management frames reached the peer. RNode BLE #385 is covered by the executable
Reticulum interface parity audit, which requires the software evidence plus
serial, TCP/Wi-Fi, and BLE prepared-host RNode hardware reports before strict
full-parity mode can pass. The hardware reports are collected by
`tools/scripts/reticulum-interface-hil-matrix.sh` into
`target/rnode-hil/matrix/{serial,tcp,ble}.report.json` and summarized in
`target/reticulum-interface-hil-matrix/report.json` with
`evidence_scope = "reticulum_interfaces_384_385_hil_matrix"` plus
`target/reticulum-interface-hil-matrix/artifact-manifest.json` with SHA-256
digests. Nightly HIL
exposes this collection path through the `reticulum-interface-matrix` profile;
strict hardware reports must include endpoint,
bearer, firmware, platform, MCU identity, and capture provenance fields.
Display-capable BLE RNode shutdown now disables the external framebuffer before
radio-off/leave frames. Android configured RNode BLE reconnect now excludes
the failed configured peripheral from fallback scan matching, with shared alias
matching helpers and stable service-UUID fallback log context. Bearer-neutral
RNode startup preserves platform write caps after ATT MTU negotiation, blocks
payload writes until radio validation completes, and accepts older firmware
that omits only the radio-state echo after all other probe and radio parameters
match; focused regressions keep mismatches fail-closed. Serial/TCP RNode
streams now expose a transport-local management dispatch handle that writes
pre-encoded KISS command frames through the live KISS runtime; feature-gated
BLE RNode streams expose the same management dispatch through the Nordic UART
write path with BLE chunking.
The regular PR workflow now includes a native Windows `rnode-ble` test lane,
so target-gated WinRT compilation and deterministic pairing/runtime tests are
checked on `windows-latest`; that software gate is distinct from physical
paired-radio operation and remains pending until its hosted result is green.
Radio-state query and blink dispatch are covered by local duplex/mock tests,
daemon `rnode_management` RPC dispatch, `rnodeconf-rs` query/blink CLI tests,
and prepared-host safe-management artifacts when the serial/TCP/BLE HIL gate is
enabled. Daemon RPC and `rnodeconf-rs` also queue safe config read, ROM read,
display intensity/blanking/rotation/recondition/address, NeoPixel intensity,
and interference-avoidance enable/disable controls. Daemon RPC and
`rnodeconf-rs` additionally
queues guarded Bluetooth control, config save/delete, ROM write/wipe, hard
reset, firmware metadata, and Wi-Fi settings.
Frame-level helpers now cover Bluetooth disable/enable/pair control,
display/NeoPixel controls, interference-avoidance control, Wi-Fi settings,
config save/delete, firmware-update metadata, and ROM/EEPROM read/write/wipe
requests. The library also reads the answer to a ROM read:
`LoraConfig::parse_stored_config` decodes the radio configuration
`rnodeconf --tnc` saved with `CMD_CONF_SAVE` and the device starts up on, the
way `rnodeconf` reads it, only when `ADDR_CONF_OK` carries `CONF_OK_BYTE` and
with the two multi-byte fields big-endian. It returns a `StoredRadioConfig`
rather than a `LoraConfig`, since what a device reported is a different fact
from what a caller intends to apply. `Ok(None)` is a complete image holding no
configuration and a short read is `StoredConfigError::TruncatedImage`, so a
caller deciding whether to write settings cannot mistake a cut-short serial
read for a blank radio. `record_command_response` records the `CMD_ROM_READ`
payload and `LoraInterface::stored_config`, the management handle,
`runtime_status_json`, the daemon's `stored_config` command and
`rnodeconf-rs stored-config` return the parse, so the read is reachable on the
serial and TCP bearers rather than only to a caller owning its own transport;
the BLE and RNodeMulti bearers answer `Unsupported`. Evidence is a real
Heltec LoRa32 v4's values as `rnodeconf -i` reports them, plus the sentinel,
truncation and byte-order rules and the command-path capture; hardware evidence
for the read against a live device stays `hardware-unverified`.
Shared transport dispatch also removes interface records whose TX
queues have closed, including shared virtual-interface queues, preventing stale
closed paths from lingering after failed dispatch. Broad BLE management
hardware evidence across device, firmware, and operator workflows plus full
Python `rnodeconf` parity remain pending.
`RNodeMultiInterface` is tracked separately as an in-progress family: the
shared serial/TCP vport routing slice exists and startup validates detect,
firmware `>= 1.74`, platform, MCU, `CMD_INTERFACES`, and hardware-reported
configured vports. Selected-vport radio status bookkeeping and live daemon/RPC
`radio_status` refresh exist, including stream/probe state, last-error
reporting, accepted or partial startup-probe firmware/platform/MCU/interface
metadata from non-cancelled probe attempts, and the ordinary RNode radio-status
schema for each vport,
strict startup preflights the parent serial/TCP endpoint before registering
management targets, display-capable teardown disables the external framebuffer
before per-vport radio-off/leave frames, clean stream EOF/software stop reports
closed without masking read/write/probe failures, daemon RPC binds the parent
interface to the vport-aware management queue with explicit child `vport`
validation, and `rnstatus-rs` renders a compact human summary of that state
including the accepted probe metadata. Software fake TCP/PTY smokes now record
`software_fake_tcp_rnode_multi` and `software_fake_pty_rnode_multi` evidence
scopes with product-boundary notes so they are not mistaken for hardware
parity. An opt-in
prepared-host smoke harness now records serial/TCP RNodeMulti evidence under
`target/rnode-multi-hil/` with `evidence_scope =
"prepared_host_single_device_vport_probe"`, making clear that a passing run
proves one configured endpoint and vport set rather than broad production
parity across device, firmware, and radio combinations. Broader prepared-host
hardware validation and production parity are still pending.
`WeaveInterface` is also tracked as an in-progress family: WDCL/HDLC endpoint
packet routing, target-scoped display-frame capture with byte-coverage
completion, CPU/task/memory stat parsing, daemon/RPC status refresh, and compact
`rnstatus-rs` human summaries with remote switch, frame/log, display progress,
device-stat detail, and a `rnstatus-rs --weave-display` framebuffer/status view
exist. A Python-compatible WDCL remote-display enable/disable command frame
primitive is covered in transport tests, and `reticulumd` now wires live
dispatch through `weave_remote_display_control` with `weaveconf-rs`
enable/disable commands. Software cancel/stop now marks the runtime closed and
clears endpoint children. The software fake-PTY smoke now records
`software_fake_pty_weave` evidence scope with a product-boundary note so it
remains distinct from prepared-host hardware evidence. An opt-in prepared-host
smoke harness records
connected serial evidence under `target/weave-hil/` and can optionally prove
the live `weaveconf-rs` remote-display enable/disable dispatch against that
connected device. Its report distinguishes `prepared_host_connected_serial`
evidence from `prepared_host_serial_discovery_only` bring-up evidence, while
broader prepared-host hardware evidence across device, firmware,
display/status payload, and operator-workflow combinations remains pending.

## Highest-Priority Gaps

1. Close remaining announce/path/discovery edge-policy differences beyond the
   cached remote path-response `PATH_RESPONSE`, same-destination
   `PATH_RESPONSE`/ordinary-announce ordering, roaming same-interface
   suppression, and passed-on rebroadcast completion slices.
2. Capture broader prepared-host BLE/RNode lifecycle and safe-management
   evidence across bearer, device, firmware, and radio combinations.
3. Capture broader public I2P peer-set and long-running prepared-host evidence
   before claiming complete outbound peer production parity.
4. Capture broader RNodeMulti prepared-host hardware validation across device,
   firmware, and radio combinations.
5. Implement real utility equivalents only where product demand justifies them.

## Evidence

- The forward `rngit` (#612) evidence includes a pinned-RNS 1.5.4 production
  `handle_work` differential for edit authorization ordering: document
  `read:none` returns `NOT_FOUND / Document not found` and preserves content
  despite author-level document write/interact grants, matching Python's
  shared read-or-admin gate. This narrow case does not complete the work
  operation or permission matrix; see
  `docs/goals/reticulum-reference-parity-605/evidence/612-rngit.md`.
- Workspace unit and integration tests cover core, transport, daemon, serial,
  BLE, LoRa, AutoInterface, link, channel, buffer, and resource behavior.
- `.github/workflows/verify.yml` runs pinned live Python channel/link/request/resource and
  LXMF compatibility scenarios plus Python selector/epoll and live Python
  Reticulum BackboneClientInterface slow-reader probes for Backbone
  backpressure evidence.
- Nightly mesh, soak, and embedded HIL workflows provide additional operational
  evidence, but do not promote unsupported interface families to `done`.
- `tools/scripts/check-no-std-core.sh` (run by `cargo xtask ci --stage
  architecture-checks`) compiles the four metadata-designated core crates for
  `thumbv7em-none-eabi`, including optional Fernet and embedded Serde variants
  (#625/#676). The same job seeds optional/dev/build dependency and unlisted-edge
  violations, checks target transitive dependencies and mininode feature unification,
  and runs host embedded adapter checks. This is a compile/boundary gate, not
  device evidence; full `lxmf-wire` remains `std`-only (#646).

| Scope | Owner / evidence source | Status | Evidence type | Verified behavior | Remaining scope / limits |
| --- | --- | --- | --- | --- | --- |
| `#649 configured recipe dispatcher preparation` | Existing daemon configured startup loop and per-recipe dispatcher | verified locally | unit, native software | Mixed ordered startup preserves original indices, disabled entries, selected listener accounting, Auto injection and unique shutdown, seeds, tunnel and status effects. Baseline and extracted characterization pass; 31 library/617 binary daemon tests and focused gates pass; two independent reviews approve. | Preparation milestone; root/effect and publication cutover are qualified separately in the following row. Trusted restoration is separately qualified below; finite family composition remains open under BOOTSTRAP.md. |
| `#608/#649 configured root ownership and retirement` | Existing daemon mutation worker, typed configured startup batch, InterfaceManager retirement fence | verified locally | unit, native software, controlled syscall trace | Actual startup roots/effects retain original recipe identity and private record positions; duplicate unnamed roots remain distinct through Apply and discovery disable. One immediate/two-second publication owner replaces detached refreshers; initial and empty control projections are authoritative. Cancelled shutdown keeps the original join, rejects new work during retirement, settles every captured worker/auxiliary and preserves unrelated roots. Late ordinary/virtual child admission is fenced; Transport route cleanup survives earlier manager removal. Daemon 31 library/630 binary and transport 1,047 passing tests (12 existing ignored) support the bounded cutover. Auto exclusive-bind assertions are unchanged in isolated exact-test children after a traced pre-exec Pipe descriptor-inheritance control. | Trusted restoration is separately qualified below; the twenty-family lifecycle matrix remains open under BOOTSTRAP.md. Retained radio/control fixtures do not qualify packet I/O, hardware or physical networks. Whole-item integration/hosted CI remains pending. |
| `#649 restoration constructor preparation` | Existing configured recipe context and TCP listener adapter module | verified locally | unit, native software | Lower recipe helpers receive only the existing strict preflight flag. Selected listeners share their original builder/prepared-start/readiness path while keeping CLI-or-config strictness separate. Three native cases pass before/after extraction; missing-recipe rejection preserves an unrelated root. Full daemon 31 library/634 binary tests pass. | Behavior-preserving preparation only. Trusted restore context/effects are qualified in the next row; the finite family matrix remains open, with no carrier or whole-issue promotion. |
| `#608/#649 trusted configured restoration` | Existing mutation worker; shared per-recipe/selected-listener startup; owned startup context and reconnect completion | verified locally | unit, native software | Original recipe indices and current private publication slots survive disable/restore and public endpoint replacement. New KISS native authentication/reorder and exact unrelated TCP traffic pass; strict listener failures retire and retry. Successful common status and explicit degraded/validation-only outcomes remain truthful. First restored Weave control is available while following test-owned SAM preparation waits. Native roots retire before reconnect completion; real disabled-discovery shutdown and injected panic/timeout/cancel cases join or abort and join. Eighteen focused controls and full daemon 31 library/642 binary tests pass; review-identified publication regressions have retained red/green evidence. | Bounded trusted-constructor and publication/lifetime evidence. I2P context and Weave control fixtures do not establish SAM/serial/radio interoperability. Twenty-family composition, whole-item release/integration and hosted CI remain open under BOOTSTRAP.md. |
| `#608/#649 TCP client constructor alignment` | Existing startup builder/schema and native mutation worker | verified locally | unit, native software | Public/named clients validate and compare all five immutable constructor options through one schema projection. Three native regressions retain pre-fix failures; all five option-only replacements establish fresh connections and old EOF. Actual configured/named rollback and replacement/reconnect preserve signed authenticated tunnel output, MTU, exact bidirectional and unrelated traffic, and joined shutdown. Twenty-three focused cases and full daemon 31 library/646 binary tests pass; independent POST reviews approve. | Bounded constructor/hook cutover. Finite TCP/Backbone lifecycle rows and broader carrier composition remain open; no whole-issue or hardware promotion. |
| `#608/#649 TCP and Backbone software lifecycle composition` | Existing configured startup, native IFAC/HDLC workers, public Apply/named mutation owner | verified locally | native software | Four declared traces compose configured refusal/bind failure, authenticated first traffic, live key changes, client reconnect, old/new accepted children, named TCP failed-bind rollback/reload/detach/attach, changed-key configured restart, sanitized status, joined cleanup and exact unrelated traffic. Actual preferred IPv6 connections and IPv4 fallback pass on the fixed dual-host fixture. Three exact-localhost/alias controls retain genuine pre-fix and review-found failures; numeric and wildcard admission reject tested aliases before queueing. Full daemon 31 library/653 binary tests pass; independent source POST reviews approve. | Qualifies the first two declared software lifecycle rows under BOOTSTRAP.md. Local dual-host IPv6 wire evidence is separate from exact-localhost preparation; a dual-localhost hosts environment is not claimed. Public tunneled-listener rejection is preserved. Other carrier rows and whole-item integration/hosted CI remain open; no physical or whole-issue promotion. |
| `#608 raw IFAC scalar admission and signed presence` | Existing native mutation validator/converter; typed startup scalar contract; SDK v2/typed ZeroMQ | verified locally | unit, native software | Shared alias ordering validates every present non-null credential leaf, including shadowed aliases. Signed size admission preserves negative/default presence, retaining credential requirements and existing crypto flooring/limits. Six controls and real malformed SDK replacement/recovery pass with static errors, unchanged authenticated UDP/unrelated TCP roots, exact traffic and joined cleanup. Genuine pre-fix contract/SDK failures are retained; opaque settings compatibility is explicitly preserved. Full daemon 31 library/660 binary tests and independent source reviews pass. | Raw-input preparation only; UDP family composition is separately qualified below. No generic settings schema, new alias/default, hardware or whole-issue qualification is introduced. |
| `#608/#649 UDP software lifecycle composition` | Existing configured startup, native IFAC/UDP peer routing, public Apply/named mutation owner | verified locally | native software | Two declared traces pass committed-key rotation, real occupied replacement/owned cleanup with unrelated TCP traffic, authenticated rollback/reload/detach/attach, loopback native group egress, signed unicast peer learning, inherited key rotation and peer-isolated replies. Fresh signed announces from the same destinations rebind to children of the current root after changed-key replacement and configured restart. Old hashes cannot dispatch; status and errors exclude credentials. Full daemon 31 library/662 binary tests and independent source POST reviews pass. | Qualifies two more of the twenty declared software family rows under BOOTSTRAP.md, without production behavior changes. Group evidence is egress only; cached PathTable entries follow existing maintenance separately from retired dispatch authority. Other family rows are tracked in TRANSPORT.md; whole-item integration/hosted CI remain open, with no physical or whole-issue promotion. |
| `#608/#649 Pipe software lifecycle composition` | Existing configured startup, native Pipe supervisor/IFAC worker, public Apply/named mutation owner | verified locally | Linux native process software | Two declared traces pass configured missing-executable failure/atomic repair, same-root recovery, default eight-byte IFAC ingress/egress, wrong-key/plaintext rejection, same-process key rotation, child exit/respawn, malformed-command preservation, missing-executable reload rollback, changed-key reload/detach/attach and native MTU 512/1024. PID parent/argv, socket EOF and /proc disappearance establish observed-generation reaping. Unrelated traffic and joined shutdown persist. First native run passes 2/2; full daemon 31 library/664 binary tests and independent source reviews pass. | Qualifies the declared Pipe software row without production changes. Linux-only process evidence; other family rows are tracked in TRANSPORT.md, and whole-item integration/hosted CI remain open. No Windows, physical or whole-issue promotion. |
| `#608/#649 Serial and KISS software lifecycle composition` | Existing configured startup and native Serial/KISS/KISS-TCP IFAC workers | verified locally | Linux native PTY and loopback software | Four traces cover native missing-device/open failures, TCP refusal/same-socket activation, eight-byte default IFAC rejection/authentication, same-root live key rotation and reopen/reconnect, independent KISS initialization bytes and pinned AX.25 UI header, changed-key configured restart, effective MTU 512/1024, unrelated TCP traffic and joined cleanup. Raw PTY observer children have bounded EOF/successful wait; alias removal prevents retries from opening another test's reused slave name. Final native run passes 4/4; full daemon 31 library/668 binary tests and independent source POST reviews pass. | Qualifies three declared Serial/KISS software rows without production changes. AX.25 address validation and physical behavior are not claimed. Other families are tracked in TRANSPORT.md; whole-item integration/hosted CI remain open, with no Windows or whole-issue promotion. |
| `#608/#649 I2P software lifecycle and joined stream teardown` | Existing configured bootstrap, native I2P root/accept/peer owners and shared HDLC stream owner | verified locally | fake-SAM loopback and bounded stream software | Six configured traces cover actual refused SAM setup, malformed private-reply redaction and recovery, actual destination-file persistence, default sixteen-byte IFAC with counted wrong-key/plaintext rejection, live old/new child rotation and isolation, session recreation retaining active children, reconnect/changed-key restart, native MTU and unrelated traffic. Three incoming stalled setup sockets fail pre-fix teardown; owned task sets and cancellation-aware setup close them. Five additional receive/write/flush backpressure regressions fail before cancellation-aware shared handoffs, then pass joined completion, EOF and no false output-success event while pressure remains held. Both source POST reviews approve; affected default/all-feature suites, Clippy and focused gates pass. | Only the declared software traces qualify. Recovered startup persistence/error metadata remains a snapshot; the trace checks the actual file. No prepared-router, public-network, physical-carrier or broad issue completion is inferred; other family rows and whole-item integration/hosted CI remain tracked in TRANSPORT.md. |
| `#608/#649 Auto software lifecycle and receive-owner shutdown` | Existing configured startup/plan hook, native Auto bridge/receive worker, unique shutdown and mutation owner | verified locally | Linux manual-loopback and bounded queue software | Two configured cases pass actual data-bind failure/partial cleanup, default sixteen-byte IFAC, live key and non-IFAC policy inheritance across old/new virtual children, configured-port routing despite ephemeral senders, direct peer isolation, unrelated TCP and changed-identity restart on released ports. Two queue-pressure cases fail before existing watch selection around forwarding/event handoffs, then pass join and exclusive rebind with queues held before manager retirement. Both source POST reviews approve. Default transport1,025 and daemon31/675 tests pass; transport all-feature1,054 and separate daemon all-feature31/676 pass, with twelve existing transport ignores. Clippy and focused gates pass. | Qualifies the eleventh declared software row only. Manual bindings and seeded listener status do not establish OS adoption or multicast ingress. The retained combined-package all-feature command fails sixteen daemon cases from unchanged independent AES mode switches; no baseline run of that combination is claimed. Remaining families and whole-item integration/hosted CI are tracked in TRANSPORT.md. |
| `#608/#649 Meshtastic simulated lifecycle and native queue shutdown` | Existing configured dispatcher/prepared worker, native tunnel, unique mutation/auxiliary owner | verified locally | simulated loopback and bounded native queue software | One configured case covers schema/programmatic unavailable-bearer rejection, safe failed/no-root status, actual multi-chunk Transport admission with native sixteen-byte-default policy/MTU, explicit simulated/redacted status, live same-root key rotation, unrelated TCP and changed-identity/key restart. Two full native queue cases fail before existing-token handoff selections, then pass cancellation/join with exact queues held and inbound ownership closed; three independent bearer IFAC controls also pass. Both Meshtastic source POST reviews approve. Default transport1,027 and daemon31/676 pass. The first all-feature transport run retains one old Auto lifetime failure; unchanged cases then use existing exact-test isolation, and the declared next run passes1,056 with twelve existing ignores. Separate daemon31/677, Clippy and focused gates pass. | Qualifies the twelfth declared software row only. Configured loopback composition and independent bearer authentication remain separate; no external Meshtastic device/RF or full-issue completion. The untraced Auto failure is consistent with previously controlled pre-exec descriptor attribution, not newly PID-attributed. Remaining families and whole-item integration/hosted CI remain in TRANSPORT.md. |
| `#608/#649 Weave software lifecycle and stream retirement` | Existing configured dispatcher, native serial/endpoint owner and unique mutation/control owner | verified locally | Linux owned PTY, loopback and bounded native queue/stream software | Two configured cases cover strict safe missing-device rejection, permissive failure/repair, independently verified signed DISCOVER/CONNECT, default sixteen-byte IFAC negatives/exact ingress and endpoint-addressed egress, existing/new child key/non-IFAC policy, isolated replies, same-root recovery, actual remote-display command bytes and changed-Transport-identity/key/MTU restart with fresh state and joined observer/root/control cleanup. Eight native regressions fail before correcting outgoing inheritance, blocked I/O cancellation and interrupted child ownership; mandatory cleanup reconciles the existing manager tree. Both final source POST reviews approve; focused configured default/all-feature runs pass 2/2 and affected suites, Clippy and focused gates pass. | Qualifies the thirteenth declared software row only. The full default daemon binary precedes a quiet-assertion tightening, covered by the final focused default run. Accepted unused backoff settings remain unchanged; no physical device/RF/public-network or whole-issue promotion. Seven families and whole-item integration/hosted CI remain in TRANSPORT.md. |
| `#608/#649 LoRa/RNode native supervisor and shared KISS retirement` | Existing serial/TCP supervisor, private stream child token, owned probe monitor and native KISS I/O owner | verified locally | native failure, unpressured supervisor and bounded KISS pressure controls | Opening-status and four long-backoff stop reds plus the independent interface-stop failure precede the corrected26/26 native LoRa suite. Existing cancellation now covers both stop inputs and awaits the same stream/monitor. Nine actual Pending KISS pressure cases then fail joins; scoped I/O retirement preserves initial failure's no-cleanup return, ordinary ready shutdown frames and no further bytes after interruption. Final KISS15/15 and both source POST reviews pass. Default transport1,054, transport all-feature1,083 (twelve existing ignores each), default daemon31/678 and affected Clippy/focused gates pass. | Does not qualify the family row. Supervisor controls use an existing sixty-second test startup guard and prove initial I/O, EOF and owner release, not independent protocol conformance or stalled TCP connect. Native KISS pressure proof is separate. A subsequent generic bearer checkpoint passes six new queue/offline/caller-retry cases plus five prior controls after cancellation-aware admission and retained terminal diagnostics; native read ownership/timing remain intact and both source reviews/focused gates pass. At that native checkpoint, configured LoRa/RNode traces remained open and thirteen of twenty software rows were qualified; subsequent family acceptance follows below. |
| `#608/#649 LoRa/RNode software lifecycle composition` | Existing configured state guard/prepared worker, serial/TCP supervisor, generic bearer and mutation/status/control owners | verified locally | Linux owned state/PTYs/loopback and injected software bearers | Two configured traces cover corrupt/uncertain state rejection before root/control, missing device/refusal/unsupported firmware and repair, complete independently observed probe/radio commands and replies, eight-byte IFAC negatives/exact ingress/egress, live same-root key rotation/reconnect, actual safe RNode RPC bytes, unrelated TCP and changed-identity/key/effective-MTU restart. First actual configured run fails 2/2 because retained status pins retired command admission; final supervisor exit closes the existing receiver once. Final focused default 2/2, both source reviews and affected gates pass; default transport 1,060 and all-feature 1,089 retain twelve ignores, daemon default 31/680 and final separate all-feature 31/681 pass. | Qualifies the fourteenth declared software row. The zero-test initial filter is only a collection diagnostic. Full default daemon precedes fixture-only tightening covered by final focused default; no physical/Bluetooth/RF/public-network or whole-issue promotion. Six families and whole-item integration/hosted CI remain in TRANSPORT.md. |

Preview.26 persistence follow-up (#663/#657/#678): dirty route snapshots use a
300-second configurable minimum interval; 30-second cache collection never
flushes snapshots. Validated canonical restore files seed unchanged fingerprints.
Focused local timer/restore regressions support this increment; production
memory, polling and long-duration acceptance remain open.

Preview.26 control follow-up: `/readyz` returns 503 until every configured ZMQ
listener has bound, and clears on loop exit. Durable capability reads use a
startup/enable cache. Replay-safe broker RPC commands return a typed timeout
after 2.5 seconds while queued work retains its commit semantics. Eight legal
maximum control request/reply pairs and 32 bounded rejection replies have
reserved admission capacity; power-of-two drop warnings bound log volume.
Larger configured poll batches preclude a fixed 1 MiB reply reservation.
Local readiness/deadline regressions passed; production p99 and pressure
acceptance remain pending.

Preview.26 WAL follow-up runs scheduled PASSIVE/TRUNCATE on a dedicated
maintenance connection outside the traffic writer mutex. Emergency write-path
checkpoint attempts are limited to the shared maintenance interval, so recovery
from reader-pinned physical backpressure can wait until that next pass.
`storage.wal.last_checkpoint` exposes SQLite busy/log/checkpointed frames.
Regressions retain physical budget and custody/ACK guarantees and demonstrate
checkpoint progress while both traffic connection mutexes are held.
Production reader attribution and resource acceptance remain open.

Preview.26 evidence: paired static-musl ingress reduced full saves 210→1 and
verifications 2→0; control stress p99 was 1.087 ms during 41 saves / 23 WAL
attempts. Retention memory/read/wait and production acceptance remain open;
no parity row or issue is promoted to complete from these short runs. The
conditional allocator/paging increment is deferred pending attribution.

## Issue 663 persistence allocation follow-up (2026-11-07)

The subsequent exact-output increment reuses one checked writer for sizing and
emission without changing Python snapshot bytes or persistence ordering. Seven
codec regressions pass; an isolated native-export probe reduces remaining peak
scratch 54.48 MB to 43.01 MB at a debug-time cost. This is not resident-memory
acceptance: c37's constrained regular stage added four high events, and the
exact-build recovery and hours-long resource lanes remain open. See
[exact-output evidence](../performance/path-snapshot-exact-output-663.md).

Path/tunnel checkpoints now encode borrowed metadata directly into the existing
MessagePack output buffers, retaining the exact Python representation and
reference-aware cleanup contract. Byte-oracle tests cover numeric/binary tags,
random-blob policies and nested tunnel ordering; isolated 100k-entry allocation
probes remove the old full-table value-tree amplification. Full metadata
checkpoints remain proportional to retained state, and production memory
acceptance is not promoted. See
[the allocation evidence](../performance/path-snapshot-allocation-663.md).

Daemon shutdown now preserves that checkpoint before configured interface
retirement and prevents delayed background saves from replacing it afterward.
A real signed-UDP process regression verifies the saved Python representation,
cached announce and same-interface route restoration after SIGINT, including
without ZeroMQ. This preserves the snapshot-capture boundary and does not claim
capture of subsequent native arrivals or new file atomicity. See
[the shutdown regression evidence](../performance/path-shutdown-checkpoint-663.md).

The #663 detached-tunnel identity lifetime correction includes tunnel paths in
destination-cache references until their existing expiry. A signed-cache restore
regression covers two tunnel references and release after the last expires. A
focused real TCP/service restart comparison fails on the old source-map pruning
and passes with exact persisted public keys and fresh verified bidirectional
messages, without scoped reannouncement. This is local debug-binary evidence;
full retained-state resource acceptance remains open. See
[the authentication regression](../performance/tunnel-identity-cleanup-663.md).

## Outgoing Link packet-signal isolation (#750)

Data ingress checks the outgoing Link ID before updating its packet-signal reading,
matching outbound proof selection. A native `handle_data` regression alternates
valid encrypted packets between two established outgoing Links and verifies exact
plaintext/event signals plus unchanged RSSI, SNR and quality on the other Link in
both directions. Interface/crypto policy is unchanged; this does not establish
physical RNode acceptance or promote a carrier parity row.
## Issue 663 checkpoint capacity follow-up (2026-11-08)

Path checkpoints reserve owned vectors from actual interface/cache-eligible active
rows and every retained tunnel reference under the existing guards. The public
stateful exporter, exact snapshot bytes/order, detached/mixed tunnel references,
shared packets, publication, cleanup and shutdown remain unchanged. Controlled
100k/sparse/mixed tests show lower requested allocation with an explicit extra-walk
CPU trade-off; they do not promote a Python parity row or establish daemon resource
acceptance. See [the source-level evidence](../performance/checkpoint-snapshot-capacity-663.md).

The checkpoint reference-set follow-up also releases temporary membership scratch
before asynchronous file processing and reuses successful fingerprint-map keys for
cleanup. Construction allocation and cleanup/error gates remain unchanged. Its
[synthetic lifetime evidence](../performance/checkpoint-reference-set-lifetime-663.md)
is separate from the earlier capture-capacity result and cannot be added into a
combined peak/RSS or resource-acceptance claim.
