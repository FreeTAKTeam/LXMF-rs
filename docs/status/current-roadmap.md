# Current Roadmap Status

<!-- release:status:start -->
<!-- Generated from docs/releases/release-record.toml by tools/scripts/release_docs.py; edit the record, not this section. -->
The latest release is Fabric v0.23.0, published 2026-12-29; all 22 public packages are published on crates.io at `0.23.0`. It requires Rust 1.89 or newer. It accepts RPP requests from a clock that is up to 60 seconds ahead and reports a refused download as refused, without claiming full parity with RNS 1.6.2 or LXMF 1.3.2. See the [v0.23.0 release notes](../release-notes-v0.23.0.md) and the [release page](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.23.0) for downloads and qualification limits.

`main` carries changes merged after v0.23.0; they are unreleased until the next version. Source builds of `main` require Rust 1.89 or newer; use the `v0.23.0` tag to reproduce published artifacts.

The canonical release reference remains Python Reticulum 1.5.2 at `ea98db4f53dcf0defc0e71a16e60d28b1229c4e6`, with Python LXMF 0.9.6 at `727830cefda83d9c6e3982b48675425f3f988f9c`. `main` also runs against Python Reticulum 1.6.2 at `88bbf939a8e2a3b61f2504d011cfd685c9de290c` and Python LXMF 1.3.2 at `15ca16fc37e7992cbc6c18cc936479befebad91c` for stamp and tunnel-synthesis cases (#818); this does not claim full parity with those versions.
<!-- release:status:end -->

The 2026-12-28 Fabric v0.22.0 release sends a refused message again on the next
Link and sets the default stamp cost of a `reticulumd` propagation node to 0;
see the [v0.22.0 release notes](../release-notes-v0.22.0.md).

The 2026-12-26 Fabric v0.21.0 release fixes a security problem on closed Links
and makes relays find destinations faster; see the
[v0.21.0 release notes](../release-notes-v0.21.0.md).

The 2026-12-23 Fabric v0.20.0 release adds the network stamps of RNS 1.6.2 and
the stamp and cost rules of LXMF 1.3.2; see the
[v0.20.0 release notes](../release-notes-v0.20.0.md).

The 2026-12-21 Fabric v0.19.0 release adds RNS 1.6.1 network stamps (#768 WP1);
see the [v0.19.0 release notes](../release-notes-v0.19.0.md).

The 2026-12-17 Fabric v0.18.0 release aligns packages on `0.18.0`; see the
[v0.18.0 release notes](../release-notes-v0.18.0.md).

The 2026-11-22 Fabric v0.17.0 release aligns the daemon, SDK and public
packages on `0.17.0` and is the first release under the Fabric project name
(formerly LXMF-rs; repository and crate names are unchanged). It adds the
`rpp-core` RPP 0.3 RC1 engine and ShareNode, `rdo-core` owner binding v1 and
the ZeroMQ fair-queue livelock fix; release assets use the `fabric_` prefix.
See the [v0.17.0 release notes](../release-notes-v0.17.0.md). It does not
promote any parity row.

The 2026-11-06 full release preparation aligns the daemon, SDK and 22 public
packages on `0.16.1`, adding the shared `r3akt-event-broker` package while
preserving legacy RPC/SDK broker imports. The release train includes the Linux
candidate changes and the subsequent MeshChat host/origin policy, admitted
delivery proofs, shared-client proof returns, rejected IFAC startup records,
propagation quota indexes and BLE startup diagnostics. See the
[v0.16.1 release notes](../release-notes-v0.16.1.md) for the full platform
inventory and upgrade requirements. Exact-source release validation and
publication remain to be recorded; preparing this train does not promote any
parity row or close the operational and external-client acceptance work below.

Current main/source builds use the patched bundled SQLite dependency and require
Rust 1.89. Independent Bluetooth/Rust 1.85 and named historical Rust 1.88 or
SQLite 3.53.2 evidence remain unchanged. New-engine storage/retention/broker
validation is separate; see the
[security migration note](../migrations/sqlite-3-54-security.md).

The [#746 local LinkRequest MTU increment](https://github.com/FreeTAKTeam/LXMF-rs/pull/746)
caps signalled MTU at the receiving interface's MTU before constructing and
proving a local Link. AutoInterface host channels now register the reference's
1196-byte MTU, which their virtual peers inherit. Two native regressions cover
262144-to-500 clamping and preservation of a supported 1196-byte request.
The PR author reports that a Pixel 8 Rust host and a Python RNS 1.5.4 Mac mini
on the same Wi-Fi delivered a 1327-byte page after this correction, replacing
the previous Resource-advertisement decode failure. This live result is
author-reported evidence from the PR description, not an independently repeated
test in this documentation change. Other platform/carrier combinations, larger
Resources, reconnects and sustained operation remain separate acceptance work.

The #608 rejected-startup RPC view now retains credential-only IFAC interfaces
and I2P-local credential aliases when a carrier field prevents configuration
parsing. Negative IFAC sizes retain the pinned carrier-default semantics in
error classification. The daemon regression checks a sanitized failed row
exactly once for all five configurations; broad startup/error, carrier-family,
and physical acceptance remain open.

The #719 receive-side proof policy defers opportunistic LXMF proofs until
existing delivery admission and durable storage succeed. Default, imported and
restored delivery identities opt in; ordinary Reticulum destinations retain their
proof policy. Accepted duplicates can regenerate the original wire-hash proof
without another inbound delivery. A transport proof confirms receipt, separately
from signature metadata, durable broker ACKs and application responses. Local
regressions cover blocked commit, broker contention rejection, exact retry, reconnect and
reopened storage. The service-identity wire regression also exercises actual
imported, created and restored destinations through the production intake worker:
malformed packets remain unproved, retries retain one message per service, and
each proof validates only against the addressed service key, with the original
encrypted packet hash and correct stored destination. Identity restoration uses
a fresh in-memory message store; durable-message reopening is covered separately.
Pinned RNS 1.5.2 / LXMF 0.9.6 senders reach native `DELIVERED`
for opportunistic packets, direct packets and a 16 KB direct Resource.
The [2026-11-07 software evidence](../interop/issue-719-delivery-proofs.json)
records the exact references, message IDs and validated packet/Resource proofs.
Columba/Pixel and Ratspeak/Windows acceptance and the original unlocalized direct
report remain open; this increment does not establish those live outcomes.

The #663 global peer-entry quota selection now uses shared order-covering partial
indexes instead of sorting retained history for small excesses. Local actual-SQL
regressions preserve exact quota ordering and database reopening; production
resource/delivery acceptance remains open. See the
[migration and costs](../migrations/propagation-global-quota-order-indexes.md).

Payload eviction and recipient haves also use a shared partial transient-ID
index to remove pending peer marks without scanning unrelated pending history
for every payload. The actual deletion regression reduces 500,177 to 181 SQLite
VM steps with 100,000 unrelated marks; rollback, state transitions, daemon budget
triggers and reopening retain existing semantics. See the
[migration and evidence](../migrations/propagation-payload-purge-index.md).
This local query improvement does not close #663 production resource acceptance.

The #608 I2P startup path now preserves nonempty legacy IFAC aliases literally,
including whitespace, and falls back to them when canonical credentials are
empty. A configured fake-SAM regression checks plaintext rejection before first
authenticated ingress and exact authenticated egress. Verify also selects the
existing pinned-Python TCP lifecycle and KISS PTY IFAC tests explicitly. This
closes the alias/CI gap only; six software carrier-family lifecycle rows and
whole-issue acceptance remain open in the transport execution contract.

The durable ZeroMQ announce projection now supports bounded latest-per-peer
keyset sweeps. Repeated announces from busy peers cannot evict quiet peers from
the consumer view; completed sweeps reconcile intervening updates and replay
safely after restart. The legacy latest-32 history response remains available.
Storage regressions cover bursts, timestamp ties, retention, reopening, and
oversized records; this is state reconciliation, not delivery of every historical
announce event. External-client delivery remains a separate acceptance check.

Last reassessed: 2026-10-18
MeshChat POC evidence added: 2026-09-27
MeshChat saved interface controls added: 2026-10-15

This file is the repository-level source of truth for parity posture, release
confidence, and execution order. Detailed row-level status lives in:

- `docs/status/reticulum-parity-matrix.md`
- `docs/status/lxmf-parity-matrix.md`
- `docs/status/software-parity-ledger.md`

The software parity ledger maps software/protocol/runtime parity rows into
implementation-ready work packets and explicitly defers hardware/HIL and
external-client evidence.

Historical plans and issue lists explain how work was approached; they do not
override these status files.

The approved [open-issue execution plan](../goals/open-issues-2026-10/PLAN.md)
tracks six ordered PRs for acceptance reconciliation, automatic CI/protection,
LXMF 1.2.0, residual transport/RNS 1.5.5 behavior, maintenance fixes and
utility/rngit software completion. Its [dated acceptance map](../goals/open-issues-2026-10/ACCEPTANCE.md)
distinguishes existing implementation, missing behavior and missing evidence.
Recording this plan does not promote a parity row or complete an issue.

Item 3's four approved software slices are locally qualified. Implementation
covers serialized payload limits, truthful implementation/version metadata,
isolated notification failures and peer
stamp-floor arithmetic. Shared timing policy and retained Opportunistic retries
consume exact target fixtures, including 66 snapshots. Preparation, coalesced path
requests and targeted announce wakeups retain admission across waits.

The production scheduler now also uses one retained Link/Resource owner. Native
activation governs Pending Links; exact packet/Resource context survives retries;
the sole receipt worker commits terminal delivery or typed propagation custody.
The displaced 20-second sender, detached monitors, separate discovery loop and
outbound broadcast receipt publisher are removed. Five real peer cases prove
exact Direct/oversized Opportunistic/propagated packet/Resource bytes and native
proof while admission survives blocked SQLite commitment. Coordinated shutdown
also interrupts another blocked native handler and preserves unresolved correlation
until transport shutdown.

Local all-feature transport and daemon binary suites pass. The 47 controlled
Python Link/Resource scenarios (263 snapshots) now pass the production-owner row adapter;
the public SDK/ZeroMQ recovery qualification passes two real failed sends,
external callback error/panic and subsequent signed native delivery with coherent
status/replay and persisted terminal outcomes. Clean candidate `5a0a30f5` passes
both complete 30-case compatibility matrices: 23 live Python/Rust cases and seven
local transport-policy cases at each immutable LXMF pin, without skips or ignores.
Direct, Opportunistic and propagated traffic passes in both directions; the target
propagation announces exchange honest `lxmd`/`1.2.0` and `reticulumd`/`0.14.0`
metadata. The 16 KB Resource lane explicitly uses a 1 MB Python receiving policy;
upstream's new 1 KB default remains a documented difference.

The scoped increment merged in [PR #673](https://github.com/FreeTAKTeam/LXMF-rs/pull/673)
at `9c27747753488ed950c52a2c7717ddec14478786`, after independent review and
verification of final head `609edf12`: 20 successful hosted checks and one
deliberately inapplicable publication skip. Hosted baseline compatibility passed
30/30 and PR HIL passed 23/23 on first attempts. The independent peer gate passed
with its existing explicit divergences (79 pass, three peer failures and two
dependency-blocked cases), not an 84-case pass. Workspace tests and all-feature Clippy pass. The
release-check reaches the pre-existing published ZeroMQ/UUID dependency conflict;
it does not pass and no release readiness is claimed. The
[accumulated delta ledger](lxmf-1.2.0-delta.md) preserves the default-size,
persistence and autonomous-peer gaps. Atomic per-message file export and the
inbound source-identity blackhole drop are now implemented locally with focused
Rust tests; no Python interop is claimed for them. See the
[LXMF target-work boundary](lxmf-parity-matrix.md#lxmf-120-software-qualification-issue-648).

Item 4 checkpoint stabilization on 2026-10-23 also corrects generated Type 1
path requests: the requester identity stays in the payload, and the transport
header field is absent, matching pinned Python behavior. The eight production
transport-policy tests and all 98 targets in the broad CI integration selection
pass locally. This does not complete the remaining interface families or claim
whole-item release acceptance.

Item 4 is in progress on that merge. Its first IFAC slice resolves raw SDK
credential aliases consistently, publishes shared policy fallibly, and installs
hot-apply policy before starting workers. The existing mutation worker now owns
committed interface records; native SDK/RPC calls explicitly acknowledge queued
work, while actual status and completion events come from the worker. Focused
wire, rollback, ordering and record-retention regressions pass. Configured bootstrap
roots now use the prepared policy path, retaining carrier defaults and control
handles. Shared attachments commit transport mode before worker activation, and
automatic TCP/Unix shared clients retain their plaintext contract while explicit
Local configuration enforces IFAC. First-wire, cancellation, key-rotation and new
accepted-client regressions pass locally. Duplicate membership now uses independent
current/previous generations with bounded maintenance and owner-only persistence.
Ordinary queue admission commits filtering/enqueue/remembering together; full
queues preserve proof state. A frozen 21-context differential qualifies the filter
predicate. Native Link routing now binds pending proofs to the request generation,
preserves retry binding, applies one valid-proof-authorized hop rebalance, and
remembers local matching-hop proofs before validation. Transit LRPROOF replay
avoids originating hash remembering; ordinary Link and KeepAlive routing share
validated interface/hop checks. Actual queue changes and retained late-receipt
regressions pass. A pinned Python Resource round trip also passes. Native
request receipts now retain packet/Resource outcomes through one Link-owned book,
with exact generation/registration binding, response admission, timeout phases
and cancellation. ResourceManager validates a response receiver before binding
its hashes; request cleanup cannot remove ordinary or other-request transfers.
Native lifecycle retirement/shutdown settles retained observers before removing
their owner, and utility clients can abandon optional cancellation/close I/O
after native cleanup commits. See the bounded
[request contract](../goals/open-issues-2026-10/REQUESTS.md) for evidence and limits.
The common InterfaceManager setters now propagate mode, outgoing, gravity and
announce pacing through registered descendants. Native dispatch, queued release
and exact signed-announce tie-breaking qualify the live consumers while preserving
IFAC choices, unrelated trees and committed queue/path state.
Discovery preparation now parses all startup configuration views from one file
snapshot while preserving independent fallbacks and exhaustive public structs.
The pure planner reserves collision suffixes, excludes unsafe endpoint classes,
and accepts the explicit qualification override through an additive initial
planning method. A controlled exact-1.5.5 comparison covers 78 qualification
cases, nine endpoints and sequential names, including large version components.
The existing mutation worker now consumes that policy for prepared native
admission, persisted live observations and five-second refill/monitoring.
Native packet provenance, blackholes, contention-safe downtime, session detach
suppression, key collisions, whole-tree stop and retained status refresh pass
bounded regressions. Trusted bootstrap recovery covers four managed kinds plus
private Backbone clients; broader family recipes remain open. A local daemon
process connects to a test-owned socket. The three exact-target Python process
cases now pass: Rust default accepts Python, Python default rejects honest Rust
with free slots and a working control, and Python override accepts Rust. Positive
traces assert exact signed LXMF content on the selected native Backbone route and
separate sender receipts. The honest Rust publisher identifies as LXMF-rs.
The deeper recovery matrix also passes all 24 Direct packet/Resource deliveries
across three fresh three-relay topologies before and after middle replacement.
Endpoint/edge processes and native Link caches persist; fresh edge routes bind
to the replacement identity, and exact signed recipient bytes and independent
sender receipts qualify each cell. The shared per-recipe dispatcher now transfers
actual configured roots and unique effects into the existing mutation owner.
Private occurrence bindings preserve duplicate/unnamed roots; one publication tick
replaces detached refresh loops, controls retire with their native receivers, and
cancelled shutdown awaits retain the original worker join. Tree retirement fences
late children and still removes virtual routes after manager cleanup. Native
controls and 31 library/642 binary daemon tests pass locally. Auto lifetime tests
retain their immediate exclusive-bind checks in isolated processes after a traced
Pipe fork/exec interference control. Per-recipe helpers now receive only their
existing preflight flag, and selected listeners share one startup constructor
while retaining their separate strict policy. The same worker now retains narrow
startup context and joins reconnect completion. Trusted restoration preserves
original recipe identity, current publication slots, common/degraded status and
first control visibility. Native KISS authentication/reorder, TCP endpoint
replacement/continuity and failed listener retry controls pass. Public/named TCP
clients now reuse schema-validated startup options and preserve initial/reconnect
tunnel hooks through replacement and failed-reload rollback. Five option-only
native replacements and signed/authenticated rollback/reconnect traffic pass;
full daemon validation passes 31 library/646 binary tests. Four subsequent
TCP/Backbone native lifecycle traces qualify the first two declared software
family rows: connection failure/reconnect, existing/new child key rotation,
named TCP rollback/reload/detach/attach, changed-key configured restart and exact
unrelated traffic. Listener preference forwarding, native IPv4 fallback and
tested numeric/wildcard bind collisions are covered; local IPv6 wire evidence
uses a dual-loopback hostname with separate exact-`localhost` preparation controls.
Both independent source reviews approve, and final daemon validation passes
31 library/653 binary tests. Raw IFAC admission now rejects malformed object
credentials/sizes before queueing and preserves signed negative-size presence
as typed startup does. Shared alias lists retain precedence, null/empty fallback
and whitespace; opaque settings metadata stays compatible. A real SDK/ZeroMQ
rejection/recovery trace preserves authenticated UDP, unrelated TCP and joined
cleanup. Six focused controls and 31 library/660 binary daemon tests pass with
independent source POST approval. Two subsequent UDP native traces qualify the
unicast/multicast software lifecycle rows: committed-key rollback after a real
bind failure, unrelated traffic during owned cleanup, named reload/detach/attach,
loopback multicast group egress, signed unicast peer learning, key rotation,
peer-isolated direct replies and same-destination route rebinding across changed-key
replacement/restart. Cached paths remain subject to existing maintenance; retired
hashes lose dispatch authority. No production behavior changes are needed.
Both independent source reviews approve; 31 library/662 binary daemon tests and
focused gates pass. Two Linux Pipe process traces then cover configured missing
executable failure/repair, independent default-tag authentication, same-process
key rotation, exit/respawn, named failed-reload rollback, detach/attach and native
MTU. Direct-child identity, socket EOF and /proc disappearance prove reaping;
unrelated traffic and owned shutdown persist. Both source reviews and focused
gates pass with 31 library/664 binary daemon tests, without production changes.
Four Linux Serial/KISS cases then cover real device-open/refused-connect failures,
same-root key rotation and reopen/reconnect, exact independent initialization/UI
framing, changed-key configured restart, native MTU and unrelated traffic. Raw
PTY helpers are explicitly reaped; removing owned aliases prevents retries from
opening another test's reused slave name.
Both source reviews and focused gates pass with 31 library/668 binary daemon tests,
without production changes. Six configured fake-SAM I2P cases now cover refused
setup, private-reply redaction/recovery, actual key persistence, default IFAC,
old/new child rotation and isolation, session recreation, reconnect/restart and
native MTU. Three pre-fix incoming setup sockets outlived joined root shutdown;
root/accept task ownership and cancellation-aware setup now close them. Five
additional shared HDLC regressions first fail under receive/write/flush pressure,
then pass joined shutdown and peer EOF while pressure remains held. Cancellation
retires partial frames without output-success events. Both source POST reviews
approve; default and all-feature transport/daemon suites, Clippy and focused
source gates pass. Recovered persistence metadata remains a bootstrap snapshot;
the trace verifies the actual file. Two configured Linux Auto traces then prove
native bind-failure/partial cleanup, default IFAC, existing/new virtual-child key
and non-IFAC policy inheritance, configured-port peer isolation, unrelated TCP
and changed-identity restart. Two native pressure regressions fail before the
existing receive owner observes shutdown during forwarding/event sends, then
pass joined completion and exclusive socket rebind with queues still held.
Both source POST roles and ordinary affected-package gates pass. Manual bindings
do not establish OS adoption or multicast ingress. A separately retained combined
package all-feature run exposes unchanged independent cipher-feature wiring:
transport AES-128 with core AES-256 fails sixteen daemon cases; the standalone
daemon all-feature command passes those cases. See the execution record for exact
command scopes. A configured Meshtastic simulation trace now composes schema
and startup-guard failure, actual multi-chunk admission, explicit simulated
status, same-root rotation, unrelated TCP and joined changed-identity/key
restart. Two native queue-pressure cases fail before existing-token selection
around blocked handoffs, then pass with exact held queues and closed input
ownership. Independent bearer IFAC evidence stays separate from configured
loopback composition. An old Auto immediate-bind failure is retained as
untraced/consistent with prior controlled descriptor inheritance; its unchanged
lifetime bodies now reuse exact-case isolation. The declared next all-feature
transport run passes 1,056 tests (twelve existing ignores), separate daemon
validation passes 31/677, and affected Clippy/focused gates pass.
A configured Weave PTY trace now verifies signed discovery/CONNECT, native
sixteen-byte IFAC rejection/authentication, old/new child policy and isolated
endpoint replies, same-root recovery, actual remote-display wire commands and
changed-identity/key/MTU restart with joined native/control/observer cleanup.
Eight native regressions fail before correcting inherited outgoing policy,
blocked I/O cancellation and interrupted child ownership, then pass; mandatory
cleanup uses the existing manager tree outside cancellable I/O. Both final
source reviews approve, final configured default/all-feature cases pass 2/2,
and affected suites/Clippy/focused gates pass. The full default daemon run
precedes a quiet-observer tightening covered by the final focused run; exact
scopes and retained failures remain in the execution record.
LoRa/RNode's next bounded supervisor increment now publishes contextual native
opening errors and observes independent global/interface stop inputs through
connect/retry and the existing stream/probe owner. Failure/stop regressions and
the final 26-case native suite pass with independent source review and focused
gates. Those supervisor active-stream controls are unpressured. Separately, nine
native shared-KISS pressure cases fail before scoped I/O cancellation, then pass
alongside exact ready-shutdown and initial-error/no-cleanup controls (15 total).
Initial failure and interrupted I/O append no shutdown bytes; ordinary ready
cleanup remains intact. Independent source reviews and affected gates pass;
default transport passes 1,054, transport all-feature 1,083 (twelve existing
ignores each) and default daemon 31/678. A subsequent generic bearer checkpoint
reuses cancellation for receive admission, publishes final offline state and
retains cleanup errors beside the original failure. Six new cases for the two
existing bearer kinds and five prior controls pass with independent source
review and focused gates, while native read ownership and timing remain intact.
Two configured LoRa/RNode serial/TCP traces now cover owned state/device/refusal/
firmware failure and repair, complete probe/radio echoes, exact IFAC traffic,
live rotation/reconnect, actual management bytes and changed-identity/key/MTU
restart with unrelated traffic. They expose retired command admission surviving
a retained status handle; final supervisor exit now closes that existing receiver.
Both final source reviews and affected gates pass. Default transport 1,060 and
transport all-feature 1,089 retain twelve existing ignores; default daemon 31/680
precedes fixture-only write-bound/probe-assertion tightening, covered by final
focused default 2/2. Separate final all-feature daemon 31/681 passes.
Fourteen of twenty declared software family rows are locally qualified. Remaining
carrier lifecycle composition and whole-item integration/hosted work remain open in the
[execution contract](../goals/open-issues-2026-10/TRANSPORT.md).

## Propagation `/get` responses above the Link MDU (2026-11-01)

The high-load daemon preflight showed Rust accepting all 600 messages but a
Python receiver retrieving only 3. The daemon's propagation/control responses
bypassed `Transport::send_response` and sent any envelope up to 256 KiB as one
packet; Python drops frames above the negotiated Link MTU, so every list or
message batch over about 16 KiB on TCP (or about 431 bytes on legacy-MTU links)
was lost and the receiver timed out. These responses now follow the pinned
`RNS/Link.py::handle_request` packet/Resource rule. The control and resource
event workers also no longer exit or drop silently on broadcast lag. A local
Python RNS 1.5.7 / LXMF 1.2.1 sync of 600 stored messages went from 0 to 600
delivered; the guest high-load profile still needs a fresh run.

## RCH resource regressions: issues 663, 657 and 655

The [#780 increment](https://github.com/FreeTAKTeam/LXMF-rs/issues/780) keeps
a cached announce on disk once a path-table save has written it to
`cache/announces`; the announce table then holds only the packet hash, as Python
`Transport.cache`/`get_cached_packet` does. An announce still waiting for its
first save, and every announce queued for retransmission, keeps its packet in
memory, so nothing is released before it is on disk. Restore no longer reloads
packets into memory. Path responses and `Transport::cached_announce` read
back the file named by the live path row's packet hash, as Python does, outside
the handler lock; path responses load on the next retransmit tick, at most 32
files per tick, and are unpacked without re-verifying the signature. Cleanup is
unchanged: it keeps the files that current path and tunnel rows name, which are
the files these reads use. The test-only
allocator probe `issue_780_cached_announce_heap_per_destination` (100,000
destinations, 180-byte announce payload) measures 499 bytes of heap per cached
destination on `9c62b1805` (probe added, code unchanged), 455 bytes after the
change before a save and 107 bytes after it.
`reticulumd` now accepts `[reticulum] announce_cache_capacity = <n>` (default
100,000; 0 is rejected because the transport treats 0 as unbounded) to bound
the cached-announce count. The 2026-12-15 follow-up adds
`restart_restores_every_route_unchanged_from_disk_only_announces` (every path
row, relayed hops and interface hash restored exactly, announces still
disk-only) and the ignored pinned-Python process test
`pinned_python_path_request_receives_announce_cached_only_on_disk` (Reticulum
`99de23c`): a restarted transport-enabled `reticulumd` answers a fresh Python
node's path request from the on-disk announce; removing the file makes the
request go unanswered. The Verify `interfaces` suite runs it against the pinned
checkout. The repeated 30-minute live client measurement and production
acceptance are still not measured.

The 2026-12-15 #709 heap increment bounds the remaining live-heap holders named
by the production heap profile without changing Python-visible semantics.
Per-interface announce queues release drained capacity (shrink to
`max(2*len, 32)` once under a quarter full; previously a queue kept its peak
buffer of up to 4,096 slots). The duplicate filter keeps the Python 1,000,000
hash budget but recycles the cleared generation table on rotation and reserves
on hashlist restore, removing the ~17 MB rehash spike (estimated peak ~86.5 MB
to ~69.2 MB). `providers.transport_tables` now publishes estimated bytes for
both duplicate-filter generations, the announce cache, the path table,
`single_out_destinations` and the summed announce queues, so the 4-hourly
collector can attribute growth by owner. Three uptime leaks are closed:
outbound backchannel local sources are released with their link, peer link
state missed by a lagged control worker is pruned against live links, and
expired propagation peer throttles are released as Python
`LXMRouter.clean_throttled_peers` does. These are small (tens of KB/h at most)
and do not by themselves explain the ~3.7 MiB/h production growth; the new byte
estimates are the evidence needed to close that attribution. Durable SDK
domain state (`sdk_telemetry_points`, `sdk_remote_commands`) grows per call
with no cap and remains an open candidate.

The 2026-11-07 persistence allocation follow-up removes full-table MessagePack
value trees and duplicate path metadata vectors during checkpoint saves while
retaining shared packet references and existing publication/cleanup rules.
Fresh-process 100k-entry probes preserve exact bytes and reduce peak codec
scratch from 75.8 MB to 25.2 MB (paths), and 93.2 MB to 21.0 MB (tunnels).
See [allocation evidence and limits](../performance/path-snapshot-allocation-663.md);
constrained daemon acceptance remains a separate gate.

The 2026-11-17 #717/#663 increment makes announce retention visit only
unprotected history (trigger-maintained hint plus partial index), skips sweeps
when nothing changed, and backs the idle timer off to 30 seconds. Payload quota
reads a trigger-maintained byte total instead of summing the table on every
page. See [announce retention](../performance/announce-history-retention-717.md)
and [the 663 record](../performance/rch-resource-fixes-663.md); the production
resource gate remains open.

The 2026-11-07 #663 increment streams peer-status unhandled IDs through the
existing folded covering index. Fusing state aggregation with ID ordering removes
the previous temporary result sort; mixed-case completed-state precedence,
unknown-state fallback and orphan exclusion survive reopening. Fixed
`storage.propagation_queries.unhandled_ids` counters expose query time, VM steps,
sorts, full scans and automatic-index rows without retaining SQL parameters.
See [the focused query evidence](../performance/unhandled-peer-ids-663.md);
production cgroup and fresh-delivery acceptance remain separate.
The resource harness also exposed an SDK callback address-family mismatch:
IPv4-to-`localhost` normalization is now restricted to its original Windows
workaround, preserving explicit IPv4 endpoints on Linux. Public-constructor
negotiation and callback polling are covered by a real daemon-loop regression;
see [the endpoint correction](../performance/zmq-literal-loopback-663.md).

The current increment bounds propagation-refill writer transactions, uses
indexed inventory and pending-only lookups, and avoids reopening unchanged
announce-cache files on each path save. Existing SDK cancellation, timeout-stage
diagnostics, bounded dispatch, custody and replay protections remain in force.
Durable-broker-only daemon startup also creates the identity-capable Reticulum
transport needed by SDK identity import without adding a network interface or
Reticulum listener; a focused bootstrap regression verifies a non-empty
delivery destination and an empty interface inventory.
Complementary RCH issue 276 changes retain worker connections and index
unfinished work independently. Local regression and qualification evidence,
including remaining production memory/swap and delivery acceptance, is in
[the resource regression record](../performance/rch-resource-fixes-663.md).
This does not change the Python reference pin or certify a production plateau.

Issue 663 was reopened on 2026-10-23 because production still shows rising
`memory.events high`, doubled anonymous memory and intermittent poll errors
after that increment. The follow-through runs from the
[acceptance execution plan](../goals/issue-663-resource-acceptance/PLAN.md),
one PR per item, with progress in its
[progress record](../goals/issue-663-resource-acceptance/PROGRESS.md). Preview.26 regression work follows the
[ordered regression plan](../goals/preview26-regression-663-657-678/PLAN.md) and
[regression progress](../goals/preview26-regression-663-657-678/PROGRESS.md).
Remaining P0 closure for #663, #608, #609 and #625 (evaluated 2026-10-28 at
`45b5f565`) is ordered in the
[P0 closure plan](../goals/p0-2026-10-28-663-608-609-625/PLAN.md) with its
[progress record](../goals/p0-2026-10-28-663-608-609-625/PROGRESS.md). The
first item adds a production-shaped fixture, an RCH-shaped poller and a
cgroup-constrained sampler (`cargo xtask resource-soak-663`); its ten-minute
baseline is recorded in the resource regression record and is a harness smoke
check, not acceptance. The second item adds refill, WAL, cgroup memory and
announce-persistence counters to the daemon metrics snapshot. The third item
bounds the refill scan, yields the SQLite writer to broker commands and moves
WAL truncation to a daemon timer.

The #609 outbound replay fix now keeps duplicate membership only when a carrier
accepts the frame or paced announce, while retaining destination-bound proof
context before handoff. Rejected ordinary, recursive and prepared sends remain
eligible for their first ingress copy. Verify now names the frozen 21-context,
packet-class, Plain/Group, ordinary Proof and generation tests; the rotation
differential exercises native maintenance at its real size threshold. Daemon
restart coverage includes Data and LinkRequest as well as Proof. These bounded
software checks leave the wider shared-instance/routing matrix open.

A focused #609 follow-up restores ordinary Single Data and destination-proof
return across local-client boundaries with transport disabled. Native roundtrip
cases preserve ordinary-transit rejection, exact routes and one-shot proof
return. Only accepted Data dispatch grants return authority, bound to the expected
proof ingress; cache expiry removes pending metadata. A frozen Python source-block
regression independently checks Data/proof gates and mode-before-pop behavior.
These checks do not close the broader #609 routing/shared-instance matrix.

The 2026-10-28 #663 closure increment prunes remote recipient and daemon peer
identity caches after route expiry while preserving pending SINGLE receipts,
local destinations and live links. It bounds retained random-blob capacity and
encodes the duplicate hashlist without a second hash snapshot. New occupancy
and removed-entry counters use the existing metrics provider; live fingerprint
occupancy is read from the persistence owner without blocking, and the existing
last-save fingerprint gauge remains available. Focused
regressions and the transport suite pass; production acceptance stays open.

The #663 readiness increment notifies systemd after configured RPC and ZeroMQ
listeners bind, and handles SIGTERM through graceful shutdown. Direct daemon
units can use `Type=notify` with RCH `After`/`Requires` ordering. The combined
`lxmd` launcher remains `Type=simple` because its child is not the main PID.

The #663 maintenance attribution increment exports separate expiry, quota and
payload durations, deletion/failure totals and physical-read deltas under
`storage.maintenance`. The instrumented ingress soak triggered payload paging at
8.08 s / 379 MiB reads; 4,096-row candidate windows now release the writer between
transactions. Global payload-priority ordering is intentionally approximate across
windows, so the LXMRouter parity row records that remaining difference. Quota
stays atomic after its 1.74 ms / zero-read measurement.
Physical-read deltas include concurrent process work and exclude cached reads.
The 2026-10-29 production residency map attributed the repeated 175 MiB DB
read to that expiry phase's rowid walk and per-row orphan probe; expiry is now
served by a `(state, updated_at)` index, orphaned marks expire by TTL or quota
instead of a per-pass join, and phases report logical read bytes
(`docs/migrations/propagation-peer-entry-expiry-index-663.md`).
Quota no longer ranks every unhandled mark each pass. A partial rank index serves a
read-only gate and the over-quota ranking, so an idle pass takes no writer and
does no sort (`docs/migrations/propagation-peer-entry-quota-index.md`).
The durable-dispatch retry index now includes `next_attempt_at`, so an empty
poll skips future-deferred queued operations instead of examining each one.
Native SQLite regressions cover queue-independent idle work, unchanged due-message
ordering and old-profile restart migration; production resource acceptance stays
open (see the [resource regression record](../performance/rch-resource-fixes-663.md)).
Refill now respects the global peer-entry limit. A trigger-maintained count is
checked inside the insert transaction, and at the limit the pass is deferred
rather than skipped. Quota and refill therefore no longer delete and recreate
the same pair every pass (`docs/migrations/propagation-refill-global-budget.md`).
A retained anonymous-memory step with flat table counts activated the conditional
allocator evaluation. Matched static-musl runs reduced absolute anon but still
failed the short-run growth/80% ownership gates. Stack #708 subsequently merged
the allocator evaluation; this did not qualify it as a memory fix. #709 adds
`providers.heap.rust_allocated_bytes` through the existing daemon metrics registry
and measures repeated cycles in a 60-minute ingress run. The gauge counts
outstanding requested Rust sizes, not resident pages. SQLite cache targets and
anon minus requested bytes cannot be credited as measured resident owners.
The completed default 3,600-second fixture has flat requested bytes but fails
two RSS window comparisons (+13.51 and +2.43 MiB). The completed full-hour
two-option purge trial passes RSS-window stability (0.000/+0.463/−0.266 MiB)
and requested-byte flatness. Its matched steady ingress, different warmup and
warmer physical-read state are recorded with recoverable raw evidence; this
does not isolate either setting or a resident owner. Production defaults remain
unchanged. A separate tagged full-hour diagnostic now verifies >=91.203% named
resident mapping ownership across every post-second-pass capture, but its first
RSS-window growth is +2.328 MiB and fails the unchanged gate. #709 remains open
for that failure. The user canceled synthetic candidate validation and requested
real Linux testing; the safe SQLite pager-cache candidate is packaged in a draft
Linux x86-64 daemon-only release from `132c692e`. Its RSS/performance remains
unverified. PR #711 merged on 2026-10-30 (`ac7fc4b1`); merging the code
does not establish memory acceptance, and no synthetic restart is planned.
Production memory acceptance remains open. Offline resident-replay regressions
now reject nonfinite/boolean timing, overlapping captures and maintenance-counter
resets; the stricter replay reproduces all 717 stored captures and the unchanged
ownership result. This validation correction supplies no new stability evidence.

The next resource increment connects reference-aware announce-cache collection
for #678 to successful route/tunnel persistence, with bounded idle maintenance
that does not rewrite route snapshots. It also shares cached packet data during
persistence and exposes ZeroMQ stage latency and bounded incident context in
`/metrics`. A covering retention index and bounded peer-history deletion pages
reduce periodic maintenance I/O and writer occupancy. Local software regressions
and short before/after runs are recorded
in the resource regression record; multi-hour memory/swap, delivery and recovery
acceptance for #663 remains open.

The PR CI repair routes established Link data, RTT, packet delivery proofs and
Resource proofs to the opposite recorded interface in either direction, only
after Link validation. It preserves shared-owner handoff even without a
destination path-table entry. Focused regressions cover absent paths, both
proof contexts, unrelated ingress and pending Links;
the pinned-Python two-relay restart regression retains sender delivery checks.

## v0.14.0 release

The published release consolidates the ZeroMQ SDK recovery, durable-custody,
propagation resource-use, and reusable reply-connection increments merged since
v0.13.0. All 19 public package versions advance together to 0.14.0. The existing patched
transport is published as `reticulum-rs-zeromq` so crates.io consumers retain
the same bounds and lifecycle behavior as the bundles. The supported Rust
minimum is 1.88, matching the locked dependency requirements. Release and migration
details are in [v0.14.0 notes](../release-notes-v0.14.0.md) and
[upgrade guidance](../migrations/v0.14.0-zmq.md).

The release-check follow-up replaces outbound sleep polling with independent
bounded receiver waits. Queue capacity (1024) and worker lanes (16) stay intact;
focused regressions cover idle shutdown and durable dispatch without legacy
queue traffic, alongside the existing parallel-delivery tests.

The reference/parity boundary is unchanged. Production multi-hour memory/swap,
power-cut, and physical/public-network qualification remain separate from this
release. The [public release record](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.14.0)
identifies immutable commit `7822b608f2cd2debd8170895bc580d01dda5356e` and records
successful exact-commit CI/Verify, package/platform/OCI publication,
independent-interoperability, and performance workflows. It also records
independent artifact/checksum verification and the optional native-signing and
Homebrew steps that were skipped. This documentation reconciliation does not
rerun those historical qualification checks or promote operational evidence.
The current `main` branch may contain later changes than that released commit.

## Reticulum 1.5.5 feature update (v0.13.0 released)

The feature update targets the exact Python Reticulum 1.5.5 tag at
`7f2b3b9b524c9386316379af1313b43a5e4f7a5d`, separate from the tested
1.5.2 release baseline and #605's historical 1.5.4-dev pin. The release has
focused Rust regressions for discovery metadata, safe Backbone auto-connect
planning, IFAC sanitation, `rnstatus` discovery display and named management,
and rngit Markdown downloads/work-scope counts. A Python 1.5.5 Link requested
a converted `.mu` download from the Rust rngit service and matched the tagged
converter for the tested Markdown fixture. The discovery planner is a library
path; the daemon
does not yet activate auto-connect from it. Named attach/detach/reload covers
only existing TCP client/server, UDP, and Pipe hot-apply paths; the separate
`set_interfaces` RPC still acknowledges queue admission. Broader Markdown
rendering remains open; later native request-receipt qualification is recorded
in item 4 above. An uninterrupted
local `cargo xtask release-check` passed on the code-identical candidate.
The exact integrated commit `fbc75b86e15550722923b366398f0a4116182894`
passed [CI](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/37124456558),
[Verify](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/37124456451),
and tag-level [independent interoperability](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/37126480810).
The [v0.13.0 release](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.13.0)
is public with a tag peeled to that commit; crates.io
[publication](https://github.com/FreeTAKTeam/LXMF-rs/actions/workflows/crates-io-publish.yml)
and tag-level [performance verification](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/37126480838)
are tracked separately.
See [the delta ledger](rns-1.5.5-delta.md) for the exact boundary.
The later #649 residual pass adds per-interface `recursive_prs` with 1.5.5
child inheritance, and focused tests for repeated/unknown named operations,
reattach, bystander continuity, a detached reconnecting TCP client, reload
inheritance and the management switch not gating native discovery. Still open
for #649: first-poll traffic on fresh/reconnected shared-instance clients, a
Python `rnstatus` attach/detach/reload trace against a Rust daemon, and
Windows/macOS auto-connect carriers (#616).

## `reticulum-rs-core` bare-metal build (#676, 2026-10-24)

`reticulum-rs-core` now compiles for `thumbv7em-none-eabi` with
`--no-default-features --features alloc`. The report was correct: the crate's own
`std` use was already feature-gated, but `rmp-serde`, `hex`, `serde`,
`serde_bytes`, `sha2`, `ed25519-dalek`, `x25519-dalek`, and `getrandom` entered
through dependency defaults. `rmp-serde` is now `std`-only (it was used only by
the filesystem key store and ratchet persistence), the other dependencies have
their `std` defaults moved under the crate's `std` feature, ratchet rotation
draws its secret from the RNG passed to `announce`, and `group_encrypt_with_rng`
serves `no_std` callers while `group_encrypt` stays `std`-only. Default builds
and wire behavior are unchanged; `cargo test -p reticulum-rs-core` and the
workspace build pass. `tools/scripts/check-no-std-core.sh` is the regression
gate and runs inside `cargo xtask ci --stage architecture-checks`. This is a
compile gate for one target, not device evidence, and it does not change the
`lxmf-wire` posture below.

## Designated protocol core boundary (#625, 2026-11-03)

The existing architecture gate now builds the four metadata-designated protocol
crates separately for `thumbv7em-none-eabi`, including core Fernet and embedded
Serde feature variants. `lxmf-wire` no longer activates `reticulum-rs-core/std`
when its own std feature is disabled; default desktop builds forward std
explicitly. Embedded Serde also disables dependency std defaults. Seeded
optional/dev/build forbidden dependencies and an unlisted workspace edge prove
the boundary gate rejects violations. The gate checks active transitive target
build dependencies and the mininode's no-default feature graph, and runs existing
host embedded adapter checks. See the [authoritative core contract](../architecture/overview.md#protocol-core-boundary-625).
`lxmf-wire`, mininode, propagation and full transport remain std-first; no new
wire parity, device HIL or production claim follows from these compile checks.

## Core-library portability (#646, 2026-09-28)

`lxmf-wire` currently requires `std`, including when built with
`--no-default-features --features alloc`. Its MessagePack dependency
graph is not suitable for `no_std`-only targets. The support declaration and
[capability audit](../contracts/sdk-v2-feature-matrix.md#no_std--alloc-capability-audit)
state this explicitly without changing default APIs or wire behavior. Full
`no_std` + `alloc` support is deferred due to limited maintainer time and may be
revisited with contributor help. [#646](https://github.com/FreeTAKTeam/LXMF-rs/issues/646)
remains open as deferred capability work, not a completed bare-metal fix.

## MeshChat application API (development)

The development MeshChat migration now includes an offline native inspector and
transactional legacy-history merge used by YARA's consent flow. It preserves
message hashes/attachments/historical metadata, leaves existing rows unchanged,
and marks imported outbound records nonretryable. Fixture API/browser/restart
verification and Windows package qualification are tracked by YARA's
`docs/goals/meshchat-profile-import/PLAN.md`; this does not promote callable parity.

The opt-in loopback `meshchat-api` crate exposes a partial MeshChat 2.4.0
HTTP/WebSocket compatibility layer from `reticulumd`. Text and file/image
messaging, conversation/history reads, cancellation, deletion, local
preferences, remote propagation fetch, control-socket basics, saved interface
edits/import/export, serial-port discovery, and saved transport toggles are implemented and locally
tested. Interface edits support both daemon TOML layouts and require restart;
the live interface stats endpoint exposes a partial daemon snapshot. The
current development POC ran with
`rmap.world:4242` and a serial RNode on `/dev/ttyUSB1` at 915 MHz, 500 kHz,
SF10, 4/5, and 22 dBm, with Reticulum transport enabled. The user confirmed
two-way LoRa text and delivery of one message after about four idle minutes;
small images were eventually received through propagation. These are manual
observations for one setup, not a sustained delivery or verified
TCP-to-LoRa-to-TCP forwarding test. A roughly 271 KB attachment failed in the
earlier trial, and receipt of three other messages that Columba reported as
"in propagation" was not confirmed. The full application contract remains
incomplete, especially audio send/calls, NomadNet, and
propagation transfer state. This adapter does not change the Python RNS/LXMF
callable-parity counts. See the [MeshChat API runbook](../runbooks/meshchat-api.md),
[LXMF matrix](lxmf-parity-matrix.md), [Reticulum matrix](reticulum-parity-matrix.md),
and [field-evidence record](real-world-interoperability.md) for the exact
scope and remaining checks.

The next POC checks are a captured message and receipt in each forwarding
direction (TCP to LoRa and LoRa to TCP), repeated sends after an idle interval,
and a bounded file-size trial. They are operational evidence gates, not new
Python callable-parity work items.

## Current Position

### Real-world evidence baseline

The software-parity labels in this repository do not mean that LXMF-rs has
never been exercised on hardware or with real applications. Published and
retained evidence includes REM 1.4 on two physical RNode/LoRa links, the REM
two-phone TCP release tests, bidirectional Sideband phone HIL, a passing
bidirectional Columba direct-LXMF gate, and live RCH integration. The exact
proofs and their limits are listed in
[real-world interoperability evidence](real-world-interoperability.md).

Issues #616 and #624 remain open because this evidence does not cover every
declared device/platform/client row and is not yet a permanent unattended HIL
lane. They should be read as coverage-completion and automation work, not as
evidence that physical interoperability has never been demonstrated.


The 2026-09-21 behavior audit confirms that mapped surface coverage is **not
full operational parity**. The implemented BLE/HDLC/rngit increment and explicit
remaining acceptance gates are recorded in
[`rns-1.5.4-delta.md`](rns-1.5.4-delta.md). The 1.5.4 development reference is
not the canonical release baseline. Pinned Python/Rust IFAC Channel and
Resource interoperability is exercised over TCP and UDP; the `lxmd`/`reticulumd`
UDP path also has bidirectional IFAC direct-message evidence, valid-frame tamper
rejection, live credential rotation, fail-closed restart evidence, and an
IFAC-protected shared-instance path with an attached Rust client. Invalid live
IFAC reconfiguration now returns a structured RPC error while preserving the
active authenticated configuration; a plaintext peer remains rejected after
restart. Packet-level
IFAC decoding now uses one locked context for frame authentication and
verified-wire provenance across live reconfiguration. An active-carrier
software regression also probes ingress during 2,000 live IFAC credential
rotations and verifies plaintext remains rejected; it does not claim
physical-carrier coverage. An invalid IFAC startup configuration remains
fail-closed and now appears in `list_interfaces` as a sanitized failed startup
diagnostic; raw config values and credentials are not included. The spawned
IFAC-enabled UDP bind failure is also covered in both best-effort diagnostic
mode and strict-startup rejection mode, with no passphrase disclosure; the
IFAC-configured TCP listener bind failure now also appears in `list_interfaces`
as a sanitized `bind_error` with zero accepted clients. Strict startup waits for
that worker's initial bind result and rejects a failed bind; best-effort startup
retains deferred retry and reporting. This is distinct from the UDP worker path
and does not complete TCP accepted-stream or broad startup coverage. The broader
startup/error and carrier matrices remain open. A live IFAC UDP replacement
whose port is occupied now has a focused recovery regression: daemon status
reports the failed bind without credentials, the replacement retains its IFAC
configuration through worker retry, and plaintext is rejected and counted
after the listener binds. Configured IFAC sizes below
Reticulum's one-byte minimum now follow the pinned Python startup rule: they
select the carrier's default tag size while retaining configured credentials.
Software tests cover the production daemon UDP path and transport default-size
selection; the pinned behavior was source-audited, not packet-differentially
tested. Non-byte-aligned sizes at or above the one-byte minimum now follow the
same frozen Python floor-to-byte rule: a production UDP daemon configured for
9 IFAC bits binds with a one-byte tag, and its real ingress accepts a matching
one-byte-authenticated packet without an IFAC violation. The upper bound is
expressed as a resulting tag size of at most 64 bytes; 520 bits is rejected.
This is a Rust production-path regression anchored to the pinned config
semantics, not a Python-process differential, and it leaves the broader
startup/error and carrier matrices open. IFAC startup now also matches the
legacy-name fallback when `networkname` is populated and the newer
`network_name` alias is empty; the resolved credential validates and a
production UDP bootstrap regression observes the listener bound. This is one
alias/startup case only. Startup now also preserves whitespace-only IFAC
credentials literally, matching frozen Python's `value != ""` handling; a
production UDP regression verifies the real listener binds with those values.
This is one configuration-coercion edge and does not close the broader
startup/error or carrier matrix. The spawned
`PipeInterface` worker also has a Unix subprocess loopback regression for its
8-byte IFAC default and authenticated HDLC packet admission. Other carrier
families now include duplex-stream serial and KISS IFAC regressions for wrong-key
rejection and authenticated ingress/egress, with the KISS test also checking
runtime counters. A pinned-Python regression now also exchanges a Channel
request/reply between the Python and Rust serial KISS interfaces over a raw
two-PTY software relay, with bidirectional interface traffic and zero IFAC
violations; it does not establish modem or physical-serial behavior. The
outbound I2P peer loop now also has a fake-SAM stream
regression for wrong-key rejection and authenticated ingress/egress; none of
these tests is physical-carrier or public-I2P evidence. A second fake-SAM test
verifies an established virtual I2P peer observes parent IFAC credential
rotation, rejects stale credentials, and uses the rotated key for egress. An
accepted-child IFAC regression verifies inbound rejection of the previous
parent credential and admission under the rotated credential; it now also
encodes child egress with the inherited state and confirms only the rotated
parent key authenticates it. This covers both directions after live
configuration change and required no production-code fix. TCP
accepted clients now inherit their parent's IFAC policy before the child worker
is scheduled, with a deterministic first-poll regression proving plaintext is
rejected; a separate pinned-Python TCP process test now verifies first-frame
admission, wrong-key rejection, live parent credential rotation, and stop/
restart with the rotated credentials. This is focused TCP lifecycle evidence,
and its wrong-key peer also increments the listener's aggregated IFAC
violation counter without creating a Link, matching the pinned inbound
authentication-before-admission path. This is not physical-carrier or full
startup/error coverage. The broader software support matrix, remaining remote utility behavior,
transport policy differences, and platform validation remain open.

The #609 software slice now additionally proves that attached shared-
instance clients defer duplicate filtering to their owner and that standalone
transports suppress identical LinkRequests. A two-peer pinned-Python test drops
the first queued opportunistic LXMF packet, replaces the Rust relay while the
Python queue remains live, and verifies a retry traverses the replacement relay
and is delivered exactly once. A pinned-Python
clean-close trace over TCP verifies that Python `Link.teardown()` reaches the
Rust caller as `INITIATOR_CLOSED`. Channel retry exhaustion also has a
pinned-Python localhost TCP trace: the test drops delivery proofs, observes all
five default Python attempts, and verifies Rust receives the initiator close
reason. This does not cover physical carriers or public-network recovery. A
focused shared-instance regression also proves that an announce for a locally
hosted destination is neither learned as a remote route nor fanned out to
sibling clients; the broader #609 matrix remains open. Mixed Python/Rust
recovery evidence now covers two Rust relays in series: after the upstream
relay restarts with an empty route table, both Python endpoints rediscover
paths, exchange fresh LXMF messages in both directions, and complete fresh
RNS Resources in both directions with receiver-verified size/digest/metadata
and sender-visible completion.

The standalone transport restart path now restores and persists exact packet
hashes in the pinned-Python-compatible `packet_hashlist.raw`. A production
ingress suite additionally starts `reticulumd` as a subprocess for each of
Proof, Data and LinkRequest, admits a packet and counts its duplicate, gracefully
stops it, then restarts on the same storage and confirms exact replay is filtered. This is separate from
the LXMF `LXMRouter` delivered-ID cache. A deterministic failure-injection
regression also confirms a failed hashlist save does not suppress path-table
writes, while persistence errors remain surfaced. This applies only to
transport-enabled nodes not attached to a shared instance. Pinned Python
comparison also found that `RESOURCE_PRF` retransmissions bypass its duplicate
hash filter; Rust now admits repeated ResourceProof packets to the resource
state machine with a focused production-filter regression. A further source
comparison found the same pinned exception for `RESOURCE`; Rust now also admits
repeated Link Resource packets through the production filter, covered by a
regression that failed before the fix. Frozen Cartesian/context differentials
and native generation rotation now have named Verify coverage. Other production
retransmission/routing combinations and the broader #609 recovery matrix remain open.

The previously intermittent B-to-A LXMF delivery was traced to relay A
rejecting the shared-owner `LinkRequestProof` because it lacked the
destination's identity. The relay now records this exact owner handoff and
accepts the identity-less proof only from the recorded shared-owner interface;
ordinary transit still fails closed. The original two-relay test passed three
consecutive local runs after the fix. The combined reverse-DIRECT test's
intermittent timeouts were then traced to test ordering: the reverse send could
start before the forward delivery proof and backchannel were ready. After
adding a bounded readiness barrier, seven isolated runs passed, but a later
replay still timed out after the receiver observed a message and the sender
remained at 50% progress. The final barrier waits for B's backchannel to A
after A-to-B and before B-to-A, without requiring an unused backchannel after
the final send; three consecutive exact-reference runs then passed (22.40s,
50.42s, 22.41s). Hosted HIL confirmation is pending. The current broad test covers queued
OPPORTUNISTIC delivery and fresh bidirectional Resources. A separate pinned-
Python test gates a large DIRECT Resource mid-transfer, restarts the upstream
relay with an empty route table, then verifies exactly-once delivery on a new
Link and Resource; it passed twice locally (32.87s and 32.91s). Broad reverse-
delivery stability, deeper relay replacement, and broader packet/proof classes
remain unverified. A
production inbound regression now proves the same locally
hosted announce behavior with transport disabled and a virtual shared child,
matching pinned RNS 1.5.4 without a production correction. Separate
transport-disabled and transport-enabled shared-daemon
regressions deliver a locally hosted LinkRequest from one virtual child and
emit exactly one LinkRequestProof back to that child, with no sibling/transit
packet. These cover both forwarding-policy settings for this single local-
destination scenario, not full shared-routing acceptance. The focused
local-client announce differential now executes Python's announce-job branch
at deadline equality and just after it; Rust matches Python's strict
`now > deadline` comparison and emits only one immediate retransmit. This
closes one timing-boundary gap, not the broader #609 matrix. For unknown
destinations, a focused handler regression now forwards an inbound LinkRequest
from a connected shared-instance client to exactly one outgoing shared-owner
interface, clamps its advertised MTU, and records the LinkRequestProof return
route; ordinary unknown requests remain dropped and the request is not
reflected to a shared ingress. This is handler-level evidence only, not proof
of stable delivery through a live Python owner.

The focused
#611 `rncp` compression/send/fetch matrix, bounded
`rnprobe` packet/RPC workflow plus one exact-target invalid-option comparison,
and bounded native `rnsh` channel workflow,
negative
failure-category checks, exact `rncp` path-discovery output/status assertion,
listener restart check,
local and Rust/Python receiver-side disk-failure callback checks,
client-cancellation checks during discovery and active Resource transfer,
concurrent-client check, interrupted-link/status-output check,
active-interface medium-timeout and delayed/rate-limited TCP-path checks,
mixed-runtime restart check, and the #612 pinned-Python work-item persistence
  trace across a Rust `rngit` process restart plus the reciprocal native
  Rust-client `/git/list`/`/git/fetch`/`/git/push` and the bounded multi-step
  release request trace (with exact bundle, artifact, and remote-ref
  verification) are evidence for those slices only
and do not promote the broader utility surface. Published inventory counts are
not promoted or rewritten by this change.

The issue-specific #613 software trace additionally confirms that converted
media temporary data exists only for the serving Reticulum Link and is removed
by the production disconnect path against the frozen Python reference. A new
cross-Link production trace pauses a pinned-Python raw-media Resource at partial
progress, disconnects a different Link that owns a converted-media directory,
verifies that directory is gone before resuming, then checks the response's
exact size and SHA-256. This proves one deterministic cleanup/active-response
isolation case only; #613 remains partial. A new
media-path differential also verifies that group, repository, and ref
components remain literal while only the file-path tail is URL-decoded, as in
the pinned Python `serve_media`; encoded `%67roup` is denied rather than
resolving the `group` repository. #613 remains partial.
The decoded media file path now also matches Python's `strip("/")` edge
normalization before Git lookup; interior empty components remain invalid.
The pinned-Python `/media` differential now also sends a file tail that
decodes to `assets/../README.md`. The frozen handler passes that path to Git's
`cat-file` object lookup, which returns no blob; the Rust path validation also
denies it. The production-Link response is scalar `False` without Resource
metadata or bytes. This covers one encoded dot-segment traversal case only;
broader path and media-failure parity remain open, and #613 remains partial.
The production-Link page/media trace now also checks the complete rendered
invalid-reference response, including navigation, the exact error text, and
the base template/footer, against a deterministic fixture received by the
pinned Python Link. This strengthens one page-error case only; #613 remains
partial.
The frozen `pages.py::serve_front_page` gate also now matches its exact
condition: the remote identity must be absent and the pinned null-identity
hash (`d7db22f63b453c23bb0688dde565b7c1`) must be blocked before `no_ident` is
rendered. Unit cases cover blocked/unblocked anonymous clients and
identified-but-blocked behavior; a pinned-Python real-Link trace preserves the
unblocked anonymous front page, and a second pinned-Python real-Link trace
asserts the exact `READY` no-identity response for a blocked anonymous client
without private repository content. The earlier unconditional guard was
incompatible and has been corrected; #613 remains partial.
A new separate-process pinned-Python regression synchronizes on partial `/media`
Resource progress, closes the Link, and verifies no false completion, receiver
Resource/file state, Linux server child process, or media temp directory
remains; the transport link-close unit regression also verifies its Resource
state maps are empty. The periodic sweep removes stale/closed/missing-link
directories while preserving active-link media, with a deterministic
regression. A matched abrupt-client-exit trace showed pinned Python cleans the
media directory immediately, while Rust's failed Resource response left its
page Link `ACTIVE`; Rust now closes that page Link on the detected response
failure, with a deterministic regression. Silent peer exits without a failed
response and other filesystem failures remain unverified. A failure-injection
regression proves a failed directory deletion stays tracked and succeeds on a
later link-cleanup retry; cleanup handlers log the path and Link ID, including
under `--silent`. Focused timeout and injected child-status-error regressions
prove both WebP pipeline subprocesses are terminated and reaped on those paths,
allowing conversion fallback and temporary-directory cleanup to complete. This
does not cover silent peer exits without a failed response or other filesystem
failures. A new unit regression forces an actual removal error through the
stale-link sweep helper, confirms the media path remains tracked, and proves a
later sweep removes it after the directory is restored; other filesystem fault
paths remain open. The WebP supervisor now also receives cancellation from the requesting
Link's status; a deterministic Unix regression verifies that disconnect
cancellation promptly terminates and reaps both live pipeline children. This
process-level test does not close the broader cleanup criterion. A same-Link
pinned-Python media differential now verifies the
successful `main` Resource control and scalar-`False` denials for missing or
malformed request fields, denied private access, absent blobs, and invalid
refs, with no Resource metadata or media bytes on denial. Object-info failure
maps to `False`; a later media-content read failure still maps to no response
and is now fault-injected over the production TCP Link: the Rust process allows
`cat-file -s` to succeed and fails the subsequent blob read, while the pinned
Python client observes neither a response nor a failed callback before
timeout. This matches the frozen Python handler and Link semantics, so no
production change was needed. Verify runs this exact ignored regression
against its pinned Reticulum checkout. Verify also runs the exact pinned-Python
raw-media fallback test with an unavailable WebP backend. The utility and full
operational parity rows remain partial.
The current #633 software increment also caps converted WebP output reads at
the 32 MiB media-response limit and falls back to the bounded raw response when
converted output is oversized or unreadable. Its exact-limit/over-limit unit
regression and full `rngit` unit suite pass. A live fake `ffmpeg` process now
emits 32 MiB plus one byte and verifies bounded capture, prompt child
termination/reaping, and partial-output removal; over-limit output from a real
production backend remains unverified. Real production-Link encoding with
ImageMagick 6 `convert`, GraphicsMagick `gm`, and ImageMagick 7 `magick` now
passes locally against the pinned Python client; the `magick` runtime is the
official checksum-pinned 7.1.2-31 AppImage. Hosted Verify already covers
`convert` and `gm`; the updated hosted `magick` smoke/integration lane is
pending. Tree/commit pagination, navigable child links, and file-scoped commit
history now have local source-contract regressions. Full rendered-output,
Markdown, diff/work-document, remaining media, and lifecycle parity remain
partial for #613.
Automatic WebP backend selection now also retains Python's `_winner` behavior:
the previously selected available backend stays preferred, explicit backend
configuration still wins, and a missing cached executable falls back to normal
preference order. Rust unit regressions cover that sequence, with a separate
ignored test exercising the pinned Python helper directly; the broader #613
acceptance remains partial.
Backend discovery now also matches Python's executable-file eligibility on
Unix, so a non-executable earlier converter cannot mask a later usable one; a
focused filesystem unit regression covers the permission check. Hosted
production-Link fixtures prove real `convert` and `gm` encoding; the local
ImageMagick 7 `magick` result is recorded above, while `avconv` and visual
parity remain unverified, and broader #613 acceptance remains partial.
The current #633 increment also wires two existing ignored process regressions
into Verify: exact media CLI argv forwarding and encoder-failure raw fallback
plus conversion-directory cleanup. Both exact filters passed locally against
Reticulum `99de23c040d507e3fefca19e87b182302902725d`; hosted execution of the
new steps is pending. This adds CI coverage only and does not close the wider
#613 lifecycle/filesystem gaps.
The #633 follow-up adds a pinned-Python production-Link test for explicit
`avconv` selection using a deterministic stub executable. It verifies the
complete quality/resize argv—including shell-sensitive filter text—and the
WebP Resource response. No local `avconv` or installable `libav-tools` package
was available; this is process-wiring evidence only, not real encoder or
visual parity, so the image/WebP acceptance remains open pending real
`avconv` behavior and the other listed gaps. The exact ignored test passed
locally against the pinned Reticulum commit; hosted execution is pending.
The #633 follow-up also verifies runtime WebP configuration forwarding: a
production `rngit` process selects a deterministic stub `ffmpeg`, passes its
configured quality and maximum-dimension options, and returns WebP metadata to
a pinned Python Link. This adds CLI-to-backend wiring evidence only; #613
remains partial. A new config-file path reads `[pages].media_conversion`
from `--config <directory>/config`, defaults conversion on, rejects malformed
values, and preserves `--no-media-conversion` as an explicit override. The
production-Link regression confirms configured-off serves the original PNG;
this closes that configuration slice only, while the remaining #613
page/media/error cases remain open. A second pinned-Python Link regression
injects a nonzero encoder exit, verifies the exact raw PNG fallback and filename
metadata, checks that the encoder's stderr detail is logged, and confirms the
failed conversion directory is removed. No production mismatch was found. The
image-markup fixture now also records the pinned `urllib.parse.quote_plus`
output for a filename containing UTF-8, `+`, `%`, space, and `#`; no Rust
mismatch was observed and broader rendering/retrieval parity remains open. The
new Verify lane provisions ImageMagick and GraphicsMagick and runs the production-Link test
against real `convert` and `gm` executables, checking forwarded quality and
resize arguments, 8x4-to-1x1 WebP output, filename metadata, raw fallback, and
Link-scoped cleanup. Hosted Verify run `36024299709` passed at PR #633 head
`317cc142dde34ebcdf30a3c007f7d5a5568557aa`; that run did not exercise the
ImageMagick 7 `magick` CLI. The newer local AppImage production-Link evidence
is recorded separately below; `avconv` and broader rendering parity remain
unverified.
The production-Link page/media differential also covers one nested image path
containing a space and confirms that rendered Micron markup matches the frozen
Python `quote_plus(file_path)` encoding. A focused parity test additionally
confirms group, repository, and ref are interpolated literally, with only the
file path encoded as in pinned `pages.py`. Other template and rendering
behavior remains unverified, so #613 stays partial.
The frozen handler's key check is presence-only: a `None` value with a valid
media path still returns the Resource and filename metadata. A production-Link
regression now proves that response alongside absent-key denial; Rust already
matches, so this slice required no production change.

A new pinned-Python Link regression also forces the recognized `magick` backend
while an isolated service `PATH` exposes only an alternate `ffmpeg` sentinel
and `git`; it verifies raw media is returned without falling through to that
encoder. The local pinned-Python test passes at PR commit `e7563fca`; Verify runs
the same regression.
Local pinned-Python production-Link conversion with checksum-pinned ImageMagick
7 `magick` now passes; the updated hosted Verify step is pending. Real
`avconv` conversion and broader visual parity remain unverified, so #613 stays
partial.

The #633 follow-up adds two filesystem-failure acceptance slices: a regular
file at the Rust service's `TMPDIR` makes conversion temp-directory creation
fail, and a service file-size limit makes the real conversion output write
fail. A pinned Python production Link receives the exact original `/media`
Resource in both cases, matching the frozen Python conversion-failure fallback;
no production change was needed. A separate ordered filesystem fault removes
the fixture repository working directory after blob-info lookup, preventing the
Rust source command from starting. The pinned Python Link receives no response,
then recovers on the same Link after restoration, matching frozen `pages.py`
`Popen` failure behavior; no Resource is constructed and no production change
was needed. One metadata/stat race is now also covered: after a successful
object-size probe, an injected failed blob stream for an object that remains a
blob returns the zero-byte Resource implied by Python's zero-stat pipe path.
Other metadata/stat races and the broader #613 matrix remain open.

A pinned-Python-client production-Link regression now also checks zero-length
and nonempty tracked media blobs. The pinned source confirms `/media` returns a
`git show` pipe whose `stat` size is zero and `Resource.py` proxies the stream;
Rust serves the expected filenames and bytes while keeping the Link active.
This is a source-checked, reference-shaped case against the Rust server, not a
Python-server differential. Other metadata/stat races and broader #613
acceptance remain open.

The pinned-Python `/media` trace now also covers a tracked directory path:
reference `get_blob_info` accepts its tree object size and `get_blob_stream`
uses `git show`, so Rust returns the same tree listing and basename metadata
instead of producing no response. `page_git_output` now reads at most the
configured limit plus one byte, then promptly terminates and reaps an
over-limit child; previously `Command::output()` buffered all stdout before
rejecting excess data. A host-independent child-process regression verifies
bounded rejection and reaping. The regression also retains the zero-stat
empty/nonempty blob checks. This is source-checked against the pinned Python
handler with a pinned Python Link client to the Rust service, not a
Python-server differential; #613 remains partial.

The current #631 increment adds one isolated `rnpath` discovery trace: the Rust
CLI calls a live `reticulumd` TCP RPC while a separate pinned-Python peer
announces the target over a TCP interface. This closes only the mocked-boundary
gap for that discovery path; #611's broader utility and management matrix stays
partial.

A separate `rnpath` process regression verifies the daemon-unavailable boundary:
the production CLI returns failure with no apparent success output and a
connection-refused diagnostic. This does not exercise transport or a Python peer and
does not close the broader #611 utility matrix.

The current #631 path-table slice adds a `get_path_table` daemon RPC and
`rnpath-rs --table`/`--max` output backed by the transport path table, with
focused hop-filter, RPC-shape, bridge-serialization, and CLI-ordering tests.
An ignored live loopback trace now connects the Rust daemon and a separate
pinned-Python observer to a Python announcing peer and compares a non-empty
table row: destination hash, via, hop count, and the exact TCP-client
`interface` representation match, with numeric expiry fields. The daemon carries
optional configured TCP-client name/endpoint metadata separately from ordinary
interface display names and renders the pinned Python `TCPInterface[...]` value
only for that supported case; formatter tests also cover IPv6 brackets and
hot-apply endpoint replacement. Other interface families and the broader #611
matrix remain open.

The #611 audit also records the frozen `rnstatus -R` remote-management gap:
Python uses an authenticated Link to the distinct
`rnstransport.remote.management` destination, where service enablement and the
`remote_management_allowed` identity ACL gate `/status`; the response carries
interface statistics and optional link-count/profiling fields. Rust currently
has the enable flag but no matching allow-list, destination registration, or
request route. Reusing propagation control or exposing broad daemon status is
not parity. The exact pinned source references and boundary are recorded in
[`611-utilities.md`](../goals/reticulum-reference-parity-605/evidence/611-utilities.md).
This is documentation of an open gap only; no #611 acceptance is completed.

The current #631 `rncp` increment observes packed and received Resource
advertisement sizes/flags for all six Python/Rust compression roles, with a
focused exact-target Verify step; the utility row remains partial because its
other workflows and failure/restart gaps are still open.

The pinned #631 `rncp` interop trace also verifies fetch collision handling:
Python's `-O` and Rust's `--overwrite` replace a pre-existing file with the
binary transfer and do not leave a `.1` sibling. This covers only that fetch
overwrite case; the broader utility matrix remains partial.

The #631 `rncp` startup check now preserves frozen Python's status 3 and
`Output directory not found` diagnostic for a missing `--save` directory.
This is one bounded process failure case; the utility row remains partial.

The #611 `rngit fetch` and bounded `push` increments add production Rust
CLI-to-pinned-Python Git workflows: fetch verifies and imports a real bundle;
push sends a local ref bundle to a requested remote ref. A separate-process
test checks exact commit IDs and binary blob bytes for both directions. The
production Rust `git-remote-rns` helper now also passes real Git capability
discovery/list and fetch against the pinned Python service, with the exact
remote-tracking commit and binary blob verified. Remote-helper push/deletion,
batching, initial-branch variation, and broader utility matrices remain open.

The #631 `rnprobe` follow-up compares `--probes not-an-integer` across the Rust
and frozen Python processes. Both return exit status 2 with their corresponding
invalid-integer diagnostics, and Verify runs the focused ignored test against
the exact reference checkout. A further process differential supplies only
`rnstransport.probe`: frozen Python and Rust now both print CLI help and exit
0 without starting network activity when the destination hash is omitted.
The regression checks help output and empty stderr; exact formatting differs
by parser. Broader `rnprobe` parity remains partial. Its successful-path
counterpart now withholds a
pinned Python probe destination announce until native `rnprobe` starts through
the Rust daemon, then asserts two discovered-path deliveries and structured
probe results against the exact `99de23c...` peer in Verify. These bounded
increments now also exercise the known-path/no-proof production failure path:
the pinned Python destination announces without proving, and native `rnprobe`
returns a timed-out probe, zero replies, 100% packet-loss JSON, and exit status
2. The CLI's loss exit mapping already has unit coverage; this exact-target
regression verifies transport timeout through the live daemon to the process
result. It matches pinned Python behavior, so no production fix was needed.
An additional exact-target process regression runs two separate native
`rnprobe` clients sequentially through one live Rust daemon after the first
client discovers the pinned-Python responder. Both calls deliver both probes,
showing shared-daemon utility reuse over production transport; this is not a
daemon-restart or concurrency claim. No production discrepancy was exposed.
The new `native_rnprobe_succeeds_after_rust_daemon_restart` process regression
then gracefully stops and restarts `reticulumd` against the same state database
while the pinned-Python peer stays live, releases a fresh announce, and asserts
that a new native `rnprobe` process delivers both probes over the restarted
production transport. Verify runs it against the exact pinned peer. This is
software loopback evidence for one restart path, not a general daemon recovery
or utility matrix claim; #611 remains partial.

A focused `rnprobe` process check now injects a daemon RPC authorization
rejection and verifies exit status 1, contextual stderr, and empty stdout. It
pins the existing CLI error propagation at the mocked daemon boundary only;
it is not live authorization or transport parity and required no production
change. The broader #611 utility matrix remains partial.

The exact-target Python fetch-client disk-error trace now verifies the full
payload digest at the pinned save callback, the callback's local save error,
the pinned client's subsequent `Transfer complete` progress and unresolved
process state, and the Rust listener's `OutboundComplete` event with a matching
Resource hash. This records transport delivery separately from local save
success; it does not add a negative acknowledgment or complete the broader
#611 utility row.

The `rnsd --exampleconfig` utility option now returns the frozen Python
configuration example byte-for-byte without starting the daemon. Its focused
process differential uses the pinned Reticulum revision and leaves the broader
#611 utility matrix partial.

The reference-style `rnid --identity <file> --sign <path>...` workflow writes
the frozen Python binary `.rsg` signature envelope for multiple files. It
refuses an existing output by default with Python's stdout diagnostic/status
and replaces it with `--force`. The pinned-Python process differential accepts
both binary payloads and rejects a one-byte mutation with its reference
invalid-signature exit status. This does not complete the other `rnid` modes
or the broader #611 utility matrix.

The #631 follow-up adds native `rnid --validate` for frozen Python's signed
`.rsg` envelope. A production-process regression validates a binary signature
created by pinned Python, then changes the payload and confirms both Rust and
Python reject it with status 10. Rust accepts either the payload path or its
`.rsg` signature path. Identity import/export, network identity requests,
encryption, and the broader #611 utility matrix remain open.

The #612 mixed-peer increment adds pinned-Python Verify coverage for four
concurrent signed work creators, malformed work requests, and the Python
`rngit work` CLI lifecycle through production Reticulum Links. Its hosted
result is pending on the implementing PR. Local tests now also verify that a
failed configured-permission refresh, resolver execution, or atomic sidecar
replacement leaves the cached policy unchanged. A missing work operation now
returns `Invalid request` before repository read authorization, matching the
pinned Python handler; a denied-read regression verifies the ordering and no
state mutation. Storage regressions also reject
malformed MessagePack roots and trailing bytes; an exact-reference Python CLI
request over a production Link observes `Remote error: Error loading document`
for a corrupt persisted root. The process-restart trace now also writes a
Python-shaped numbered comment before shutdown and verifies its ID/content from
the pinned Python view response after restart. Broader disk-fault, restart, and
non-work CLI workflows remain open.

A focused pinned-Python permission regression now compares configured group
`read` access merged with a group `.allowed` administrator grant against the
Rust group loader. Both configured and sidecar grants remain effective, so this
slice required no code change; remaining permission combinations stay open.

A production `gperms` refresh differential now also updates the group sidecar
through Rust's production handler and frozen Python `handle_perms`, then checks
that configured read access and sidecar administrator inheritance both remain
effective immediately after the update. This covers one update transition;
broader group/repository/document permission combinations remain open.

The pinned-Python #612 delete-handler differential confirms that `scope` is
validated but ignored for document selection: deletion searches active,
completed, then proposed. Rust now matches that behavior for delete only. The
regression covers an active item requested as completed, both author success
and non-author denial; remaining work-operation and storage cases stay open.

The pinned-Python #612 completion differential also covers MessagePack float
document IDs: `complete` with `doc_id=7.9` is coerced by Python to document `7`.
Rust now applies the same shared ID coercion and matches the successful response
and directory transition. This is one request-shape edge only; the broad work
operation matrix and #612 acceptance remain open.

The pinned-Python #612 view differential now also verifies malformed document
ID handling for an authorized request: a nonnumeric string returns the exact
`INVALID_REQ / Invalid request` response in Rust and Python, while finite float
IDs retain Python integer-coercion behavior. Other malformed types,
authorization-precedence cases, and the broad work-operation matrix remain
open.

A focused #612 delete regression also matches Python's missing-permission-sidecar
failure: `_work_delete` unconditionally unlinks the sidecar, and a missing file
returns `REMOTE_FAIL` / `Remote error` without deleting the work directory.
Rust's production request handler now preserves that ordering and generic
error response. The local production-handler regression and frozen-source
comparison cover this edge; the broad work-operation matrix remains open.

A focused pinned-Python production-handler differential now confirms the same
fixed active → completed → proposed lookup for #612 view, edit, and comment
when an active-only document is requested as completed. The edit uses a valid
identity signature; statuses, view/comment payloads, status-only edit success,
and the active-directory read/write locations match Python. Rust continues to
validate the allowed scope strings, and other operations retain their prior
selection rules. This closes only that scope-selection seam; broad #612
acceptance remains open.

For #612 acceptance row 3, the pinned RNS 1.5.4 server dispatches each Link
request on its own thread, while rngit's work ID selection is scan-then-use and
document writes use a fixed `<path>.tmp` followed by `os.rename`, without a
work-storage lock. This does not define atomic concurrent updates. The Rust
server serializes requests within one process and reserves create directories;
its existing concurrent-create tests cover that bounded guarantee. Multiple
processes sharing a work root remain unsupported/undefined in both
implementations. See the row-level evidence in
[`reticulum-parity-matrix.md`](reticulum-parity-matrix.md) and the detailed
source analysis in `docs/goals/reticulum-reference-parity-605/evidence/612-rngit.md`.

A separate local #612 follow-up now covers Python-shaped work metadata
defaults/errors (including the missing `edited` timestamp default), malformed
top-level request responses without filesystem changes, corrupt-root
completion failure, and special permission-alias casing. These are unit-level
additions only; hosted checks and mixed-peer
coverage for these specific cases remain pending, so #612 stays partial.

A focused #612 production-handler differential also covers a `view` request
without `doc_id`: pinned Python and Rust both return `INVALID_REQ` with
`No document ID specified` and leave the work root absent. Rust now matches
this operation-specific request error; the remaining work-operation matrix
and hosted evidence are still open.

A pinned-Python #612 production-handler differential now covers missing
signatures for both `create` and `propose` when title/content are also empty.
Python returns `INVALID_REQ / No signature provided` first; Rust now preserves
that validation order, and neither handler creates work storage. This is one
error-precedence seam only; other create/propose validation and the broad
operation/permission matrix remain open.

A focused pinned-Python `view` differential now verifies document-ID float
coercion: Python's `int()` behavior maps `7.9` to document `7` and `-0.1` to
document `0`, and Rust returns the same status and exact MessagePack response
body for both requests. This evidence covers those two values only; non-finite
and out-of-range floats, other fractional/negative boundaries, and other
numeric representations remain unverified. The broader #612 operation,
permission, storage, and mixed-peer acceptance remains partial.

A focused #612 `complete` production-handler differential now compares pinned
Python and Rust for denied write authorization, a missing document ID, and a
malformed document ID. Exact status/body and active/completed directory state
match in all three cases. This adds bounded denial and request-shape evidence;
it does not complete the broader operation or permission matrix.

A separate pinned-Python `complete` differential now covers the authorized
success path: both production handlers return the exact same status/body and
move the author-owned work item from `active/7` to `completed/7`. This adds one
successful state transition; the complete #612 operation and permission
matrix remains open.

A separate pinned-RNS 1.5.4 `activate` differential covers an authorized
proposed work item: both production handlers return `RES_OK` with the exact
MessagePack body `{id: 9, scope: "active"}` and move `proposed/9` to `active/9`.
Permission resolvers are stubbed to isolate the state transition. This adds
one activation success case; the full #612 operation and permission matrix
remains open.

A new pinned-Python production-handler differential covers `list` with an
unknown scope: Rust now returns `RES_OK` and the same empty `active`,
`completed`, and `proposed` arrays as RNS 1.5.4. A separate local regression
exercises document-admin completion through the Rust production handler after
normal repository work rights authorize creation. These are two bounded
request/authorization cases only; full operation and permission matrices
remain open.

A pinned-Python production-handler differential found and fixes one #612
permission case: repository administrators can view a document with an
explicit `read:none` document sidecar when repository-level read access is
present. Rust now applies the same administrator fallback to `view`; this is
one authorization case only, and the wider permission/work-operation matrix
and hosted evidence remain open.

A follow-up #612 pinned-Python matrix compares administrator `comment`, `edit`,
`delete`, and `perms` requests against documents with `read:none`, while
granting each operation's own required rights. It found one mismatch: comment
authorization omitted the repository-admin fallback in Rust. That fallback is
now applied without relaxing the required interaction permission. The edit,
delete, and permission-get cases already match. For permission-get, repository
admin is also the operation-specific permission, so it cannot be independently
separated from the shared fallback. This four-case slice does not complete the
broader permission or work-operation acceptance.

A separate pinned-RNS 1.5.4 `handle_work` differential found that an item's
explicit document `read:none` gate must precede its `edit` write/interact
rights: Python returns `NOT_FOUND / Document not found` and leaves the item
unchanged, even when its author has document write and interact grants. Rust
previously edited it. The Rust production work dispatcher now applies the
shared document-read-or-repository-admin gate before those operation handlers;
the focused differential matches status, body, and persisted content. This is
one authorization-order case, not completion of #612's broader operation,
permission, network, and fault matrix.

A #612 permissions differential now verifies Python's layered repository and
document authorization: repository admin plus repository write/interact are
required before the document-level author/admin gate. An explicit document
`admin:none` denies a non-author repository administrator for both `perms/get`
and `perms/set`; an author with repository manage access and an explicit
document admin remain allowed. Rust now applies that document gate before
reading or changing the sidecar, with denied SET preserving the existing
content. Eight focused pinned-Python handler scenarios pass; the broader
permission, request-ordering, and #612 operation matrix remain open.

A focused #612 production-handler regression now checks the blocked-identity
gate with a broad group `read:all` grant. The Rust `list` handler returns the
same exact `Not found` response as pinned Python; this closes only that handler
coverage gap and does not complete the blocked-identity or operation matrix.

A pinned-Python #612 edit differential now covers an identified non-author
requester with repository and document read/write/interact access. Rust and
Python both deny the edit without changing the document, and Rust now returns
Python's exact `No access, not author` response body. This is one denial branch;
other edit conditions and the broader #612 operation/permission matrix remain
open. Verify coverage was added for the ignored differential.

A pinned-Python #612 differential also records an ID-zero authorization
divergence: Python's truthiness-based `doc_id` gate returns an item despite an
explicit document `read:none` restriction, while Rust returns `NOT_FOUND`.
Rust deliberately retains the stricter fail-closed behavior; this remains a
documented security divergence, and the broader work/permission matrix stays
open.

The new bidirectional MessagePack work-record regression verifies exact binary
author/identity/signature values and integer document IDs/timestamps across
Python↔Rust storage and production Link response boundaries. It also corrected
Rust's newly generated timestamps to integer seconds, matching frozen Python;
legacy float-valued records remain readable and no data migration is applied.
This closes only that typed-value compatibility seam; #612 remains partial.

A focused #612 malformed-comment differential now confirms that an authorized
array-valued `content` raises in pinned Python's `_work_comment` and returns
`REMOTE_FAIL` / `Remote error`. Rust maps this malformed shape to the same
response; both production handlers leave the document root unchanged and
create no comment file. Only this request shape is covered, so the broader
#612 operation/error matrix remains open.

A separate pinned-Python #612 differential found that `comment` accepts
MessagePack binary `content`, trims Python byte whitespace, and persists the
remaining bytes. Rust now preserves that binary value instead of converting it
to an empty string. The exact production-handler response and persisted bytes
match the frozen reference; other comment shapes and the broader #612 matrix
remain open.

A third focused #612 comment differential omits the `content` field entirely.
The Rust and pinned-Python production handlers both return `INVALID_REQ / Content
is required` without mutating the work root or creating a comment file, and the
Verify workflow now runs this request shape. This does not complete the broader
#612 operation/error matrix.

The forward #610 Resource slice also has new pinned-Python evidence at
`8b29132c`: a sender-side file-like reader raises during a split transfer,
Rust reports terminal inbound failure, and the Python process exits
unsuccessfully with the injected exception and bounded timeout preserved. A
reciprocal Python-initiated in-flight Resource trace now verifies reasoned
inbound failure and Link closure after keepalive loss, followed by a distinct
Link and exact-checksum Resource recovery. This is local mixed-peer evidence
only; broader #610 acceptance and release posture remain separately tracked.
A daemon Resource-completion regression now checks
receipt metadata, peer byte accounting, exactly-once emission, and tracking
cleanup, including suppression of a repeated completion notification. The
timeout-failure receipt path now has the same exactly-once metadata and cleanup
coverage, including peer backoff status. The daemon now logs inbound Resource
progress counters with hash/Link context instead of discarding the progress
event; its focused status-format regression passes. At that point, the remaining
terminal consumer paths had not yet been fully audited; the completed audit is
recorded below. Focused `lxmf-runtime` tests also
confirm `OutboundFailed` and `OutboundCancelled` become distinct SDK transport
errors and cleanup is attempted, without claiming the remaining consumer
matrix. The 2026-09-23 #610 increment aligns Python Resource cancellation
contexts: `RESOURCE_RCL` is an outbound rejection (`OutboundRejected`),
`RESOURCE_ICL` is an inbound remote cancellation (`InboundFailed`), and a
Rust-local outgoing cancel remains `OutboundCancelled`. Pinned-Python,
transport, SDK, daemon receipt, remote-control, and utility-consumer regressions
cover the distinction; later entries below complete the terminal-event
consumer/status audit while retaining unrelated wider fault-matrix limits.

The focused #610 compression regression now exercises the production Resource
path in both directions against pinned Python: compressible input follows the
default compressed path, deterministic incompressible input remains
uncompressed, and the explicit disable option remains uncompressed, all with
exact payload digests. It also verifies compressible and deterministic
incompressible two-segment payloads above `MAX_EFFICIENT_SIZE`, including
assembled digests, logical size, and the final segment's compression flag.
Pinned Python and Rust agree on segment-first accounting and per-segment
compression. A mixed-peer case now composes split transfer, first-segment
metadata, and compression: Python verifies exact assembled content and
metadata, while a focused Rust assertion confirms that first segment's
compressed advertisement; metadata makes the final 15-byte segment correctly
remain uncompressed. A pinned-reference boundary probe found that 64 MiB is the
automatic-compression threshold, not an outbound admission ceiling; the
reader-backed sender now accepts a 64 MiB + 1 source, leaves it uncompressed,
and prepares only its first segment. The exact local Resource regression and
validation record are in the #610 evidence file. No full mixed-peer transfer
at that size has been run, and the broader #610 acceptance matrix remains
open; #610 stays partial.

A pinned-Python split-Resource fault trace now accepts the first segment and
cancels during the second; the Rust sender observes terminal
`OutboundRejected`. This extends cancellation evidence beyond the first part,
but the broader #610 segment/callback matrix remains open.

The daemon consumer now has a deterministic partial-inbound teardown regression:
a test-only packet gate forwards the advertisement and first Resource fragment,
holds later Resource traffic while allowing LinkClose through, and verifies
partial progress followed by one inbound terminal failure, with no completion,
receipt, status transition, or fabricated delivered content. The broader #610
failure/consumer matrix remains open; the identical payload then completes
with exact bytes on a fresh Link after the failed Link is removed.

A separate production-daemon regression now gates a partial inbound Resource,
then cancels it through the peer's public `Transport::cancel_resource` path.
The daemon observes `InboundFailed(remote_cancelled)` with partial progress,
creates no completion, receipt, or delivered content, and accepts a subsequent
exact-payload Resource over the same active Link. The pinned Python
`Resource.cancel()`/`Link.py` callback and ICL-routing behavior is recorded in
the #610 evidence file. At that stage, only this one software consumer path
had been closed; the subsequent full terminal-event audit is recorded below.

The production-daemon Resource retry-exhaustion consumer now verifies a
correlated generic `resource-failed` receipt and tracking cleanup. The event
API does not carry the failure cause, so the daemon no longer fabricates a
timeout diagnosis for every `OutboundFailed`; the LXMF SDK's caller deadline
remains an explicit timeout error and attempts Resource cancellation.

The daemon consumer now also has an end-to-end outbound-completion regression:
the peer returns a real Resource proof and the daemon persists the correlated
completion receipt/status and removes tracking. Together with rejection,
cancellation, timeout, and partial inbound teardown regressions, this covers
positive and selected negative consumer paths without treating an error as
success; the subsequent full terminal-event audit is recorded below.

The #610 terminal-event audit also found and fixed retained split-inbound
bytes on later-segment decode failure and retry exhaustion. Both paths now
publish one failure keyed by the original Resource hash and remove the partial
assembly. Focused manager tests cover both terminal paths, and a daemon
retry-timeout regression confirms there is no completion or receipt and that a
new Resource succeeds on the same Link after cleanup. The full callback/status/
cleanup audit also found and fixed propagation-download waiters that hid inbound
Resource failure behind a request timeout; the terminal-aware waiter now returns
the failure. The sole remaining #610 acceptance item is locally proven and
awaits updated PR #638 checks before its issue checkbox is changed.

A separate pinned-Python Resource fault regression now times out a dropped Link
establishment, reuses the carrier with a fresh production Link ID, and
verifies a successful one-part Resource exchange by digest. Split-transfer
timeout recovery and the broader #610 failure matrix remain open.

The #623 byte-level conformance lane is now executable through
`cargo xtask interop`. It checks exact Python Reticulum/LXMF pins, Python→Rust
packet/LXMF bytes, Rust→Python LXMF bytes, identity/announce/link vectors, and
deliberately malformed packet/MessagePack cases, with a machine-readable
report and Verify artifact. This is a bounded wire gate, not a replacement for
the broader live Resource, fault, restart, multi-hop, hosted, or HIL gates.

The bounded #615 software acceptance is complete at PR #626 head
`b863e1d115395232a41445dbdfe1ccb08ee6abeb` (merged as
`a649f51e9671007c08aeff469877038e2db7a716`): local release-check passed with
the final candidate provenance, hosted PR HIL passed `23/23` cases, the exact
pinned compatibility matrix passed `30/30`, and the Independent and CI gates
also passed. This closes the software acceptance slice only; the broader
forward behavioral contract remains incomplete under its child issues.
Physical, platform, third-party-client, public-network, and long-soak evidence remains
explicitly excluded under #616.

The #614 Windows BLE software increment adds a dedicated `windows-latest` CI
lane for the WinRT-backed resolver and deterministic BLE pairing/runtime tests;
the pairing filter regression also proves that a listed stale address cannot
authorize a different currently scanned device. The lane passed on PR #634 head
`2ded2636`; the hosted HIL and standard checks passed on that head (publish and
peer-lifecycle checks skipped).
A new daemon-binary loopback regression also exercises the production
AutoInterface activation helper, manager channel registration/removal, runtime
task/socket teardown, and restart on the same test-owned ports. It does not
replace the remaining native-interface, broader #614 lifecycle, platform, or
paired-device/hardware evidence and does not promote #614 to complete. A
second regression now covers failed activation after the discovery socket is
bound, asserting daemon-channel rollback and immediate discovery-port reuse.
Pinned Python AutoInterface peer timeout also detaches and tears down each
expired peer interface; Rust's corresponding peer job now removes the peer's
virtual interface and outbound route. A focused regression confirms that
cleanup leaves an unexpired peer intact.
The worker-level BLE EOF recovery slice is also covered in software: the
worker closes the EOF session before reconnecting through a fresh backend and
closes that session on cancellation. Native GATT EOF and physical recovery
remain unverified.
The BLE worker now also observes interface cancellation during startup: a
blocked fake backend verifies the pending setup is dropped, cleanup runs,
and the worker exits; forced task abortion and native GATT cancellation remain
unverified.
A private, worker-scoped backend factory now enables software-only fault
injection through the actual BLE worker loop: withholding `CMD_DETECT` triggers
the configured bounded fallback, a scripted disconnect exercises cleanup and
fresh-backend restart, and cancellation closes the restarted backend. This was
compared with pinned Python `99de23c040d507e3fefca19e87b182302902725d`'s
five-second `ble_detect_timeout`; it is not physical BLE support or device
evidence, and #614 remains partial.
Strict I2P startup now also has one negative fake-SAM daemon-path regression:
a rejected SAM HELLO prevents interface registration and leaves a contextual
startup failure. Two fake-SAM regressions separately cancel outbound setup via
the daemon and interface tokens while the SAM HELLO reply is stalled; both verify
the worker exits and closes its socket. These do not replace destination-
creation/session coverage or real-router/public-network evidence; #614
remain partial.
The Linux PipeInterface lifecycle now has deterministic production-worker and
configured-daemon process evidence: child EOF causes one respawn; a local peer
process echoes a scheduled, HDLC-framed announce with nonzero daemon RX/TX
counters; SIGINT shutdown exits and reaps the peer. A worker-abort regression
also confirms Tokio child `kill_on_drop` terminates the peer when task
cancellation bypasses normal cleanup. This remains Linux software evidence
only; Windows/macOS behavior, independent remote-peer interoperability, and
physical acceptance remain unverified. The PR-level Verify workflow now runs
the smoke and uploads its report/logs; the updated-head rerun is pending.

The Linux UDP runtime now also has a configured daemon loopback trace: a local
peer receives a valid outbound datagram and returns the exact bytes, live daemon
status reports RX/TX counters, and clean shutdown permits a same-port restart.
A focused Linux CI job runs the trace and uploads its report. Along with the
worker cancellation/rebind regression, this covers software packet flow and
restart for the configured UDP unicast path; multicast, multi-host,
cross-platform, mobile, physical, and wider #614 interface evidence remain
open.
The ordinary TCP client now also has a focused loopback regression for packet
ingress after an established carrier stream closes and reconnects: the test
observes the reconnect event, delivers an exact HDLC packet on the replacement
stream, checks live RX-byte status, and verifies clean cancellation. This
closes the software evidence gap for data-plane recovery on a replaced TCP
stream, without claiming Python socket-pair parity, cross-platform behavior,
or completion of the broader #614 family/platform matrix.
The production TCP server now also has a loopback accepted-child regression:
two clients each deliver HDLC packets through the listener, the first child
reports closed after peer EOF, and the listener remains able to accept and
route the second client. This fills a distinct accepted-server software
evidence gap; it does not establish Backbone-specific or cross-platform parity,
and #614 remains partial.

LXMF-rs retains the v0.9.5 SDK-access baseline. The generated inventory records
software-surface parity against Python RNS 1.5.2 at
`ea98db4f53dcf0defc0e71a16e60d28b1229c4e6`. The 1.5 alignment adds bounded
priority ingress queues, early filtering and protocol accounting, in-flight
path-request batching, negotiated Channel/Buffer MDU use, discovery operator
addresses, queue/interface/link telemetry, and medium-bitrate timeout accessors.
The exact upstream-to-Rust disposition is recorded in
[`rns-1.5-delta.md`](rns-1.5-delta.md).

The v0.10.0 baseline is superseded by stable v0.10.1, merged on `main` at
`25a976945cb335dff3be692981151c8741a5fdeb` and published at
[`v0.10.1`](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.10.1). The
maintenance release carries the exact RNS 1.5.2 pin, queue/keepalive/shared-
instance fixes, IFAC/profiling parity surfaces, and owned-buffer Resource
sender equivalent. Platform artifacts, provenance, independent interop, OCI,
performance evidence, and all 17 public crates are published for that immutable
boundary. The performance gate is `pass_with_warnings` with throughput `1.013x`,
CPU `1.010x`, and peak RSS `1.084x` versus the same-runner v0.9.1 baseline; its
sole warning is the documented 13.99% Rust resource-sized message-encode
dispersion.

The project is best described by capability level:

| Capability | Status | Meaning |
| --- | --- | --- |
| Wire compatible | achieved | Core Reticulum packet/identity primitives and LXMF message encodings are implemented and tested. |
| Direct-message interoperable | achieved | Selected bidirectional Rust/Python direct, link, channel, paper, and daemon paths are exercised in CI. |
| Propagation interoperable | achieved | Propagated delivery, complete Python-only `LXMPeer.py` lifecycle coverage, and Python-reference propagation router fetch/download/sync lifecycle coverage are implemented and tested. |
| Operationally substitutable | partial | IFAC carrier-family/support-matrix acceptance, remaining remote utility workflows, and recorded transport-policy differences still prevent unconditional substitution. See the 1.5.4 delta acceptance gates. |
| Python callable inventory coverage | mapped, not a full behavior guarantee | The active 1.5.2 inventory reports 1,857 complete, 0 partial, and 1 provenance-backed not-applicable entry. SDK/RPC advisories preserve those callable counts separately from the forward 1.5.4-dev behavioral checkpoint, currently partial/incomplete with 0 verified of 9 applicable requirements; runtime exclusions and failed differential tests take precedence. |
| ZeroMQ SDK-access parity | achieved in v0.9.5 implementation | Generated classification and daemon-operation inventory live in `sdk-zmq-parity.json`; release evidence must still pass all gates. |
| Independent implementation evidence | published for stable `v0.10.1` | Pinned rns-rs and Reticulum-Go release profiles cover two-node/multi-hop behavior; rns-rs additionally covers mixed/all-Rust five-node chains, routing policy, restart, shared daemon, exact large Resources, and deterministic chaos. Explicit peer divergences remain failures owned by the peer and are allowlisted narrowly by CI. |
| Performance evidence | published for stable `v0.10.1` | Tag workflow [`33254264175`](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/33254264175) passed with the bounded checksummed JSON, HTML, raw evidence, and regression-gate result. The gate is `pass_with_warnings` for one documented 13.99% Rust resource-sized encode dispersion; throughput/CPU/RSS ratios are `1.013x`/`1.010x`/`1.084x`. |

The #608 IFAC software follow-up now also tests wrong-key rejection and
authenticated ingress/egress through Meshtastic tunnel, Weave stream, incoming
I2P accepted-stream workers, AutoInterface peer-data, LoRa streams, RNode
bearers, and RNodeMulti KISS vports. These deterministic tests use software
seams only. A fake backend also drives the actual RNode BLE KISS worker to
prove wrong-key rejection/countering, matching-key admission, and authenticated
egress; this is software fault-injection evidence, not physical BLE
verification. A focused TCP bootstrap regression also verifies that an
out-of-range IFAC size remains visible as a sanitized failed-startup diagnostic
with the accepted size range and without the configured credential marker.
Uncovered carrier families and physical/public-network evidence remain open.
See the [#608 evidence record](../goals/reticulum-reference-parity-605/evidence/608-ifac.md).

The #608 startup diagnostics now retain an IFAC UDP interface when daemon
deserialization rejects its out-of-range carrier port, even when its
whitespace-only credential is valid under Python's non-empty-string rule; a
fixed `list_interfaces` failure record avoids exposing the credential. This is
one carrier-field parse regression only; other startup/configuration errors
and uncovered carrier families remain open.

The independent evidence axis is documented in [`docs/interop`](../interop/README.md).
It does not promote Python parity rows, third-party clients, physical interfaces,
or public-network soak. Pull requests run the bounded rns-rs profile; nightly and
release tiers add both peers, expanded chaos, exact 50 MiB transfers, raw logs,
and standalone JSON/Markdown/HTML artifacts.

The canonical stable performance dataset is
[`docs/performance/v0.10.1.json`](../performance/v0.10.1.json), with its
standalone dashboard at [`docs/performance/v0.10.1.html`](../performance/v0.10.1.html).
The historical v0.10.0 dataset remains available at
[`docs/performance/v0.10.0.json`](../performance/v0.10.0.json).
The v0.10.1 independent interoperability workflow
[`33254264125`](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/33254264125)
passed on the immutable release commit and its public reports are attached to
the [`v0.10.1` release](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.10.1).
The v0.10.1 performance workflow is
[`33254264175`](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/33254264175)
and passed with the four performance assets attached to the public release.

## v0.9.9 Historical Stable Release

`v0.9.9` is the prior stable release. Its immutable tag resolves to
`51fd3beebdace78d6c7f38748c6bcfe452032559`, and its CI, Verify, Release,
independent-interoperability, performance, leader-readiness, and crates.io
publication workflows passed. The
[`v0.9.9` release](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.9.9)
publishes 35 assets spanning host archives, native packages, checksums, SBOMs,
provenance, and standalone interoperability/performance evidence. Stable
release notes are in
[`docs/release-notes-v0.9.9.md`](../release-notes-v0.9.9.md).

The historical v0.10.0 boundary was 1,839 generated entries. The current
RNS 1.5.2 development boundary is 1,858 entries: 1,857 applicable and complete,
zero partial, zero unmapped, and one provenance-backed
not-applicable entry. The published v0.9.9 tag retains its historical 1.4.2
inventory. Physical interfaces, public networks, and third-party clients remain
separate evidence axes described above.

## v0.10.0 Stable Release

The reviewed implementation aligns the complete software-controlled RNS
surface with Python Reticulum 1.5.0 and is merged on `main` at
`e9111b2621afc31329fa403a61696b7a3d8987f1`. The immutable `v0.10.0` tag
resolves to `5436ee715f94f81e18abb0808cfca52fcd7cc9bc`. Its implementation ledger is
[`rns-1.5-delta.md`](rns-1.5-delta.md), its stable release ledger is
[`v0.10.0-release.md`](v0.10.0-release.md), and its release notes are
[`release-notes-v0.10.0.md`](../release-notes-v0.10.0.md). The historical
candidate record remains [`v0.10.0-release-candidate.md`](v0.10.0-release-candidate.md).

The release, independent interoperability, signing, provenance, OCI, crates.io,
and performance workflows are verified for that exact tag. The performance
workflow passed on attempt 3 after two earlier attempts hit distinct transient
loopback port races; the final publication job attached the checksummed JSON,
HTML, raw bundle, and gate checksum. Homebrew is explicitly skipped because its
tap/token is not configured.

## v0.10.1 Stable Release

The RNS 1.5.2 maintenance release is merged on `main` at
`25a976945cb335dff3be692981151c8741a5fdeb`; immutable tag `v0.10.1` and the
[public release](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.10.1)
resolve to that commit. It carries the exact Python Reticulum 1.5.2 reference
(`ea98db4f53dcf0defc0e71a16e60d28b1229c4e6`), the strict 1,858-entry inventory
(1,857 applicable complete, zero partial/unmapped, one not applicable), and
the queue, shared-instance, keepalive, IFAC, profiling, and Resource sender
parity slices described in [`rns-1.5-delta.md`](rns-1.5-delta.md).

PR [#584](https://github.com/FreeTAKTeam/LXMF-rs/pull/584) passed the hosted CI,
Verify/HIL, and independent-interoperability checks before merge. The release
workflow [33254264203](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/33254264203),
crates.io publication workflow
[33255408925](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/33255408925),
and independent interoperability workflow
[33254264125](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/33254264125)
passed; Homebrew was skipped because `HOMEBREW_TAP_TOKEN` is not configured.
The tag-triggered performance comparison [33254264175](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/33254264175)
passed with the documented bounded warning and attached its checksummed JSON,
HTML, raw bundle, and checksum to the release; the gate result is recorded in
the stable release ledger.

## v0.9.9-rc.6 Historical Release Candidate

The final candidate was `v0.9.9-rc.6`, with workspace and publishable crate
version `0.9.9`. It was the RNS 1.4.2 software-parity prerelease: the pinned
Reticulum reference is `b48b96e61676504e0a4e527b33b9a0b4495c6872`, the pinned
LXMF reference is `727830cefda83d9c6e3982b48675425f3f988f9c`, and the generated
strict inventory target is 1,811 total, 1,810 complete, zero partial, and one
not-applicable entry.

This RC reconciles the maintained matrices and release metadata with the
implementation already present on `main`, then exercises the exact local and
tag-triggered release gates. The seven tracked LXMF rows and the generated RNS
callable inventory are complete on the software axis. Physical RNode/RNodeMulti,
Weave, VR-N76, BLE, serial-radio, public-I2P/public-Reticulum, and
third-party-client evidence remains separately tracked and does not become a
hidden implementation partial.

Historical candidate notes are in `docs/release-notes-v0.9.9-rc.6.md`; the exact gate,
artifact, signing, OCI, and performance record is in
`docs/status/v0.9.9-release-candidate.md`.

## v0.9.8 Historical Release

v0.9.8 is a historical stable release over the v0.9.7 baseline. Its release
notes and candidate ledger remain historical records of the exact v0.9.8
boundary, including its original resource-transfer, MTU, propagation, SDK
deadline, lock-scope, metadata, cancellation, and compression evidence.

Resource-layer wire fidelity now includes outbound bz2 auto-compression
matching `Resource.__init__`'s default, completing the existing inbound
decompression path. This is a row-level increment recorded in
`docs/status/reticulum-parity-matrix.md`; no capability status in the table
above changes.

Split-resource receive now strips the metadata block from the first segment
only, matching `Resource.py`'s own asymmetry between the metadata flag (set on
every segment, so the receiver can size the whole transfer) and the
length-delimited block itself (prefixed to segment 1 alone). This is a
row-level increment recorded in `docs/status/reticulum-parity-matrix.md`; no
capability status in the table above changes.

The v0.9.8 release record is not the active stable-release record. Its historical
candidate notes live in `docs/release-notes-v0.9.8.md`; its evidence ledger is
`docs/status/v0.9.8-release-candidate.md`.

## v0.9.6 Stabilization Baseline

v0.9.6 is a patch-level hardening release over the v0.9.5 software-parity
baseline. The RNS 1.4.2 re-pin reopens the software-parity release gate; its
new behavior must be implemented or explicitly deferred before a complete
parity claim can be restored.

Current candidate work includes link-context fan-out through each link's bound
interface, packet-cache-correlated single-destination delivery proofs, real-link
plain-resource routing evidence, and identified-peer propagation behavior.
Transport-disabled runtimes now enforce Python's `enable_transport = false`
contract across known-path Link Requests and established-link transit traffic
without blocking locally hosted destinations.
Fan-out now has additive reporting APIs that distinguish no matching link,
complete delivery to interface queues, and partial packet-build or dispatch
failure. Core and transport `RnsError` values implement the standard Rust error
traits. Packet-ingress workers now stop when their transport receive queue
closes, and the issue-369 scanner rejects ignored channel sends in single-line
and multiline forms as well as mutex-poison branches that discard failure.
Identity and address-hash parsing now rejects malformed or overlong key
material without panic/default substitution, LXMF message-ID encoding has a
fallible path used by protocol/runtime code, policy lookups fail closed, and
database migrations plus persisted JSON reads preserve their actual errors.

The v0.9.6 hardening gate and publication remain historical baseline evidence.
Its release notes and audit are retained for historical comparison while the
current release candidate is tracked above.

The 2026-07-10 integration pass reconciled the outstanding parity branches as
one compatible Rust surface. Reticulum configuration now keeps
`enable_transport` independent from strict `panic_on_interface_error` startup,
and daemon RPC exposes next-hop/interface/first-hop timeout metadata,
`link_count`, blackholed-identity state, and shared-instance status without
collapsing absence into malformed data. LXMF delivery keeps atomic
single-destination policy mutators alongside the broader Python convenience
surface, reuses identified direct backchannels, preserves delivery-trace and
opportunistic packet metadata, and resolves conversation display names from
durable delivery announces even when delivery announces are intentionally not
promoted to propagation peers. Standard delivery announce encoding now has one
shared core helper that preserves the Python-compatible display-name and stamp
slots while placing optional application capability metadata in an extension
slot, so applications do not need daemon-local or callsign-based encoders. The
`rnx` soak harness now discovers delivery
destinations from that durable announce surface, enables transport forwarding
for mesh nodes, and requires full-mesh destination visibility before delivery.
Inbound routing now resolves full-wire packets and resources received over an
outbound LXMF delivery link back to the local delivery destination, which keeps
direct backchannel reuse bidirectional in two-node and multi-hop mesh runs.

## v0.9.5 Complete ZeroMQ SDK and Measured Performance

v0.9.5 keeps software implementation parity separate from transport access.
The release requires the generated 1,665-row SDK-access classification, the
daemon operation inventory, canonical concurrent ROUTER/DEALER transport,
native async events, typed RNS/LXMF control traits, five-node mesh and soak
evidence, and generated performance documentation from pinned Python revisions.

The SDK contract release is additive `v2.6`; schema namespace `v2`, protocol
version `2`, and v2.5 request compatibility remain unchanged. Pure wire and
cryptography helpers remain local Rust APIs.

## PUSH/PULL response stabilization (#657)

The compatibility reply path reuses successful sockets with explicit SDK response
socket generations, bounded to 32 connections across active and idle ownership. Legacy clients
keep request-scoped replies, and optional named-envelope fields preserve Rust
protocol-v1 compatibility. Connect/send stage counters and a bounded retained
failure record expose delivery failures separately from RPC execution.
Local regressions cover repeated replies, replacement at the same endpoint,
legacy framing, timeout isolation and joined shutdown. The change does not retry
ordinary announce mutations or increase deadlines. Production attribution and the
multi-hour constrained memory-plus-swap gate remain open; see
`docs/issue-657-investigation.md`.

## v1.0 human and equipment boundary

Physical RNode/RNodeMulti, Weave, VR-N76, BLE/serial/radio validation, public
I2P/network soak, third-party clients, manual mobile/operator workflows, and
interactive signing ceremonies are explicitly deferred to v1.0. Until then
they remain hardware-unverified or human-validation targets and are not v0.9.5
release blockers.

## Issue #605 pinned 1.5.4-dev feature update

Issue #605 is closed. The repository's current release posture remains
anchored to the RNS 1.5.2 baseline above. The #605 feature-update target was
the immutable RNS 1.5.4-dev
development revision `99de23c040d507e3fefca19e87b182302902725d`. The target is
recorded in the canonical `[parity_target]` section of
`tools/interop/independent-implementations.toml`; changing it requires a
reviewed reference update and a regenerated delta ledger.

The identified feature delta is integrated on the combined mainline: HDLC
framing, RNode BLE lifecycle/Windows paired-device selection, and rngit media,
page, permission-refresh, and work-transition changes. Focused Rust tests,
pinned-Python interop, and normal CI provide software evidence. The short
reconciliation in [`rns-1.5.4-delta.md`](rns-1.5.4-delta.md) records the
completed #605 scope; inherited gaps below remain linked follow-ups, not grounds
to reopen it. The 1.5.2 release baseline is unchanged.

The callable inventory is now treated as historical navigation evidence for the
active release, not as proof of forward behavioral parity. The generated
`docs/status/python-surface-parity.json` carries a machine-checked behavioral
contract covering issues #607–#616. Its current status is `incomplete`: each
requirement names the exact reference path/commit, Rust owner, planned test
command, evidence artifact, implementation status, and evidence status. The
candidate inventory intentionally demotes inherited mappings to provisional
`partial` until behavior is exercised.

The forward ledger is [`docs/status/rns-1.5.4-delta.md`](rns-1.5.4-delta.md).
Closing #605's feature update did not certify full Reticulum parity,
promote a new release baseline, or close the inherited behavioral contract.
Physical, platform, third-party-client, public-network, and soak evidence
remain a separate operational axis under #616.

## v0.9.0 Full Software-Parity Baseline

The v0.9.0 release criterion was zero partial or unmapped entries in the
generated pinned-Python surface manifest. The scope is the full public
Reticulum and LXMF software surface, official utilities, and idiomatic Rust
equivalents. `docs/status/python-surface-parity.json` is generated from the
pinned references and `docs/status/python-surface-mapping.json`; CI rejects
stale or unmapped entries.

The RNS 1.2.2 baseline recorded **1,664 implementation-complete, 0 partial,
and 1 provenance-backed not-applicable entry across 1,665 entries**. The
current RNS 1.5.2 inventory records **1,857 implementation-complete, 0
partial, and 1 provenance-backed not-applicable entry across 1,858 entries**.
Documentation CI checks inventory drift; the release gate continues to require
zero partial entries. SDK negotiation and daemon runtime status expose this as
an advisory consumer orientation with separate overall, Reticulum, and LXMF
checkpoints; capability negotiation and runtime feature checks remain
authoritative for behavior.

Implementation and evidence are independent. Hardware-capable interfaces may
reach `implementation=complete` with deterministic simulation while retaining
`evidence=hardware-unverified`. The release does not claim physical-device,
public-network, or third-party-client validation. Daemon consumers continue to
use `ZmqPipelineBackendClient`; embedded hosts use
`lxmf-runtime::InProcessBackend`, both through the same `SdkBackend` contract.

Scoped release evidence is split as follows:

| Evidence slice | Release use | Acceptance boundary |
| --- | --- | --- |
| LXMF send/receive | Proves typed SDK delivery, receipt/status, history, inbound event, paper, and propagation-control behavior exercised through `ZmqPipelineBackendClient`. | Software and pinned Python-reference evidence support only the named scenario and mapped manifest entries. |
| Carrier attach/announce software | Proves daemon/runtime interface attach, local shared-instance attach, AutoInterface carrier lifecycle, I2P fake-SAM or real-SAM attach, and announce/path fanout where the carrier is software-controlled. | Supports interface readiness for the implemented software carriers only; it does not claim broad physical-network parity. |
| Optional HIL | Adds confidence for RNode, RNodeMulti, Weave, VR-N76, BLE, and prepared-host carrier/device combinations. | Useful release evidence, but optional for the v0.9.0 software-parity release and tracked independently from implementation status. |

## Strong Areas

### Reticulum

- Identity, destination, packet, cryptography, link, resource, and buffer
  behavior are the strongest RNS areas.
- Link establishment, proof validation, interface binding, watchdog timing,
  teardown, receipts, and resource lifecycle have active regression coverage.
- Resource fragment requests now scope hashmap exhaustion to the current
  request window and gate on an outstanding update, matching
  `Resource.request_next`/`waiting_for_hmu`. Before this, a receiver signalled
  exhaustion on every round for any resource larger than one hashmap segment,
  which walks the Python sender's `receiver_min_consecutive_height` serving
  window past the fragments being requested; measured against a real NomadNet
  node, a 46 MB transfer stopped after 8 of 2260 fragments and timed out,
  where it now completes segment after segment. `RNS/Resource.py` is
  reclassified `partial` on the back of this.
- Resource fragment scheduling is now adaptive on Python's own ladder: the
  window grows per clean round and shrinks per failed one, with a ceiling
  that steps between the slow, very-slow and fast maxima on measured rate.
  Measured against a real NomadNet node, the same 46 MB fetch runs at 234
  fragments/s where a fixed window of 4 managed 84.
- The #610 sender regression now advances the receiver-minimum serving anchor
  at a deterministic hashmap boundary, decodes the resulting global hashmap
  segment, and checks the exclusive lower/upper collision-guard window edges
  against the pinned `Resource.py` formula. The broader #610 contract remains
  partial.
- Candidate `e0d7249035a51b668ec88b9ce193b3fe0f3fc8e7` records exact 50 MiB
  pinned-Python Resource transfers in both directions with Linux high-water
  RSS values under a fixed 512 MiB per-process release-profile budget. This
  closes the local mixed-peer memory-evidence gap. PR `Verify` now runs pinned-
  Python Resource timeout/failure/recovery traces in both initiation
  directions. A local daemon-consumer test now checks Resource-completion
  receipt metadata and cleanup; broader timeout/reconnect, callback, hosted,
  physical, and public-network coverage remain open.
- Re-ran both exact 50 MiB pinned-Python Resource directions at PR #630 head
  `0d9b5dd6ee87b0529b37e4ec4f40f14d74faffbe`: both SHA-256 digests matched,
  with Rust/Python peak RSS of 20,504/105,328 KiB (Rust reader -> Python) and
  110,432/249,400 KiB (Python -> Rust), each below the 512 MiB per-process
  budget. See `evidence/610-resource.md`; broader consumer and timeout gaps
  remain open.
- `Transport::send_response` now mirrors pinned `Link.handle_request`
  selection: the packed `[request_id, response]` envelope uses a Response
  packet at or below negotiated MDU and a response Resource above it; a
  metadata-bearing file response always uses Resource. Production mixed-peer
  tests cover clearly-small, oversized, and metadata-bearing responses in both
  directions with exact response content and digest checks. A production
  mixed-peer differential also verifies packet selection at `mdu - 1` and
  `mdu`, and Resource selection at `mdu + 1`, against the peer's negotiated
  MDU. Note the request-id asymmetry — a packet-borne request has no id field,
  so the responder derives one from the packet hash.
- Cached remote path responses now keep the cached announce payload while
  stamping the direct response packet as `PATH_RESPONSE`, aligning another
  Python announce/path discovery edge policy.
- Known-path `PATH_RESPONSE` work now preempts any due ordinary announce for
  the same destination and then releases the ordinary announce on the next
  retransmission drain, matching Python's `held_announces` edge ordering; this
  is now covered by both a deterministic announce-table regression and a
  harness-dispatchable local transport-policy evidence case.
- Unknown path requests now retain the requesting interface while recursive
  discovery runs, then send an immediate direct `PATH_RESPONSE` when a matching
  announce arrives, matching Python's waiting discovery request behavior.
- Matching announces now also consume waiting unknown-path discovery requesters
  and release the requester interface's recursive discovery capacity for later
  unknown-path requests.
- Recursive path requests now obey Python's interface announce pacing gates:
  queued announces or an active announce cap block the request, while a
  recursive request admitted by the gate advances the next allowed
  announce/path slot.
- Per-interface paced announce queues now use the pinned Python 1.5.4 limit of
  4,096 entries. A pinned-source differential and production interface test
  verify the 4,096th queued announce is accepted and the next unique announce
  is rejected; this establishes queue capacity only, not all announce
  deduplication or pacing behavior.
- Interfaces whose config sets no `bitrate` now pace announces at the RNS 1.5.2
  `BITRATE_GUESS` for their kind instead of the 62.5 kbit/s base default:
  TCP client/server, UDP and Auto 10 Mbit/s, Backbone 100 Mbit/s, Pipe
  1 Mbit/s, I2P 256 kbit/s, Weave 250 kbit/s, KISS/AX.25 KISS 1,200 bit/s
  (Local is pacing-exempt). Serial (baud), RNode/LoRa (radio parameters) and
  Rust-only kinds keep 62.5 kbit/s. Startup and hot-apply share one mapping;
  spawned children inherit it; explicit `bitrate`/`announce_cap` still win.
  Queued announces now expire after Python's 3 hours (was 24 hours), and one
  paced broadcast is stored once and shared by every interface queue it lands
  in instead of being copied per interface; `announce_queue_estimated_bytes`
  counts each shared message once. Queue release no longer sends at most one
  announce per interface per 1 s retransmit tick: each tick releases what the
  interface's rate allowed since its last pacing deadline (Python re-arms a
  timer for exactly `wait_time`), with idle credit capped at one tick and the
  batch stopped at a full tx channel so announces stay queued instead of being
  dropped. Focused unit regressions only; production queue/memory effect is
  not yet measured.
- Path-request duplicate/throttle state now has bounded software coverage:
  inbound duplicate request suppression is scoped by destination, requesting
  transport, request tag, and ingress interface and expires after the request
  timeout; local path-response suppression is scoped by destination, requesting
  transport, request tag, and egress interface; and recursive discovery capacity
  is tracked per source interface and released after the request timeout. This
  is path-request policy evidence only, not a full transport-runtime parity
  claim.
- Unknown recursive path discovery now follows Python's `DISCOVER_PATHS_FOR`
  interface-mode gate: only access-point, gateway, and roaming interfaces
  forward unknown-path discovery, while full, point-to-point, and boundary
  interfaces do not retain waiting discovery requesters.
- Incoming announces now retain Python's random-blob emission time for path
  replacement: duplicate/stale blobs are ignored, fresh same-hop or better
  announces can refresh known routes, and expired or newer higher-hop announces
  can replace the active path in software-only transport tests.
- Never-activated outbound links now trigger Python-style path rediscovery:
  the stale path is expired, rediscovery requests are throttled by the
  `PATH_REQUEST_MI` window, and shared-instance clients leave rediscovery to
  the shared instance.
- A pending outbound link is now closed once it outlives an establishment
  timeout sized the way `RNS.Link.__init__` sizes it: the first hop's own
  timeout plus `ESTABLISHMENT_TIMEOUT_PER_HOP` (6 seconds) for every hop to the
  destination, from the `NextHopMetrics::first_hop_timeout` the path table
  already carried. That is what lets a link that never came up reach the
  rediscovery handling above, which a caller previously had to trigger by
  closing the link by hand; before it, the link request was repeated every
  `INTERVAL_OUTPUT_LINK_REPEAT` for the life of the process. Inside the timeout
  the request is still repeated as before, and a repeat does not restart the
  clock, while an explicit restart or a request from a state the link had left
  begins a new attempt with a fresh one. Python's `teardown_reason = TIMEOUT` is
  not yet surfaced to callers as a distinct close reason.
- A delivery-proof receipt handler can be installed through a shared
  `Transport`. `set_receipt_handler` took `&mut self`, which bought nothing
  because the handler it installs lives behind the transport's own lock, and
  cost the case that matters: a `Transport` is held as an `Arc` by the time a
  client is ready to install one, so through `&mut self` such a transport could
  never receive delivery proofs. It takes `&self` now, and callers that held a
  `mut` binding only for it lose the `mut`.
- Routed link-table proof timeouts now model Python's unresponsive-path
  exception: one-hop or topology-change routes are marked unresponsive,
  rediscovery requests avoid the ingress interface, and equal-timebase
  higher-hop announces can replace the unresponsive path.
- Intermediate-hop `LINKREQUEST` forwarding now rewrites existing configured
  software link MTU signalling by preserving mode bits and clamping to the
  software ingress/next-hop interface MTU ceiling, while Python-default
  500-byte signalling and un-signalled requests remain unmodified; this now
  has harness-dispatchable local transport-policy evidence.
- Known-path requests on roaming interfaces also suppress direct path answers
  when the learned next-hop iface is the same roaming iface, matching Python's
  loop-avoidance behavior; this now has harness-dispatchable local
  transport-policy evidence alongside the focused transport regression.
- Roaming-interface known-path responses that are not same-interface loops now
  wait Python's extra roaming grace before answering, keeping opportunistic
  path discovery from racing roaming peers too aggressively; this now has
  harness-dispatchable local transport-policy evidence at the transport
  boundary.
- Pending ordinary announce rebroadcasts now complete early when a later
  incoming transport announce proves the rebroadcast has already been passed
  onward, while retaining cached announce material for known-path responses.
- A remote announce with no next-hop interface on file is now blocked on every
  outgoing interface mode, matching the rung `Transport.py`'s per-interface
  announce ladder opens with ("Blocking announce broadcast on <iface> since next
  hop interface doesn't exist"). Only roaming and boundary rejected a missing
  next hop before, and they did it as a side effect of matching `Some(..)`, so
  the other four modes carried it. The rung is scoped to remote announces: a
  destination this node owns has no next hop by definition and stays
  announceable.
- Transport announce rebroadcasts now have deterministic handler-boundary
  and local transport-policy evidence that the learned next-hop interface mode
  drives Python-style outgoing mode policy, including access-point suppression
  and roaming/boundary loop avoidance.
- Per-interface `announces_from_internal` and `announces_to_internal` now reach
  that decision, matching `Interface.py:122-123` and the reads at
  `Transport.py:1417` and `Transport.py:1430`. An interface that opts out of
  `announces_from_internal` refuses a remote announce whose next hop is an
  internal-mode interface, and an internal-mode interface refuses one that
  reached this node over a boundary unless that boundary sets
  `announces_to_internal`. Both keys parse from an interface's own config and
  arrive in `InterfaceSharedConfig` on the startup and hot-apply routes, and
  applying shared config to a live interface reaches the virtual children
  already registered on it, so a discovered peer carries the new policy without
  being recreated.
- Announce-rate target rebroadcast suppression now has harness-dispatchable
  local transport-policy evidence that rapid repeats are allowed through the
  configured grace window, then suppressed until the target interval reopens.
- Unknown-announce ingress limiting now has harness-dispatchable local
  transport-policy evidence for Python-style per-interface holding and
  lowest-hop release, so bursty unknown announce traffic on one ingress no
  longer stands in for all interfaces in the parity matrix.
- A node that will not retransmit no longer files the announces it hears into
  the retransmission queue, matching `Transport.py:2267`'s
  `(transport_enabled() or is_from_local_client) and context != PATH_RESPONSE`
  guard on the `announce_table` insert. Those announces are cached rather than
  dropped, because this crate rebuilds a path entry's announce packet from the
  announce table when persisting where Python stores a packet hash. A cached
  announce that supersedes a queued one refreshes it in place, so persistence
  and later path responses read the announce the path table accepted, and
  refreshing a destination the cache already holds no longer evicts an
  unrelated one. Measured against a public hub over six minutes, the queue grew
  14 -> 317 and never decremented; it now stays at 0 while the bounded cache
holds the same routes. The local-client implementation now applies Python's
immediate single-retransmit timing (`retransmit_timeout = now`,
`retries = PATHFINDER_R`). A pinned-Python differential through production
announce ingress confirms the parent-interface predicate: ordinary, shared-
owner, and ordinary-child announces are cached, while accepted and virtual
children of a shared owner enter the local-client retry queue. The existing
predicate required no production change; this focused classification evidence
does not complete #609. A further production LinkRequest regression now matches
the pinned `Transport._inbound` rule for shared local children targeting a
known remote destination with transport policy both enabled and disabled: each
packet is sent once as a direct next-hop frame and is not fanned out to sibling
clients. This does not establish the remaining packet-class or recovery matrix.
Pinned shared-instance evidence currently covers TCP/Unix
attachment and announce fan-out, plus a pinned Python TCP application trace
that exchanges LXMF messages in both directions before and after Rust daemon
restart while preserving the delivery identity. A two-carrier Python Channel
trace now also duplicates a real application frame and observes one endpoint
delivery through the forwarding path. A companion trace closes that
application link, establishes a fresh Python link over the same two carriers,
and observes one delivery on each link. Another fault-injected pinned-Python
trace duplicates the first link-request proof at the endpoint carrier and
asserts the Rust forwarding path emits it only once to the client; PR Verify
runs this regression against the frozen target. A transport save/restart regression
now verifies a newer cached path response supersedes scheduled announce state
without being requeued after restore. A real-socket TCP carrier regression
also proves redial preserves interface identity and resumes bidirectional
HDLC packet traffic. A two-peer pinned-Python shared-instance test also
exchanges LXMF in both directions, injects a one-shot drop on the first
opportunistic LXMF data packet, replaces the Rust daemon while that message
remains queued, and verifies a matching retry packet traverses the replacement
relay and is delivered exactly once; fresh RNS links and raw packets then pass
in both directions. A focused Python/Rust process regression now verifies the
pinned `LXMRouter` delivered-ID cache remains a `has_message()` hit after a
graceful Python process restart with stable identity/storage, while new
messages complete in both directions and the Rust sender reaches `delivered`.
It does not replay the old packet, and Python `pending_outbound` is not a
reference persistence contract. The original two-relay post-restart trace passed
three consecutive local runs after the relay records the shared-owner handoff
and forwards its `LinkRequestProof` only on that exact interface when the
destination identity is unavailable; ordinary transit proofs still require
destination-identity validation. Initial readiness-barrier runs passed seven
times, but a later replay still timed out at 50% after receipt. The final
condition barrier is limited to establishing B-to-A readiness before reverse
delivery; three consecutive exact-reference reruns pass, with hosted HIL
confirmation pending. The expanded recovery test also verifies fresh
Resource delivery with exact size/digest/metadata in both directions. A
separate isolated pinned-Python test now verifies that an in-flight large
DIRECT LXMF Resource is retried exactly once with a new Link and Resource after
upstream restart. A new isolated pinned-Python production-path test also queues
one DIRECT LXMF message while the upstream Rust relay is stopped, clears route
state, restarts the relay, and verifies one exact-payload receipt plus terminal
`delivered` status. Deeper relay replacement and broader multi-hop
packet/proof/link duplicate cases remain open.
Cached path-table restore now also checks the identity recovered from the
cached announce against transport blackhole policy before installing the route;
a production save/blackhole/restore regression reports one skipped row and no
restored path, matching the pinned Python startup predicate. A mixed pinned-Python
link-establishment timeout trace now proves pending cleanup after the path is
available; the two-carrier split Resource trace covers the multi-hop Resource
direction.
- The ordinary single-destination `Proof` duplicate class is now covered via
  production ingress: first copy admitted, exact replay rejected, matching the
  pinned Python generic hash-list filter. The ignored differential passed at
  exact Reticulum `99de23c040d507e3fefca19e87b182302902725d`; this is one
  narrow class only and the broader #609 matrix remains open. See
  `evidence/609-transport-local-shared.md`.
- Local-hop non-announce Plain and Group packets now bypass packet-hash
  duplicate suppression, matching the pinned `Transport.packet_filter()` early
  return after wrong-transport identity rejection (except on shared-instance
  attachments). Production-ingress regressions and pinned-Python differential
  cover repeated copies and mismatched transport IDs for both classes.
  Transported packets and invalid announces remain rejected earlier; other
  production duplicate/routing combinations and broad #609 acceptance remain
  open; native cache rotation/size now has the separate evidence noted above. See `evidence/609-transport-local-shared.md`.
- Restored Reticulum path-table announces are now cache-only lookup material at
  startup, not fresh rebroadcast work, while still serving known-path response
  requests from the restored cache.
- `reticulumd` bootstrap now has software evidence that restored Python-format
  path-cache material is visible through daemon `path_status` and already-known
  `request_path` RPC after restart, that restored cached-announce identity keys
  are persisted for daemon announce-identity lookup, and daemon status reports
  `_runtime.reticulum.path_table_restore.status` as `ok` or `error` so corrupt
  `destination_table` state remains observable without making startup fatal.
  The same daemon status payload now exposes
  `_runtime.reticulum.path_table_restore.skipped` counters for per-reason
  active/tunnel restore skips, including unmapped interfaces, expired rows,
  missing or invalid cached announces, mismatched cached destinations, duplicate
  tunnel packet hashes, and identity conflicts.
- Reticulum path-table persistence now writes only routes with cached announce
  material and restore hardens Python-format active and tunnel path-table rows
  by ignoring stale/expired path rows, so restart bootstrap cannot revive
  resolver routes without usable identity/cache material.
- Graceful `reticulumd` shutdown now forces a final Reticulum path-table
  persistence pass, so recently learned announce/path state does not rely on
  the debounce worker firing before process exit.
- Reticulum path-table restore now treats active and tunnel path-table rows
  with missing cached announce files, active and tunnel path-table rows with
  malformed cached announce files, and active/tunnel rows whose cached announce
  belongs to a different destination as unusable rows instead of aborting the
  whole restore; `reticulumd` bootstrap/status tests now cover the missing
  active/tunnel cached-announce rows alongside the existing malformed-cache
  daemon evidence.
  Malformed `destination_table` and `tunnels` files remain observable daemon
  restore errors.
- Shared-instance clients skip local Reticulum path-table save and restore
  work, matching Python's shared-instance bootstrap/persistence boundary.
- Tunnel-only restored announces are retained as cache material so paths
  restored on tunnel reappearance can answer later known-path requests, and
  tunnel path restore now carries Python-format random-blob windows while
  respecting active-path freshness, hop count, and expiry before replacing a
  route, including explicit evidence for both preserving a fresher active route
  and replacing it with fresher restored tunnel state.
- `reticulumd` supports TCP client/server, including Python-style
  TCP-over-I2P `i2p_tunneled` socket tuning for outbound clients and accepted
  server streams and Python-style `fixed_mtu` falsey/default and Reticulum
  MTU lower-bound validation, TCP/Backbone listener `SO_REUSEADDR` parity,
  Backbone TCP/HDLC listener/client compatibility with Backbone MTU defaults
  and Reticulum-style Backbone socket tuning
  (`TCP_NODELAY`, Linux/Android keepalive probes, and TCP user timeout) plus
  Backbone-only HDLC stream liveness keepalives, stale detection, and
  read-timeout reconnects, local slow-reader HDLC tx backpressure evidence
  paired with Python selector/epoll and live Python Reticulum
  `BackboneClientInterface` slow-reader probes in the pinned Python interop
  workflow, and live Rust/Python Backbone channel, link-data,
  request/response, and resource roundtrips in both directions over Python
  `BackboneInterface`/`BackboneClientInterface` against the pinned reference,
  TCP/Backbone client reconnect tunnel re-synthesis, TCP/Backbone listener
  daemon/RPC runtime status with accept counters and latest accepted stream
  snapshots, Python `BackboneInterface` `remote` alias
  parse-to-bootstrap/status coverage as `backbone_client`, LocalInterface
  TCP-loopback plus Unix filesystem
  and Linux/Android abstract AF_UNIX shared-instance listener/client-attach
  compatibility, including Unix client-attach reconnect after startup failures
  or later disconnects and TCP/Unix attach reconnect signals that
  re-synthesize tunnel state, Python-style global `[reticulum] share_instance`
  synthesis when no explicit local shared-instance interface is configured,
  implicit shared local TCP listener coexistence with configured TCP/Backbone
  listeners through a sidecar startup path,
  Python-style `force_shared_instance_bitrate` stream pacing, plus
  shared-instance one-hop transport wrapping, and `status`/`daemon_status_ex`
  now report Reticulum shared-instance mode, flags, endpoint, and interface
  name for active server, attached client, and disabled states,
  LocalInterface TCP and Unix shared-instance software smoke coverage for
  strict startup, TCP listener/attach status, filesystem Unix listener startup,
  Linux abstract Unix listener/client attach, Python local MTU, bitrate alias
  reporting, and `rnstatus-rs` JSON/human output, plus pinned Python Reticulum
  shared-instance attach and exact bidirectional Python announce-payload
  evidence over TCP and Linux abstract Unix sockets; the process smoke observes TCP and Unix
  client teardown on daemon SIGINT and successful status/client-count recovery
  after restart for both transports. This is one Linux software lifecycle
  increment, not daemon application-level packet consumption, broad application-traffic, physical-interface, or platform evidence. The Reticulum interface parity
  audit records
  LocalInterface #384 evidence under
  `target/reticulum-interface-parity-audit/report.json` with
  `evidence_scope = "reticulum_interfaces_384_385_parity_audit"` and optional
  `RNODE_HIL_ARTIFACT_MANIFEST` verification for
  `schema = "reticulum_interface_hil_matrix_artifacts.v1"` matrix artifacts,
  Pipe subprocess HDLC with a software fake-subprocess smoke for strict daemon
  startup and refreshed `rnstatus-rs` JSON/human runtime status, UDP
  unicast/multicast plus
  Python-style UDP `device` broadcast-address defaults, IPv4 broadcast socket
  sends, shared-`port` forward fallback semantics, and a software loopback
  smoke for strict startup, bind status, and receive-side decode telemetry,
  serial, KISS, AX.25
  KISS with Android-style beacon alias compatibility plus a software fake-PTY
  smoke for serial KISS/AX.25 KISS startup frames, READY handling, and
  `rnstatus-rs` reporting, Python
  `TCPClientInterface` `kiss_framing = true` parse-to-bootstrap/status
  coverage as `kiss_tcp_client` plus a software fake-TCP smoke for KISS TCP
  startup frames, READY handling, and `rnstatus-rs` reporting, AutoInterface with
  Python-style multicast address type fallback, polling adopted-address
  reconciliation, adopted-interface add/remove/change diff planning,
  daemon-side add/remove lifecycle application for active AutoInterface
  runtimes, supervised discovery receive loops, and supervised link-local
  data-listener restart with tracked replacement shutdown, LoRa/RNode,
  feature-gated RNode BLE, feature-gated VR-N76 KISS-over-BLE, and the
  in-progress shared serial/TCP RNodeMulti baseline with nested vport virtual
  children, a shared-serial Weave WDCL/HDLC endpoint baseline, and an
  outbound I2P SAM peer baseline, plus a deterministic fake-SAM regression for
  connectable-listener recovery after the router reports an expired STREAM
  session. This exercises the production accept loop through session
  recreation and incoming-peer registration only; the broader I2P and #614
  interface-family matrix remains partial. Enabled unknown interface kinds
  remain parseable for operator visibility but are covered as explicit failed
  startup records with `unsupported interface kind` runtime metadata.
- Meshtastic tunnel support includes the reference `RETICULUM_TUNNEL_APP`
  chunk metadata, modem-preset pacing, missing-chunk requests,
  node/destination route learning, an injectable bearer handle, daemon TOML
  startup, runtime status refresh, and deterministic loopback lifecycle
  simulation. Native device evidence remains explicitly hardware-unverified.
  Configuration and integration guidance lives in
  `docs/interfaces/meshtastic.md`.
- RNodeMultiInterface has a transport-side vport slice: a single serial or TCP
  RNode endpoint can host nested subinterfaces, select virtual ports with KISS
  `CMD_SEL_INT`, route direct sends to the matching virtual child, and fan out
  broadcasts to children that remain marked outgoing. Startup probe validation
  covers detect, firmware `>= 1.74`, platform, MCU, `CMD_INTERFACES`
  discovery, and configured vports reported by the hardware. Parent-level
  Python `id_callsign`/`id_interval` beacons are carried into the transport and
  fan out as raw callsign data on outgoing subinterfaces after first traffic.
  Runtime status bookkeeping applies selected-vport radio command/status
  responses to the matching child status record, and daemon/RPC snapshots
  refresh the `_runtime.rnode_multi.radio_status` schema from the
  transport-side runtime handle, including stream/probe state, last error
  reporting for absent or failing hardware, accepted or partial startup-probe
  firmware/platform/MCU/interface metadata from non-cancelled probe attempts,
  and the ordinary RNode radio-status fields for each vport. Daemon/RPC can
  queue safe RNode management commands
  through the parent interface with explicit configured child `vport`
  validation; the transport writes `CMD_SEL_INT` before each queued management
  command frame. Software fake-TCP and fake-PTY smokes now exercise strict
  daemon startup, startup-probe status refresh, `rnstatus-rs` JSON/human output,
  and `rnodeconf-rs` vport blink dispatch through the real TCP and serial PTY
  parent paths without hardware, while their reports record
  `software_fake_tcp_rnode_multi` and `software_fake_pty_rnode_multi` evidence
  scopes with product-boundary notes. Display-capable ESP32/NRF52 devices get Python-style
  external-framebuffer disable during teardown before per-vport radio-off and
  leave-host payload `0xff` frames. Clean stream EOF and software stop now
  report `stream_state = "closed"` without masking read/write/probe failure
  states or `last_error`. In strict startup mode, the daemon
  preflights the configured serial port or TCP endpoint and fails closed before
  registering RNodeMulti management targets if the parent endpoint is
  unavailable. Prepared-host reports explicitly mark their scope as
  `prepared_host_single_device_vport_probe`, proving one configured endpoint
  and vport set without claiming broad production parity across device,
  firmware, and radio combinations.
- Ordinary serial/TCP and feature-gated BLE RNodeInterface status now refreshes
  the transport-side RNode probe/radio state into daemon/RPC
  `_runtime.lora.rnode_status`; compact `rnstatus-rs` output summarizes
  bearer, online/detected state, firmware, radio configuration, counters,
  battery, hardware errors, and last command error. Python `RNodeInterface`
  alias configs now have parse-to-bootstrap/status coverage as `lora` with
  `_runtime.lora.rnode_status`. An opt-in prepared-host
  smoke harness records serial/TCP/BLE RNode lifecycle evidence under
  `target/rnode-hil/` with bearer-scoped `evidence_scope` values for serial,
  TCP/Wi-Fi, and BLE prepared endpoints; that same prepared-host gate now
  dispatches safe `rnodeconf-rs query-radio-state` and `blink` management
  commands through the live daemon binding, records their queued JSON results,
  and captures a post-management status snapshot that must remain online,
  radio-on, and command-error free. The transport-side serial/TCP LoRa status
  now also reports native safe-management metadata for SDK/daemon consumers:
  supported safe commands, guarded persistent/destructive command boundaries,
  queue depth/capacity/closed state, accepted and failed operation counters,
  the last queued or failed operation ID/command/state, and the last
  management error. A software-only RNode BLE smoke records
  `evidence_scope = "software_rnode_ble_fallback_management"` under
  `target/rnode-ble-software-smoke/` for feature-gated fallback, command-monitor,
  management dispatch, outbound RNode BLE MTU rejection and MTU-sized transmit,
  `reticulumd` daemon `RnodeBle` management bridge dispatch, `rnodeconf-rs`
  extended management command-to-RPC coverage, persistent/destructive CLI guard
  enforcement, and shared closed-queue cleanup regressions. A fake TCP RNode smoke records
  `evidence_scope = "software_fake_tcp_rnode_prepared_host_management"` by
  running the ordinary prepared-host path against a deterministic local KISS TCP
  peer and verifying startup, radio configuration, radio-state query, and blink
  management frames reached the peer. The Reticulum interface parity audit
  combines RNode BLE #385 software evidence with serial, TCP/Wi-Fi, and BLE prepared-host RNode hardware reports before allowing a strict full-parity
  pass; `tools/scripts/reticulum-interface-hil-matrix.sh` collects those three
  bearer reports under `target/rnode-hil/matrix/` and writes
  `target/reticulum-interface-hil-matrix/report.json` with
  `evidence_scope = "reticulum_interfaces_384_385_hil_matrix"` plus
  `target/reticulum-interface-hil-matrix/artifact-manifest.json` with SHA-256
  digests. Nightly HIL
  exposes the same path through the `reticulum-interface-matrix` profile, and
  strict reports must include endpoint,
  bearer, firmware, platform, MCU identity, and capture provenance fields.
  Display-capable BLE
  RNode shutdown now disables the external framebuffer before radio-off/leave
  frames. Android configured RNode BLE reconnect now excludes the failed
  configured peripheral from the fallback scan, while still allowing alias and
  service-UUID fallback matches with stable log context. Serial/TCP RNode streams now expose a
  transport-local management dispatch handle that writes
  pre-encoded KISS command frames through the live KISS runtime; feature-gated
  BLE RNode streams expose the same management dispatch through the Nordic UART
  write path with BLE chunking. The first covered operations are radio-state
  query and blink indication, backed by duplex/mock tests, daemon
  `rnode_management` RPC dispatch, reticulumd bridge dispatch tests,
  `rnodeconf-rs` mock-RPC CLI tests, and prepared-host safe-management
  dispatch artifacts when the serial/TCP/BLE HIL gate is enabled. The
  daemon/tool path now also queues safe
  config/ROM read, display, NeoPixel, and interference-avoidance controls.
  Daemon RPC and `rnodeconf-rs` also queue guarded persistent/destructive RNode
  controls for Bluetooth, config save/delete, ROM write/wipe, hard reset,
  firmware metadata, and Wi-Fi settings, with explicit persistent/destructive
  confirmation params.
  Frame-level helpers exist for Bluetooth control,
  display/NeoPixel controls, interference-avoidance control, Wi-Fi settings,
  config save/delete, firmware-update metadata, and ROM/EEPROM read/write/wipe
  requests.
  `LoraConfig::rom_read_frame` asks an RNode for its EEPROM and
  `LoraConfig::parse_stored_config` now reads the answer, so a caller wanting
  to know what a radio is already set to no longer transcribes `rnodeconf`'s
  `ROM.ADDR_CONF_*` layout itself. This matters because the connect path
  applies `radio_config_frames` unconditionally: without reading first, a
  client reprograms whatever it finds. The result is a `StoredRadioConfig`
  rather than a `LoraConfig`, keeping what a device reported distinct from what
  a caller intends to apply. `Ok(None)` is a complete image whose sentinel says
  nothing is stored; a short read is `StoredConfigError::TruncatedImage`, since
  a caller that cannot tell the two apart is one that may reprogram a radio
  because a serial read was cut short.
  The reply reaches that parser on the supported bearers rather than only for a
  caller owning its own transport: `record_command_response` records a
  `CMD_ROM_READ` payload, `LoraInterface::stored_config` and the management
  handle return the parse, `runtime_status_json` carries it as a state name, and
  the daemon's `stored_config` command plus `rnodeconf-rs stored-config` read it
  back. That command queues no frame, because `rom_read` is what asks and the
  answer arrives on the stream later. The BLE and RNodeMulti bearers answer
  `Unsupported`; each owns its own monitor and would need the same slot threaded
  out of it.
- A bearer-neutral `RnodeBearerBackend` and single-attempt
  `RnodeBearerKissInterface` now let mobile platform owners provide ordered BLE
  or Bluetooth Classic byte streams while this crate retains shared KISS
  framing, RNode probe/configuration, MTU and flow-control enforcement, runtime
  status, and teardown. Platform backends can retain a conservative write cap
  after ATT MTU negotiation, payload writes wait until radio startup is
  validated, and older firmware that omits only the radio-state echo can enter
  an explicit compatibility mode after every other probe and radio parameter
  matches. Focused no-default-feature tests cover shared BLE/SPP
  framing, notification preservation, empty-read backoff, cancellation-safe and
  idempotent close, close-failure reporting during aborted startup, the
  firmware compatibility boundary, and conservative BLE chunking. Native
  Android callback/resource lifecycle validation, physical RNode BLE/SPP
  lifecycle cycling, and long-running hardware soak evidence remain external
  mobile/HIL gaps and are not claimed by this software increment.
- WeaveInterface has a transport-side WDCL/HDLC slice: a shared serial parent
  can answer discovery, learn endpoint events, register virtual endpoint
  children, receive endpoint packets, write direct endpoint commands, and expose
  refreshed `_runtime.weave.status` metadata with switch, endpoint, log-event,
  byte/frame, target-scoped remote display-frame, and CPU/task/memory
  device-stat fields. Display-frame completion is based on received byte
  coverage rather than highest observed offset, and software cancellation/stop
  now marks the runtime link closed while clearing WDCL connection and endpoint
  state. `rnstatus-rs` renders remote switch ID, byte/frame counters,
  invalid-frame and last-log diagnostics, display dimensions, completion, byte
  progress, color format, CPU/memory, and task-stat counts for operator status
  views, and `rnstatus-rs --weave-display <interface-name>` provides a
  display-focused framebuffer/status subset for operators. The transport has a
  Python-compatible WDCL remote-display service control frame primitive
  (`WDCL_CMD_REMOTE_DISPLAY` enable/disable) covered by software tests, and
  `reticulumd` exposes live dispatch through the
  `weave_remote_display_control` RPC bridge with `weaveconf-rs`
  enable/disable commands. A software fake-PTY smoke now proves signed WDCL
  discovery, connected runtime status refresh, endpoint/display/device-stat
  reporting, `rnstatus-rs --weave-display`, and live `weaveconf-rs`
  enable/disable dispatch through the real daemon path without hardware; its
  report records `software_fake_pty_weave` evidence scope with a
  product-boundary note. An
  opt-in prepared-host smoke harness records
  connected serial evidence under `target/weave-hil/` and can optionally prove
  the live `weaveconf-rs` remote-display enable/disable dispatch against that
  connected device. Prepared-host reports explicitly distinguish
  `prepared_host_connected_serial` evidence from
  `prepared_host_serial_discovery_only` bring-up evidence while keeping broader
  device, firmware, display/status payload, and operator-workflow parity out of
  scope for a single run.
- I2PInterface has a transport-side SAM slice: configured peers get virtual
  unicast children, transient SAM stream sessions, name lookup, HDLC packet
  framing, direct peer sends, broadcast fanout, and transient connectable
  `STREAM ACCEPT` support for incoming peers with private-key persistence when
  `state_path`/`storagepath` is configured. Missing explicit SAM host/port
  config honors Python's `I2P_SAM_ADDRESS` `host:port` environment default
  before falling back to `127.0.0.1:7656`. Persisted private destination keys
  use Python-compatible hashed `.i2p` filenames, prefer existing old-format
  interface-name keys when present, and otherwise use the identity-bound
  new-format key name. Daemon runtime metadata reports the derived `.b32.i2p`
  endpoint for persisted keys and keys generated during startup, plus refreshed
  `tunnel_status` metadata for tunnel state, reconnect attempts, errors,
  counters, keepalive/stale/read-timeout bookkeeping, and bounded recent
  history for closed incoming peers. Local fake-SAM coverage now exercises the
  outbound peer loop through session creation, lookup, stream connect, HDLC
  writes, and refreshed runtime counters, plus the connectable accept loop
  through incoming `STREAM ACCEPT`, virtual child registration, HDLC ingress,
  direct outbound egress over the accepted stream, runtime counters, and
  cleanup. SAM session IDs now include the daemon transport identity when
  available to avoid cross-process collisions on a shared router, and expired
  accept-loop session IDs recreate the connectable session instead of retrying
  a dead ID indefinitely. Pinned-Python comparison found outbound reconnects
  wait 15 seconds after an established stream ends; Rust now applies the
  configured reconnect delay after stream teardown, with a fake-SAM regression
  using a bounded shortened delay.
- AutoInterface has a live daemon runtime, including discovery, peer lifecycle,
  peer-data sockets, transport ingress, outbound routing, multicast proof
  fallback, supervised discovery/data receive loops, transport-side
  adopted-interface diff planning, daemon-side add/remove lifecycle
  application for active and zero-initial runtimes, and polling link-local
  replacement reconciliation for already adopted interfaces. Replacement-stop
  tasks for dynamically swapped discovery/data listeners are tracked and
  drained during restart, removal, or runtime shutdown. Loopback peer-data
  tests now prove direct per-peer outbound routes stop emitting after
  listener removal/restart and refresh only after a new accepted peer datagram.
  Discovery and peer-data datagrams processed before Python's final-init peering
  wait has elapsed are now ignored, so packets handled before AutoInterface
  comes online cannot create peers, peer-data routes, or rejection events.
  Daemon `_runtime.auto.carrier_runtime` status now records the last
  AutoInterface peer lifecycle job's expired-peer count, reverse peer announce
  count, missing initial multicast echo count, carrier event summary, post-job
  peer count, and peer-data admitted/delivered/decode-failed/RX-closed outcome
  counters in focused software tests. A software-only smoke now records those
  existing transport and daemon AutoInterface regressions under
  `target/auto-interface-software-smoke/` with
  `evidence_scope = "software_auto_interface_runtime"`. This is local runtime
  observability evidence, not broader Wi-Fi/Ethernet/public-network discovery
  parity.
  An opt-in Linux
  namespace prepared-host smoke now records zero-initial add, link-local
  replacement, and removal churn evidence through refreshed `_runtime.auto`
  status with `evidence_scope = "linux_namespace_dummy_churn"`; remaining
  follow-up is broader prepared-host interface churn evidence across real
  Wi-Fi, Ethernet, and platform combinations.
- I2P transport-side tunnel watchdog/status bookkeeping is refreshed into
  daemon/RPC interface status, and `rnstatus-rs` now summarizes outbound,
  incoming, closed, and aggregate byte counters for the tunnel rows. The
  software fake-SAM smoke exercises strict daemon startup, destination
  persistence, a transient outbound `NAMING LOOKUP` failure followed by
  recovered connected peer state with cleared last error, connectable accept
  status, accepted incoming peer visibility, and `rnstatus-rs` JSON/human
  output without a real I2P router, with
  `evidence_scope = "software_fake_sam_i2p_runtime"`. The
  prepared-host smoke can now optionally require configured outbound peers to
  reach `connected` state when `I2P_PEERS` is supplied; its report explicitly
  distinguishes no-peer `sam_connectable_only` evidence from
  `sam_connectable_with_outbound_peers` production evidence. The real-SAM pair
  smoke now records
  `evidence_scope = "sam_connectable_with_outbound_peers_real_pair"` with
  connected dialer outbound and acceptor incoming peer rows for two local
  daemons sharing one router, and can optionally record
  `sam_connectable_with_outbound_peers_real_pair_soak` with periodic
  `rnstatus-rs` samples for bounded single-router stability. The nightly HIL
  matrix includes that pair path through the `i2p-pair` profile and uploads
  `i2p-prepared-host-pair-artifacts`. Broader public I2P peer-set and
  long-running production evidence remain pending.
- Feature-gated VR-N76 KISS-over-BLE now refreshes transport-side runtime
  status into daemon/RPC `_runtime.vrn76.status`; `rnstatus-rs` summarizes
  connected, subscribed, ready, startup-write failure, and queue counters. An
  opt-in prepared-host smoke harness records daemon startup, connected,
  subscribed, ready, and counter evidence under `target/vrn76-hil/` with
  `evidence_scope = "prepared_host_vrn76_ble_readiness"`; broader write,
  indication, disconnect, reconnect, adapter, firmware, and channel-ID
  hardware evidence remains pending.
- UDP now refreshes live bind state, role, last observed peer-route count,
  packet, byte, drop, and error counters in daemon/RPC metadata and
  `rnstatus-rs`. A software loopback smoke now proves Python-style
  `UDPInterface` alias parsing, strict daemon startup, bound loopback status,
  and malformed-datagram `bytes_rx`/`decode_errors` telemetry without external
  network services. `set_interfaces` and `reload_config` now hot-apply
  host-bound or device-bound TCP server listeners, including loopback,
  `localhost`, IPv4 wildcard, concrete, hostname, and device-selected IPv4/IPv6
  addresses, alongside TCP clients and explicit or device-bound UDP listener,
  peer, multicast-bind, and multicast-forward records. Device-bound UDP uses
  Python-style IPv4 broadcast defaults; partial-target and out-of-range-target
  UDP shapes remain restart-required or invalid, and duplicate
  TCP server or UDP binds are rejected before mutation.
  Hot-applied explicit TCP server records attach live daemon/RPC
  `_runtime.tcp.listener_status` metadata, hot-applied explicit UDP records
  attach the runtime iface and refresh live daemon/RPC `_runtime.udp.status`
  counters under focused software tests, and multicast-bind and
  multicast-forward hot-apply go through the transport peer-routing helper
  instead of a bare UDP spawn. Serial
  now refreshes live open/reconnect, HDLC frame, packet, byte, EOF, queue,
  decode, serialize, read, and write-error counters.
  KISS/AX.25 KISS and KISS TCP now refresh live packet, data-frame,
  command-frame, byte, flow-control, queue, AX.25 drop, and error counters. A
  software fake-PTY smoke now proves Python-style `KISSInterface` and
  `AX25KISSInterface` alias parsing, strict daemon startup, KISS startup command
  emission, fake READY handling, refreshed `_runtime.kiss.status`, and
  `rnstatus-rs` JSON/human output without attached modem hardware. It now also
  sends Ctrl-C after capturing running status and requires both fake serial PTY
  slaves to close, with report scope `software_fake_pty_serial_kiss`; this is
  software teardown evidence for these two serial KISS configs only.
  A software fake-TCP smoke now proves Python-style `TCPClientInterface`
  `kiss_framing = true` alias parsing, strict daemon startup, KISS startup
  command emission, fake READY handling, refreshed `_runtime.kiss_tcp.status`,
  and `rnstatus-rs` JSON/human output without a real Wi-Fi KISS bridge or TCP
  modem.
  BLE GATT now refreshes live connection/subscription, packet, HDLC frame,
  notification byte, payload byte, write-chunk, reconnect, startup phase,
  queue, decode, serialize, read/write, buffer-drop, cleanup, and last-error
  counters alongside configured BLE UUID and lifecycle timeout metadata.
- `rnstatus-rs` now provides a local daemon status utility over the existing
  RPC status surface through TCP or Unix-domain sockets, including JSON output
  plus human interface endpoint details across configured interface families,
  runtime startup state, Auto carrier/link-local state, TCP/Backbone listener
  state, plus UDP, serial, KISS, BLE GATT, I2P, RNodeMulti, Weave, and VR-N76
  status rows and propagation peer state. The legacy `status` RPC projection
  now exposes the same additive daemon/runtime snapshot fields as
  `daemon_status_ex`, including interface, policy, propagation, stamp, delivery
  pipeline, and capability metadata, while preserving the original identity and
  running fields.
- `rnsd` remains a compatibility shim for `reticulumd`, with CLI tests proving
  `RETICULUMD_BIN` override, forwarded arguments/output, and delegated exit
  success/failure status.
- `rnpath-rs` now exercises daemon-backed path lookup through `rnx
  rnpath-smoke`, and its CLI request-path path has mock-RPC coverage for both
  the default TCP endpoint and Unix-domain transport. The smoke starts a local
  four-node mesh and verifies a non-neighbor destination resolves with
  next-hop/interface metadata over the software RPC path, then reissues the
  lookup as a scoped/tagged path request on the learned outgoing interface and
  verifies the daemon echoes the scope fields.
- `rnprobe` now exercises the native daemon packet-probe workflow:
  the CLI sends configurable named-destination probes over the existing TCP or
  Unix RPC surface, the daemon correlates delivery proofs without consuming
  ordinary LXMF receipt mappings, and `respond_to_probes` registers and
  announces the opt-in `rnstransport.probe` responder. Commit `f86ecc1c`
  adds isolated TCP process exchanges in both pinned-Python→Rust and native
  Rust→pinned-Python roles. The focused evidence is software-only;
  public/physical-link timing and fault/restart coverage remain open.
- `rnsh` now has a bounded native TCP/Link/Channel workflow at
  `f24e0038`, hardened by `a32b6d71`: persisted or deterministic identities, allow-list/no-auth
  listener modes, root-scoped command execution, frozen Python channel
  envelopes, stream forwarding, timeout, and mirrored exit status are covered
  by Rust process/auth tests plus reciprocal pinned-Python initiator→Rust
  listener and Rust initiator→pinned-Python listener exchanges (`e57afb99`,
  `662dcdbe`), including the immediate non-TTY EOF case. Client-timeout teardown
  now signals and joins the owned session, kills/reaps its remote child, and
  awaits the command/pipe tasks. The timeout regression now observes the child
  alive before client timeout; the corrected focused process suite passes 3/3.
  Authenticated listener rejection now sends the frozen Python fatal error
  `Identity not allowed` before Link teardown; the shipped client reports the
  reason on stderr, exits 1, and does not execute the command in a separate-
  process loopback regression. Other rnsh failure cases remain open.
  Rust `rnsh` now requests PTY mode for terminal-backed stdio, spawns the remote
  command with a controlling PTY, applies initial rows/columns/pixel dimensions,
  and applies later `WindowSize` updates. A real loopback client-under-PTY test
  observes the remote child at both initial and SIGWINCH-updated dimensions;
  all-pipe and two complementary mixed per-stream process cases are covered.
  The mixed-mode EOF regression also ensures command-builder slave descriptors
  are released and Linux PTY-master EIO is treated as final stream EOF. Mixed
  controlling-terminal parity, other flag combinations, the remaining rnsh
  fault/restart matrix, and public/multi-hop evidence remain open; this does not
  promote the broader `RNS/Utilities/*` row.
- The pinned Python compatibility matrix now includes
  `rns_path_request_rust_to_python`, a loopback TCP case where Rust
  `reticulumd` starts with an unknown Python delivery path, resolves it through
  `request_path`, reports route metadata through `path_status`, and confirms
  the same path through `rnpath-rs --json`. The companion
  `rns_path_request_python_to_rust` case suppresses Rust startup/periodic
  announces, holds a quiet window where Python still has no Rust delivery path,
  and then proves Python `RNS.Transport.request_path()` can discover the Rust
  delivery destination over the same software loopback path.
- Daemon-backed path requests now preserve optional interface scope and request
  tag bytes from RPC through `reticulumd` into the transport path-request
  generator. Scoped requests dispatch as broadcast path requests on exactly the
  selected interface, and scoped/tagged refreshes still issue even when an
  unscoped cached path already exists; a syntactically valid but non-matching
  interface scope is surfaced as a request failure instead of a silent no-op.
  `rnpath-rs` exposes matching `--on-iface` and `--tag-hex` flags, and `rnx
  rnpath-smoke` now exercises them against the local daemon mesh after learning
  the non-neighbor path's outgoing interface.

### LXMF

- Message wire/storage packing, signatures, propagation packing, paper
  encoding, timestamp precision metadata, binary-field preservation, and
  Python-compatible storage containers are implemented.
- Documented basic LXMF field IDs are exported through `lxmf-wire`, and the
  typed ZeroMQ SDK send path preserves those field keys plus
  `_lxmf_fields_msgpack_b64` for REM/RCH payload compatibility.
- The pinned Python `LXMF.py` module helper surface is now exposed in
  `lxmf-wire`, including delivery app-data display-name and stamp-cost parsing,
  compression support defaults, and propagation-node announce name/cost
  validation with both Python-style boolean and typed Rust diagnostic paths.
- The pinned Python delivery-stamp and ticket surface is exposed there too.
  `reticulumd::lxmf_stamps` held `generate_stamp`, `validate_stamp` with
  tickets, `ticket_stamp`, `COST_TICKET`, `TICKET_LENGTH`, the peering-key pair
  and the cancellable generators, so a library consumer wanting Python-parity
  delivery stamps or tickets had to reimplement them; they now live in
  `lxmf-wire::stamp` with the `LXMessage` ticket lifetime constants beside
  them, and the daemon re-exports the same names. Ticket checking precedes the
  workblock as in `LXMessage.validate_stamp`, and a byte-for-byte pinned-Python
  `ticket_stamp` vector is new evidence. Every generator shares the propagation
  one's fail-fast, now rejecting `COST_TICKET` as well: the sentinel is
  `MAX_STAMP_COST` itself, so the old "above the maximum" guard admitted it, and
  a cost a peer announced would have been mined for across the whole nonce
  space with an all-zero digest as the only answer. Validators still take that
  target, which is what a ticket pays.
- The AutoInterface driver is library code too. `reticulumd`'s
  `interfaces/auto` held the sockets, the peering announce loops, the
  peer/transport bridge and NIC enumeration over the algorithm in
  `rns-transport::iface::auto`, inside a `[[bin]]` target nothing could
  import. They now live in `rns-transport::iface::auto_runtime`:
  `AutoRuntimePlan` is built from a typed `AutoInterfaceConfig`, a device
  filter and the host's link-local candidates, and spawns against a multicast
  `InterfaceChannel` through `AutoInterfaceTransportRuntime`. The daemon
  keeps the ini-to-plan conversion and re-exports the names, so its callers
  are unchanged. The spawned runtime hands back an `AutoDiscoveryRuntime`
  whose `stop` closes its sockets, which an embedder that rebuilds its
  transport needs and the daemon never did. The driver's 49 tests moved with
  it.
- `lxmf-wire`'s `Message` can stamp itself. The daemon's `lxmf_bridge` did that
  job around it, computing the message id over a throwaway `WireMessage`,
  deriving or mining a stamp and merging the ticket field by hand, so any other
  consumer copied the same code and the same trap: the id has to be computed
  before the stamp is set, over the payload without it, with the timestamp
  fixed first. `Message::message_id`, `Message::stamp_for_delivery` and
  `Message::include_ticket` are `LXMessage.pack`'s id, `LXMessage.get_stamp`
  and `LXMRouter.handle_outbound`'s `include_ticket` respectively, and the
  daemon's builder uses them. Its behaviour is unchanged apart from the ticket
  expiry being packed as the float the reference writes, which the daemon's own
  reader and Python accept alike.
- The typed ZeroMQ SDK send and batch-send paths now treat payload `body` as
  message content when `content` is absent, while still preserving `body` in
  fields, so direct-chat links/body text do not get JSON-stringified.
- Delivery modes are honored by the daemon; the old claim that requested modes
  are ignored is obsolete.
- `Transport::delivery_link_available` now answers for the peer rather than for
  us, matching `LXMRouter.delivery_link_available`, which is true when the
  destination has a direct link or a backchannel one. The inbound branch
  compared each in-link's own destination, the one the peer linked to, against
  the destination being asked about, so a peer's backchannel was never found
  and the in-process send path never reused one. It now derives the identified
  peer's destination of the same name as the link's and compares that. The test
  had encoded the same misreading, counting an unidentified inbound link as
  available for the local destination.
- The in-process send path now sends on that backchannel instead of only
  counting it. `Transport::delivery_link` returns the link, direct first and
  then the peer's, and `delivery_link_available` is that answer reduced to a
  boolean. `lxmf-runtime`'s `activate_link` takes an established one before
  reaching for `Transport::link`, which reads `out_links` alone and so opened a
  second link to a peer already reachable on the first. Against a peer who
  cannot accept a link that second one never activates, and a send that would
  have gone out as a single opportunistic packet timed out instead. The daemon
  path has done this since `DirectBackchannelLinks::active_link`.
- In-process opportunistic sends reach the far side. `LXMessage.send` packs
  `self.packed[DESTINATION_LENGTH:]` into an opportunistic packet because the
  destination rides in the packet header and the receiving router prepends its
  own hash before unpacking; `lxmf-runtime`'s `send_opportunistic` handed the
  whole wire to `data_packet`, so a receiver saw the destination hash twice and
  a message it could not verify, and every such send was dropped silently. It
  strips the prefix with `rns_transport::delivery::strip_destination_prefix`,
  the same helper the daemon uses, and a test pins the packet data to the wire
  without its leading destination.
- RPC daemon `lxmf.delivery` announce ingestion now wakes stored pending
  direct/default-direct and opportunistic outbound messages for the announced
  destination while leaving propagated, paper, terminal, already-sending, and
  other-destination records untouched. Reticulumd direct/opportunistic peer
  identity misses after delivery path-request timeout now enter nonterminal
  `queued: waiting for announce` state, so later delivery announces can requeue
  them instead of leaving a terminal `failed:*` receipt.
- Destination-level outbound delivery stamp costs learned from Python-style
  `lxmf.delivery` announces are now queryable through `get_outbound_stamp_cost`
  and the `app.delivery.outbound_stamp_cost` SDK envelope operation.
- The in-process propagated-delivery path (`lxmf-runtime` `send_propagated`)
  now mines a real LXMF propagation stamp (ported `LXStamper` workblock HKDF
  in `lxmf-wire` `stamp.rs`) at the Python default target cost 16 instead of
  appending a fixed all-zero stamp, so default-configured relays (minimum
  accepted cost 13) accept these transfers. Remaining gap: the relay's
  announced stamp cost (`pn_stamp_cost_from_app_data`) is not yet plumbed
  into stamp generation, so relays enforcing a minimum above 16 still
  reject this path.
- The daemon bridge now mines propagation stamps at that same Python target
  when the relay's announced cost is unknown. It used 13, which is
  `PROPAGATION_COST - PROPAGATION_COST_FLEX`: the minimum a default relay
  accepts, which is the relay's leniency and not the sender's target. A search
  stops at the first nonce reaching its target, so mining to 13 yields 13, 14,
  15, 16 and up, and roughly one in eight clears 16 by chance: a relay run with
  no flexibility rejected most of what the daemon produced, not all of it. It
  takes `lxmf-wire::stamp::DEFAULT_PROPAGATION_STAMP_COST` instead of its own
  literal, and a unit test pins the two together and to
  `LXMRouter.PROPAGATION_COST`. The announced-cost gap above is unchanged and
  applies to both paths.
- Direct and propagated resource sends support receipt-state separation,
  timeout/failure propagation, and active resource cancellation. In-process
  accepted-result Resources use the backend transfer bound, and every failed
  Resource await cancels its transport-owned transfer before a retry can start.
- Link sends now register packet/resource receipt tracking before handoff and
  accept Python-style link proofs with default packet context, so Python
  delivery receipts can advance daemon-originated sends from `sent:*` to
  `delivered` while preserving resource completion status.
- Raw transport sends now expose the finalized post-encryption packet hash in
  `SendPacketTrace`, plus a pre-dispatch observer for race-free application
  mapping to the packet hash reported by `DeliveryReceipt`.
- The typed ZeroMQ SDK delivery status path now preserves daemon-reported
  retry-attempt counts and reason codes in `DeliverySnapshot`, so REM/RCH can
  inspect retry and recovery state without dropping to raw RPC status calls.
- Ticket validity, renewal, derivation, persistence, and inbound ticket reuse
  are implemented.
- Delivery ticket generation is now exposed through the registered SDK
  operation path as `app.delivery.ticket.generate` with legacy
  `ticket_generate` alias support, preserving ticket interval suppression
  metadata over typed ZeroMQ backend calls.
- Propagation peers have real queue, policy, maintenance, throttling, peering,
  offer-response, source-accounting, and acceptance-rate behavior. These are
  substantial implementations, not SDK-only placeholders.
- Python-style propagation `auth_required` configuration now reaches
  `propagation_enable` and the daemon propagation status, so node-level
  propagation auth policy is visible with the rest of the propagation peer
  policy.
- Python-style propagation control ACL entries now reach `propagation_enable`,
  `allow_control`, and `disallow_control` as normalised 16-byte identity hashes,
  and are visible through propagation status plus typed SDK recovery state.
- Local and remote peer-sync offer-response cleanup now preserves peers and
  propagation queues for retry on retryable or otherwise unexpected numeric
  responses, while still treating access denial and throttling as distinct
  Python paths.
- Retryable numeric local offer responses now mirror payload-backed live queue
  marks into the active peer record snapshot before returning, so restart/export
  state preserves the retry queue even when the serialized snapshot was empty.
- Retryable, throttled, generic failed, malformed-import, and
  bridge-unavailable remote peer-sync paths now perform the same payload-backed
  live and restored queue snapshot mirroring before reporting the failed sync,
  keeping local and remote retry/export behavior aligned.
- Remote peer-sync failure events now include a structured `failure_kind` on
  the top-level event and nested propagation payload, preserving observer-level
  distinctions for throttling, identity, key, data, stamp, not-found, timeout,
  access-denied, and generic failures without changing retry behavior.
- Payload-backed remote failure snapshots now replace stale serialized peer
  queue IDs with live payload-backed marks, so bridge failures do not preserve
  obsolete restart/export work after the underlying payload is gone.
- Zero-cost peer stamp policies now sync unstamped queued offers immediately
  without waiting for absent peering metadata, matching the Python "no stamp
  required" path and avoiding repeated peer-sync postponement.
- Python propagation announce transfer and sync limits are now converted from
  advertised integer or fractional kilobytes into the byte limits used by
  peer-sync queue selection, so valid queued payloads are not misclassified as
  transfer-limited.
- Propagation peer maintenance selection now claims the chosen peer before
  invoking sync by recording the sync attempt and next backoff window, while
  allowing the internal maintenance-triggered sync to consume that claim, so
  concurrent scheduler passes cannot double-select the same peer.
- Manual `/pn/peer/sync` control requests now force an immediate peer sync
  through ordinary backoff windows, while scheduled maintenance and remote
  syncs still respect retry postponement, matching the operator-triggered
  retry path.
- Remote fetch/download/sync imports now validate the full returned propagation
  payload batch before mutating the local store or in-memory payload cache, so a
  mixed valid/invalid remote response fails without leaving partial relay state.
- Remote fetch/download/sync imports now also reject payloads for ignored
  destinations during batch validation, so remote relay responses cannot bypass
  local replication policy or queue ignored work to peers.
- Malformed remote fetch and download imports now mirror existing
  payload-backed live queue marks into active peer record snapshots before
  failing, preserving restart/export retry state for already queued relay work.
- Malformed remote fetch and download imports from an already active source
  peer now also update that peer's failure backoff and publish the failed
  peer-sync event, so invalid post-transfer payloads share retry scheduling and
  observability with transport-level remote transfer failures.
- Remote fetch and download bridge failures now mirror existing payload-backed
  live queue marks into active peer record snapshots before returning the
  failure, preserving restart/export retry state for already queued relay work.
- Remote fetch and download bridge failures from an already active source peer
  now also update that peer's failure backoff and publish the failed peer-sync
  event, so retry scheduling and observability match the preserved queue
  snapshot.
- Remote fetch and download access-denied bridge errors now preserve the
  propagation `no_access` lifecycle state instead of collapsing the denial into
  generic failure, while retaining the bridge error text for operators.
- Access-denied remote transfer cleanup now reports the stored peer identifier
  in peer-unpeer events even when callers address the remote with different hex
  casing, keeping operator-visible teardown events aligned with the peer record
  that was actually removed.
- Remote fetch and download bridge-unavailable errors now mirror existing
  payload-backed live queue marks into active peer record snapshots before
  returning and mark the propagation sync lifecycle failed, so already queued
  relay work stays restart/export visible without leaving stale lifecycle state
  when no bridge is configured.
- Remote fetch and download bridge envelopes that return successfully while
  reporting `postponed` or `synced: false` now preserve the failed transfer
  lifecycle, source-peer backoff, peer event, and queue snapshot instead of
  importing an empty result and marking propagation complete.
- Successful remote fetch and download now also mirror existing payload-backed
  live queue marks into active peer record snapshots after applying imports, so
  restart/export state preserves queued retry work even when the remote
  transfer succeeds without consuming those local queued offers.
- Successful remote fetch and download now clear stale retry backoff on the
  active source peer when newly accepted payloads prove the source recovered,
  so later maintenance does not keep postponing a healthy replication peer.
- Successful remote fetch and download now also refresh the active source
  peer's sync-attempt timestamp while clearing stale backoff, so restart and
  status views reflect the successful recovery attempt instead of an obsolete
  failed transfer time.
- Remote peer-sync backoff postponements now mirror existing payload-backed live
  queue marks into active peer record snapshots before returning, so
  restart/export state preserves queued retry work even when sync is deferred.
- Remote peer-sync bridge-unavailable errors now mirror existing payload-backed
  live marks and restored peer-record queue IDs into active peer record
  snapshots for already known peers before returning, including
  case-insensitive requests, while still avoiding peer creation when the bridge
  is absent.
- Remote peer-sync bridge-unavailable errors for already known peers now also
  advance that peer's retry backoff, publish the failed peer-sync event, and
  mark the propagation sync lifecycle failed, keeping queue retry state
  observable without creating new peers.
- Peer sync RPC rows and events now preserve the Python-compatible peer `state`
  namespace while exposing backoff and policy postponement through separate
  scheduling fields; failed attempts continue to use the established error state.
- Successful remote peer-sync now also mirrors existing payload-backed live
  queue marks into active peer record snapshots after applying imports, so
  restart/export state preserves queued retry work even when the remote sync
  itself succeeds without transferring those local queued offers.
- Successful remote peer-sync imports now also refresh payload-backed queue
  snapshots for all active peers affected by imported payloads, so relay peers
  preserve complete restart/export-visible unhandled queues instead of only the
  newly imported IDs.
- Remote peer-sync now uses the stored peer ID case for the bridge call, import
  source accounting, state updates, and response envelope when callers use a
  case-variant peer request.
- Remote peer-sync bridge results that explicitly report `synced: false` or
  `postponed: true` now preserve the remote postponement in the peer-sync
  result/event and keep retry scheduling intact instead of clearing the peer's
  backoff as if the transfer completed.
- Failed remote unpeer attempts now mirror existing payload-backed live queue
  marks and restored peer-record queue IDs into active peer record snapshots
  before returning bridge-unavailable or bridge-execution errors, including
  case-insensitive peer requests, so restart/export state preserves queued retry
  work when peering teardown fails; these failed attempts also mark the
  propagation lifecycle failed instead of leaving stale idle/completed state.
- Failed remote unpeer bridge-unavailable errors for active peers now also
  publish the failed peer-sync event after queue snapshot refresh, keeping
  observer-visible peering failure state aligned with remote sync/fetch/download
  bridge-unavailable failures.
- Failed remote unpeer bridge-execution errors for active peers now also
  advance the peer's retry backoff window before refreshing queue snapshots, so
  failed peering teardown does not leave retryable queue work in an immediate
  retry loop.
- Failed remote unpeer bridge-execution errors for active peers now also
  publish the failed peer-sync event after queue snapshot refresh, keeping
  observer-visible peering failure state aligned with remote sync/fetch/download
  failures.
- Access-denied remote unpeer failures now follow the same local peering break
  path as access-denied remote sync/fetch/download, clearing local peer and
  propagation queue state instead of leaving denied teardown work retryable.
- Successful remote unpeer now also uses the stored peer ID case for the bridge
  call and nested bridge result when callers use a case-variant peer request,
  keeping remote teardown identity aligned with local queue cleanup.
- Successful remote unpeer now clears stale propagation lifecycle failures and
  error text left by earlier teardown attempts, so status reflects completed
  peer removal instead of a prior failed control operation.
- Shared transport dispatch now prunes interface records whose TX queues have
  closed, including virtual children that share the same queue, so failed
  interface paths cannot leave stale outbound routing state behind.
- Active outbound normal and propagation stamp generation now reports stored
  generation progress through `get_outbound_progress`, while terminal failed or
  cancelled stamp states continue to suppress stale progress values.
- Deferred normal and requested propagated sends now run expensive stamp work
  in the outbound background worker before delivery handoff. The worker exposes
  queued and in-flight stamp ownership through `delivery_pipeline`, serializes
  normal and propagation stamp generation, records retry/cancellation metadata,
  and prepares propagated resource payloads before link/resource delivery
  semaphores are acquired.
- Inbound reticulumd `/pn/peer/sync` and `/pn/peer/unpeer` control commands now
  resolve stored peer IDs case-insensitively before dispatching to daemon RPCs,
  so binary peer-control requests do not report not-found for restored or
  configured peers whose status rows preserve a different hex presentation;
  `/pn/peer/sync` also checks hidden unpeered peer records so operator-triggered
  rejoin paths can reach the daemon reactivation state machine.
- Payload-backed peer queue snapshot mirroring resolves stored peer IDs
  case-insensitively before reading live queue marks, so restart/export state
  preserves queued work when callers use Python-style peer case variants.
- Incremental peer queue snapshot updates also resolve stored peer IDs before
  checking completed live marks, preventing transfer-limited or handled work
  from being serialized as retryable unhandled queue state through case
  variants.
- Incremental peer queue snapshot helpers now canonicalize transient IDs before
  serializing handled or unhandled queue state, preventing padded or upper-case
  caller IDs from leaking into restart/export snapshots.
- Transfer-limited peer marks now remain terminal when later generic handled
  reports arrive, so transfer-limit retry decisions do not get reclassified as
  offered/handled work in peer queue accounting.
- Transfer-limited peer marks also remain terminal when later transferred
  reports arrive, so completed transfer-limit decisions cannot be reclassified
  as outgoing/offered work by a subsequent queue update.
- Transfer-limited peer marks also remain terminal when later received reports
  arrive, so completed transfer-limit decisions cannot be reclassified as
  incoming work by a subsequent propagation import.
- Terminal peer marks now clear case-variant unhandled rows for the same
  transient ID, so handled, transferred, received, and transfer-limited work
  cannot remain retryable under an alternate caller-case peer key.
- Peer sync unhandled transfer selection and retry cleanup now read and remove
  caller-case peer variants as one effective peer, so queued transfer work
  cannot be missed or left retryable under alternate peer casing.
- Prospective peer queue selection now also reads case-variant completed marks
  before returning unhandled work, so helper-level queue selection cannot reopen
  received, transferred, handled, or transfer-limited payloads under alternate
  peer casing.
- Static-only propagation peer replacement now routes removed static peers
  through the same local unpeer cleanup as explicit unpeer, so handled,
  received, transfer-limited, and unhandled queue marks are cleared and
  accounted consistently.
- Completed peer mark helpers now write and read received/transferred live
  marks under the stored peer ID case when a peer record already exists, keeping
  live queue state and serialized restart/export snapshots on the same peer key.
- Restored Python peer records now update their serialized queue ID snapshot
  when peer sync handles, transfers, or transfer-limits queued offers, reducing
  restart/export drift after live offer-response processing.
- Peer sync offer acceptance now validates all transfer payload hex before
  marking any offered payload transferred, handled, or transfer-limited, so a
  malformed response batch cannot partially mutate live marks or serialized
  restart/export queue snapshots.
- Restored Python peer records now parse fractional `propagation_sync_limit`
  values through Python's integer-kilobyte restore path before peer-sync queue
  selection, preventing restored fractional sync limits from transferring work
  that Python would leave queued.
- Restored Python peer records now coerce numeric stamp, stamp-flexibility, and
  peering costs through Python's integer restore path before peering checks, so
  float-valued snapshots can still transfer queued stamped offers.
- Restored Python peer records now also coerce numeric `sync_strategy` through
  Python's integer restore path, so float-valued persistent-peer snapshots keep
  draining queued offers across sync-limit batches.
- Restored Python peer records now accept Python `time.time()` float
  timestamps for heard/sync/backoff fields, so restart-loaded peers can still
  reach queued transfer instead of failing restore before sync.
- Restored Python peer records now coerce numeric message and byte counters
  before peer-sync accounting, so restart-loaded peers keep cumulative
  offered/outgoing/incoming totals while transferring newly queued work.
- Restored Python peer records now preserve serialized LXMPeer metadata through
  Rust peer record round trips, so restart/export snapshots do not drop
  peer-specific metadata before later queue work resumes.
- Live propagation announces now retain Python PN metadata on active peer
  records, so announce-derived peer metadata survives into later peering and
  queue restart/export snapshots.
- Python-style `lxmd` `[lxmf] announce_interval` now drives peer/delivery
  announce cadence separately from `[propagation] announce_interval`, which
  remains the propagation-node announce cadence.
- Outbound propagated delivery now resolves selected propagation-node
  `propagation_stamp_cost` case-insensitively, so Python-style hash casing does
  not fall back to the default propagation stamp cost.
- Direct `reticulumd` `[propagation_node]` config now activates the
  Python-shaped propagation/control destinations, advertises configured stamp
  costs, exposes outbound propagation cost lookup, and stores self-selected
  propagated payloads locally instead of linking to its own node.
- Normal and propagation stamp retry metadata now clears stale stamp error
  fields when later work re-enters generating/ready state, so status no longer
  reports a prior failed attempt after a successful retry.
- Peer sync queue creation also records newly queued existing propagation IDs in
  the peer record snapshot, so postponed syncs can restart/export with the same
  unhandled queue visible in live status.
- Local peer offer-error responses now publish failed peer-sync state fields at
  both the top-level peer event and nested propagation result while preserving
  the retryable peer queue, improving parity with the peer sync state machine.
- Ordinary full-offer peer sync now validates the propagation payload batch
  before marking any queued ID transferred, so a later malformed queued payload
  cannot partially drain peer retry state.
- Inbound and remotely imported propagation payloads update active peer record
  snapshots when they queue new unhandled IDs or mark source peers handled,
  keeping restart/export state aligned with live queue fan-out and source
  accounting.
- Duplicate inbound peer propagation payloads now still apply source-aware
  fan-out to active relay peers while keeping the source peer handled, so a
  known local payload does not skip relay queue creation.
- The typed ZeroMQ SDK backend now supports multiple real, persistent
  Reticulum service identities on one transport through
  `sdk_identity_create_v2` and session-scoped list/activate/import/export/send,
  targeted announces, source-specific signing, inbound event filtering, and
  reconnect retention. This matches the Python delivery-identity registration
  model needed by REM/RCH without conflating a service key or display name
  with the daemon transport/propagation identity.
- The typed ZeroMQ SDK backend now also exposes
  `ZmqPipelineBackendClient::identity_announce` for capability-rich announces,
  preserving local identity, display name, callsign, REM capability flags, RCH
  announce-slot metadata, and extensions over `sdk_identity_announce_now_v2`
  while keeping the no-argument `identity_announce_now` compatibility path.
- The typed ZeroMQ SDK backend now exposes
  `ZmqPipelineBackendClient::workflow_peer_ready`, preserving display names,
  callsigns, trust, bootstrap intent, and REM/RCH capability metadata while
  optionally announcing before use, so saved-peer setup has a direct typed path.
- The typed ZeroMQ SDK backend now exposes
  `ZmqPipelineBackendClient::peer_directory`, merging saved contacts and
  announce-derived presence over `sdk_identity_contact_list_v2` and
  `sdk_identity_presence_list_v2` while preserving display names, callsigns,
  REM capability flags, RCH announce-slot metadata, online state, and
  first/last-seen timestamps.
- The typed ZeroMQ SDK backend now exposes
  `ZmqPipelineBackendClient::peer_directory_since` and a
  `min_last_seen_ts_ms` presence-list filter, so REM/RCH can suppress stale
  announce rows over the SDK path while keeping saved contacts visible offline.
- The typed ZeroMQ SDK backend now exposes saved-peer lifecycle calls through
  `ZmqPipelineBackendClient::peer_connect`, `peer_disconnect`, and
  `peer_reconnect`, routing `sdk_peer_*_v2` methods while preserving identity,
  display name, correlation ID, callsign, REM capability flags, RCH
  announce-slot metadata, and per-call extensions.
- The typed ZeroMQ SDK backend now also covers the operation registry and SDK
  envelope execution path, including `app.message.history.list` and
  `app.delivery.destination_hash` plus delivery ticket generation over
  `app.delivery.ticket.generate`, so REM/RCH direct-chat history, runtime
  delivery-destination lookups, and ticket convenience flows can stay on
  `ZmqPipelineBackendClient` instead of constructing raw RPC/HTTP envelopes.
- Paper-message encode/decode now ride the registered SDK envelope path as
  `app.paper.encode` and `app.paper.decode` in both the daemon and SDK app
  registries, with typed envelope payloads for `sdk_paper_encode_v2` and
  `sdk_paper_decode_v2` aliases. The typed SDK also exposes
  `paper_decode_with_metadata` while preserving legacy `paper_decode` Ack
  compatibility, so paper-ingest duplicate/transient/destination/size metadata
  is available over both RPC and ZeroMQ backend paths. Duplicate bridge-backed
  paper decodes now also emit bounded `inbound_dropped` events without a second
  inbound store/event. The `lxmf`/`lxmf-cli` command surface now exposes the
  same SDK-backed paper flow through `paper-encode --message-id` and
  `paper-decode --uri`.
- The typed ZeroMQ SDK backend now exposes durable direct-chat history through
  `ZmqPipelineBackendClient::list_message_history`, preserving message bodies
  with links, receipt status, basic LXMF fields, one-to-one
  `peer_id`/`conversation_id` filters, `include_receipts`, and restart
  pagination cursors through the daemon `app.message.history.list` SDK envelope
  path.
- The typed ZeroMQ SDK backend now exposes durable direct-chat conversation
  summaries through `ZmqPipelineBackendClient::list_conversations`, preserving
  peer display names, unread counts, last-message previews with links, receipt
  inclusion intent, and restart pagination cursors through
  `app.message.conversation.list` on the SDK envelope path.
- The native SDK app domain now exposes `app.messages().history(...)`,
  `app.messages().conversations(...)`, and `app.messages().cancel(...)` on
  the existing `Client` surface, so direct-chat clients can bind message-list,
  conversation-list, and cancellation UI without decoding raw SDK envelopes or
  dropping to the root client handle.
- `ZmqPipelineBackendClient::list_message_history` now accepts both canonical
  `id`/`content` records and legacy direct-chat `message_id`/`body` records
  from `app.message.history.list`, keeping restart-recovered conversation
  history readable without raw envelope decoding.
- The typed ZeroMQ SDK backend now exposes the local runtime delivery
  destination through `ZmqPipelineBackendClient::local_delivery_destination_hash`,
  while still routing `app.delivery.destination_hash` through SDK envelope
  execution, so REM/RCH direct-chat source selection does not need raw RPC/HTTP
  status calls.
- The typed ZeroMQ SDK backend now tracks negotiated receipt terminality for
  delivery status, so direct-chat status reports match the SDK contract:
  `sent` is terminal until `sdk.capability.receipt_terminality` is negotiated,
  after which `delivered` is the terminal receipt state.
- The typed ZeroMQ SDK backend now exposes burst sends through
  `ZmqPipelineBackendClient::send_batch` and still routes
  `app.delivery.send_batch` envelope calls to `sdk_send_batch_v2`, preserving
  ordered per-message acceptance and rejection results without raw RPC
  envelopes.
- `BatchSendItem` now carries per-message idempotency keys, TTL, correlation
  IDs, and SDK extensions into each batch message's `_sdk` field metadata, so
  burst direct-chat retries can remain stable across client restarts.
- The typed ZeroMQ SDK backend and operation registry now expose direct-chat
  cancellation through both `ZmqPipelineBackendClient::cancel` and
  `app.delivery.cancel` envelope execution, preserving daemon cancellation
  outcomes without raw RPC envelopes.
- The native SDK app facade now routes `app.delivery.cancel` locally through
  `Client::cancel_delivery`, preserving typed cancellation results for app
  callers instead of falling through to generic remote-command dispatch.
- `app.delivery.cancel` now cancels queued/pre-handoff outbound work before
  bridge delivery, persists `receipt_status = cancelled`, records delivery
  trace and event state, exposes cancel metadata through raw and envelope SDK
  lifecycle traces, and keeps ZeroMQ direct/envelope cancellation result
  variants typed without claiming hardware or external-client coverage.
- Ordinary delivery stamp policy control now rides the same SDK envelope path
  as `app.delivery.stamp_policy.get` and `app.delivery.stamp_policy.set`, with
  `ZmqPipelineBackendClient::delivery_stamp_policy_get` and
  `delivery_stamp_policy_set` projecting typed `DeliveryStampPolicyState`
  fields while preserving the daemon's raw `stamp_policy` payload.
- The typed ZeroMQ SDK backend now starts the final propagation-first branch
  with `ZmqPipelineBackendClient::propagation_peer_sync`, routing
  `app.propagation.peer_sync` over `sdk_envelope_execute_v2` to the daemon's
  existing `peer_sync` lifecycle while preserving offer, transfer, postponed,
  retry, and persistent queue metadata in the typed response.
- `PropagationPeerSyncResult` now projects daemon `messages` and `propagation`
  queue fields into a typed `queue` snapshot, including offered/outgoing/
  incoming/unhandled counters and handled, unhandled, transferred, skipped,
  rejected, and transfer-limited transient IDs while retaining raw payloads.
- The typed peer-sync `queue` snapshot now also exposes transferred, skipped,
  rejected, and transfer-limited counters plus their byte totals, so retry and
  sync-limit callers do not need raw propagation JSON for queue accounting.
- `PropagationPeerSyncResult` now falls back to propagation-level transfer and
  sync limits and exposes target stamp cost plus stamp cost flexibility, so
  propagation policy metadata stays typed for REM/RCH clients.
- `PropagationPeerSyncResult` now also exposes typed failure kind,
  timeout/access-denied classification, and existing retry scheduling fields
  for postponed peer-sync attempts, so offer and queue retry callers do not
  need raw propagation JSON for common failure branching.
- `PropagationPeerSyncResult` now also falls back to propagation-level
  `postponed` and `postpone_reason` fields when the peer-sync envelope omits
  top-level values, keeping remote nested peer-sync retry state fully typed.
- The same ZeroMQ SDK propagation branch now exposes remote router status,
  fetch, download, sync, and unpeer lifecycle calls through typed
  `ZmqPipelineBackendClient` methods and registered `app.propagation.*`
  envelopes, preserving daemon propagation, peer-sync, transfer, denial,
  timeout, and queue-cleanup payloads without requiring REM/RCH to use raw RPC.
- `PropagationRemoteSyncResult` now also projects nested remote-sync
  `peer_sync` payloads into typed `peer_sync_state`, so remote propagation sync
  callers can inspect sync status and queue transient IDs without parsing raw
  JSON while still retaining the original daemon payload.
- `PropagationRemoteSyncResult` now also projects top-level remote-sync
  propagation cleanup IDs into a typed `queue` snapshot, so transferred,
  skipped, rejected, and transfer-limited sync work is visible without raw
  propagation JSON even when nested peer-sync state is incomplete.
- `PropagationRemoteSyncResult` now also projects its propagation lifecycle and
  result payloads into typed `transfer_state`, so sync timeout, denial, retry,
  next-attempt, and last-error handling are visible without raw propagation
  JSON parsing.
- `PropagationRemoteStatusResult` now projects remote router status into typed
  `status_state`, covering lifecycle state, selected node/peer, queue depth,
  failure kind, timeout/access-denied classification, retry count, next sync
  attempt, and last error while preserving raw status JSON.
- `PropagationRemoteStatusResult` now also projects Python-shaped
  `/pn/get/stats` payloads into typed `stats`, covering message-store counts,
  bytes, limits, client served/received counters, unpeered counters, peer
  counts, and router cost/limit fields while preserving raw status JSON.
- `PropagationRemoteTransferResult` now projects remote fetch/download result
  and propagation lifecycle payloads into typed `transfer_state`, covering
  sync/postpone status, imported IDs/counts, transferred bytes, progress, and
  last error while retaining the original daemon JSON.
- `PropagationRemoteTransferResult` now also projects remote fetch/download
  propagation queue IDs into typed `queue`, so transferred, skipped, rejected,
  and transfer-limited transient IDs are visible without raw propagation JSON.
- `PropagationRemoteTransferState` now also exposes failure kind, timeout and
  access-denied booleans, retry count, and next sync attempt for remote
  fetch/download results, so clients can branch on denial and timeout recovery
  without parsing raw propagation JSON.
- `PropagationRemoteTransferState` now also exposes `last_sync_started` and
  `last_sync_completed` for remote fetch/download/sync/unpeer lifecycle
  results, keeping transfer freshness visible without raw propagation JSON.
- `PropagationRemoteTransferState` now also exposes selected router context
  through `selected_node` and `selected_peer` for remote fetch/download/sync/
  unpeer lifecycle results, keeping peer/router selection visible without raw
  propagation JSON.
- Remote fetch/download/sync/unpeer SDK envelopes now convert denied, timed
  out, and retryable bridge failures into typed result payloads with daemon
  propagation recovery state, so REM/RCH clients can stay on
  `ZmqPipelineBackendClient` for failure recovery instead of dropping to raw
  RPC errors.
- `PropagationRemoteUnpeerResult` now projects remote unpeer `messages` and
  propagation cleanup payloads into a typed `queue` snapshot, so denial and
  teardown cleanup callers can inspect handled, unhandled, transferred,
  skipped, rejected, and transfer-limited IDs without parsing raw JSON.
- `PropagationRemoteUnpeerResult` now also projects teardown lifecycle payloads
  into typed `transfer_state`, so denied or failed unpeer attempts expose
  failure kind, access-denied/timeout classification, retry scheduling, and
  last error without parsing raw propagation JSON.
- The same branch now exposes propagation sync completion/failure
  acknowledgement as
  `ZmqPipelineBackendClient::propagation_acknowledge_sync_completion` and
  `app.propagation.acknowledge_sync_completion`, preserving daemon recovery
  state for retry, timeout, and restart flows on the typed ZeroMQ SDK path.
- `PropagationStatusResult` and `PropagationAcknowledgeSyncResult` now project
  their propagation payloads into typed `recovery_state`, so status, enable,
  and acknowledgement callers can inspect sync state, retry counts, queue
  depth, and last error without parsing raw JSON.
- `PropagationRecoveryStateResult` now also exposes failure kind, timeout and
  access-denied booleans, and next sync attempt, so local recovery and sync
  acknowledgement callers can branch on denial/timeout handling without raw
  propagation JSON.
- `PropagationRecoveryStateResult` now also exposes the propagation lifecycle
  `timestamp`, so restart/recovery status callers can inspect daemon recovery
  freshness without parsing raw propagation JSON.
- `PropagationRecoveryStateResult` now also exposes local propagation config
  fields for `auth_required`, `control_allowed`, `static_peers`, and
  `sync_limit`, so status and enable/config callers can verify recovery policy
  without raw propagation JSON.
- `PropagationRecoveryStateResult` now also exposes propagation storage and
  transfer-limit config for `store_root`, `target_cost`,
  `message_storage_limit_mb`, and `propagation_limit`, keeping durable queue
  policy visible on the typed ZeroMQ SDK path.
- `PropagationRecoveryStateResult` now also exposes the remaining propagation
  enable/status config for `stamp_cost_flexibility`, `delivery_limit`,
  `autopeer`, `autopeer_maxdepth`, `max_peers`, `from_static_only`,
  `retain_synced_on_node`, `peering_cost`, and `remote_peering_cost_max`, so
  router/peering policy is visible through the typed ZeroMQ SDK path.
- The typed propagation branch also exposes outbound propagation router
  selection and listing as `ZmqPipelineBackendClient::propagation_node_get`,
  `propagation_node_set`, and `propagation_node_list`, backed by
  `app.propagation.node.*` envelopes that preserve selected-node and node-list
  metadata without raw RPC.
- `PropagationNodeListResult` now projects listed router candidates into typed
  `PropagationNodeRecord` entries, exposing peer, display name, last-seen time,
  selected flag, and capability strings while retaining the raw node JSON.
- `PropagationNodeSelectionResult` now projects node get/set `meta` into typed
  `selection_state`, exposing selected peer, selection flag, queue depth,
  failure kind, timeout/access-denied classification, retry scheduling, and
  last error without parsing raw router metadata.
- The typed propagation branch now also exposes local propagation status,
  enable/config, delivery policy get/set, and peer maintenance through
  `ZmqPipelineBackendClient` methods and `app.propagation.*` envelopes, keeping
  daemon policy, stale-peer cleanup, and retry/maintenance state visible without
  raw RPC.
- `PropagationPeerMaintenanceResult` now projects maintenance-triggered
  `peer_sync` payloads into typed `peer_sync_state`, so stale-peer cleanup and
  automatic retry/rotation callers can inspect sync timing and queue transient
  IDs without parsing raw JSON.
- The typed propagation branch now exposes local propagation payload ingest and
  fetch as `ZmqPipelineBackendClient::propagation_ingest` and
  `propagation_fetch`, backed by `app.propagation.ingest` and
  `app.propagation.fetch` envelopes that preserve transient IDs, payload bytes,
  duplicate accounting, and durable store recovery through the ZeroMQ SDK path.
- `PropagationIngestResult` and `PropagationFetchResult` now also preserve
  daemon propagation lifecycle payloads and project them into typed
  `recovery_state`, so disconnected-client ingest/fetch callers can inspect
  selected node, sync state, queue depth, and local ingest/serve counters
  without parsing raw propagation JSON.
- `PropagationDeliveryPolicyResult` now projects delivery policy payloads into
  typed `policy_state`, so propagation-first clients can inspect auth-required
  mode plus allowed, denied, ignored, and prioritised destination sets without
  parsing raw policy JSON.
- The router policy surface now also exposes Python-style incremental
  `set_authentication`, `requires_authentication`, `allow`, `disallow`,
  `ignore_destination`, `unignore_destination`, `prioritise`, and
  `unprioritise` operations through legacy RPC aliases and SDK envelope
  operation IDs. The daemon aliases validate 16-byte destination hashes and
  suppress duplicate list entries, while typed ZeroMQ helpers preserve
  unrelated auth, allow, deny, ignore, and priority fields through get/set.
- Direct inbound LXMF packet/resource drops and propagated local delivery-policy
  drops now emit bounded raw `inbound_dropped` RPC/SDK event-stream entries
  without storing messages or updating peer activity; identifier fields use the
  existing event redaction path by default and events distinguish `packet`,
  `resource`, and `propagation` delivery kinds. Direct delivery resources now
  also enforce the advertised delivery transfer limit before decode or storage,
  emitting the same bounded drop signal for oversized completed resources. The
  propagated local-delivery coverage includes local envelope ingest plus
  decryptable remote fetched and remote downloaded propagation payloads that
  reach local decode, stamp, or delivery-policy handling, plus local-addressed
  pre-decode rejects for short or undecryptable local envelopes and strict remote
  fetch/download local-import rejects for short payloads, destination mismatches,
  and decrypt failures, so those router-coupled drops remain observer-visible
  instead of only counted as rejected imports.
- The native SDK app event mapper now projects inbound delivery, receipt, and
  drop payloads into typed helpers on the existing event path, preserving
  message IDs, source/destination hashes, raw LXMF bytes, delivery kind,
  receipt status, signature/stamp metadata, drop reason, remote propagation
  operation/transient/peer context, and lifecycle state without requiring
  REM/RCH clients to parse raw event JSON for normal message and status UI.
- Typed inbound message helpers now expose the richer handler metadata already
  carried in raw inbound events: signature validity, stamp validity,
  propagation stamp validity, LXMF method, and direct transport encryption
  fields.
- Receipt lifecycle events now preserve handler/bridge stage provenance in the
  pollable SDK payload and typed app lifecycle helper, so transport-origin
  delivery receipts can be distinguished from other receipt publishers without
  raw JSON parsing.
- RPC-layer propagation rejects for ignored destination hashes now emit bounded
  `inbound_dropped` events before returning `PermissionDenied` from
  `propagation_ingest` and remote fetch/download/sync imports. The events use
  `delivery_kind = "propagation"`, preserve transient/operation context, and
  rely on the default event redaction path for destination identifiers, keeping
  ignored payloads observer-visible without storing or queueing them.
- Locally delivered propagated LXMF payloads now store the same `_lxmf`
  signature metadata as direct packet/resource delivery paths and include it in
  the emitted raw inbound event. Local envelope ingest, remote fetch imports,
  and remote-control download imports pass through the shared transport-aware
  signature annotation path when available. Unknown source identities now record
  `signature_checked = false`, `signature_valid = false`, and
  `signature_status = "source_identity_unknown"` instead of omitting signature
  status from handler-facing state.
- Successful direct packet/resource LXMF deliveries now have focused
  SDK-pollable inbound callback evidence: `sdk_poll_events_v2` returns raw
  `lxmf_bytes_hex`, stored/event identity, content, and metadata consistency,
  direct Curve25519 transport metadata, and verified signature metadata for
  both packet and resource delivery paths.
- Python-style targeted local delivery announces now have focused daemon/RPC
  coverage through `announce_delivery`: matching the local LXMF delivery hash
  sends only the delivery announce bridge path, while non-local hashes are
  rejected without firing broader propagation/control announce behavior.
- Focused local propagated-delivery tests now also feed a real source announce
  through a transport interface channel before delivery, covering known-source
  propagated messages surface `signature_checked = true` with
  `signature_status = "verified"` for valid LXMF signatures and
  `signature_status = "signature_invalid"` for corrupted signatures in both
  stored records and raw inbound events.
- Local propagated-delivery accepts now also write the persistent processed
  transient marker used by daemon propagation ingest, so replaying the same
  stamped transient through `propagation_ingest` reports
  `ingested_count = 0` / `duplicate_count = 1` and does not increment local
  receive counters a second time. Replayed local propagated delivery of an
  already processed transient, or of an already stored message carried by a
  fresh transient, now also emits one bounded `inbound_dropped` duplicate event
  with redacted destination identifiers and the transient ID, without storing a
  second message or incrementing receive counters.
- Propagation announce handling now gates peer/queue side effects on active
  local propagation handling, matching Python `Handlers.py` behavior while
  still recording the announce for observability.
- Remote propagation imports from fetch, download, and sync now keep duplicate
  payloads observer-visible by emitting bounded `inbound_dropped` duplicate
  events with operation, transient, byte-length, and optional peer context while
  preserving peer queue side effects for still-stored duplicates, avoiding
  unservable peer marks for processed-only duplicates, and avoiding duplicate
  storage/upsert work.
- The typed propagation branch now also exposes
  `ZmqPipelineBackendClient::propagation_recovery_state`, projecting
  `app.propagation.status` into structured sync state, selected-node,
  last-error, retry count, queue depth, timestamp, and local ingest/serve
  counters while retaining the raw propagation payload for queue recovery
  diagnostics.
- Locally delivered inbound peer propagation payloads now also store the
  accepted transient and apply source-aware relay fan-out without double
  counting source peer activity, so local delivery does not bypass relay queue
  creation.
- Inbound peer propagation ingest now also marks inactive identified sources
  as received before later activation, so newly peered sources are not offered
  payloads they supplied while still unpeered.
- Inbound propagation message-get serving now admits or refreshes the remote
  propagation peer before marking served payloads transferred, so peer transfer
  accounting is preserved even when the peer fetches before a prior offer row.
- Inbound propagation message-get serving now previews fetchable payloads and
  passes peer admission before mutating served counters, so peers rejected by
  static-only or capacity policy do not look like successful transfers.
- Inbound propagation message-get listing now also applies peer admission before
  returning non-empty payload ID lists, so rejected peers cannot enumerate
  queued transfers they are not allowed to fetch.
- Inbound propagation message-get `haves` handling now applies peer admission
  before purging matching local payloads, so rejected peers cannot delete queued
  transfers they are not allowed to acknowledge.
- Inbound propagation message-get `haves` handling now also records matched
  haves as received/completed work for the requesting propagation peer after
  purge, so reintroduced payloads are not queued back to peers that already
  declared them.
- Retained propagation payload listings now filter IDs already completed by
  the requesting peer, so `retain_synced_on_node` keeps payloads available for
  other peers without re-offering them to the peer that declared the haves.
- Link-based remote propagation downloads now wait for the final haves
  acknowledgement response after imported or duplicate payloads are reported,
  and also after all-known listings are acknowledged with purge-only haves, so
  node-side rejection or timeout is surfaced instead of reporting a completed
  download before remote cleanup is confirmed.
- Inbound propagation message-get purge-only requests now return the
  Python-style boolean success response after haves are applied, and payload
  purge cleanup preserves completed peer accounting for other peers while
  removing stale unhandled marks, so reintroduced payloads are not offered back
  to peers that already completed them.
- Inbound propagation message-get requests now mark wanted payloads skipped by
  the peer's transfer budget as transfer-limited completed work after peer
  admission, so oversized fetch attempts do not remain retryable queue entries.
- Inbound propagation message-get transfer-budget handling now leaves payloads
  skipped only by the cumulative response budget retryable for a later request,
  while still completing individually oversized wanted payloads as
  transfer-limited.
- Inbound propagation offer requests with too-short list payloads now follow
  Python's caught-exception nil response path without validating the link or
  admitting a propagation peer.
- Valid inbound propagation offers now answer Python's `False`, `True`, or
  wanted-ID list responses after peering-key validation without admitting the
  remote peer or queuing local propagation payloads before a real transfer or
  message-get admission point.
- Inbound propagation offers now validate every offered transient ID before
  applying any source-accounting marks, so malformed mixed offers cannot leave
  partial received/completed queue state behind.
- Inbound propagation message-get requests now validate every wanted and have
  transient ID instead of silently filtering malformed entries, so malformed
  mixed `/get` lists cannot fetch or purge queue state behind the rejected
  request.
- Inbound propagation offers now deduplicate validated offered transient IDs
  before building wanted-ID responses or applying source-accounting marks, so a
  duplicate offer cannot request or account the same payload more than once.
- Remote fetch and download imports now mark inactive source peers as received
  before later activation, so a propagation node is not offered back payloads it
  previously supplied just because it was not yet an active peer record.
- Remote import batches now deduplicate accepted transient IDs before applying
  peer queue and incoming-message side effects, so duplicate payloads in one
  fetch/download/sync response do not inflate peer queue accounting.
- Remote import batch byte accounting now uses the same deduplicated accepted
  IDs, so duplicate payloads in one fetch/download/sync response do not inflate
  transferred byte totals or source peer receive byte counters.
- Local propagation ingest now persists processed transient IDs separately
  from retained payload entries, so reintroduced payloads after purge or peer
  acknowledgement can refresh relay state without inflating local received or
  ingested counters.
- Propagation peer maintenance now expires local processed-transient markers
  after the Python six-message-expiry cache window, so duplicate suppression
  does not retain stale transient IDs indefinitely.
- Propagation payload ingest now enforces the configured node message-storage
  byte limit against retained propagation entries, using age, size, and
  prioritised-destination weighting while clearing retryable peer queue marks.
- Link-based remote downloads now wait for the propagation node's `/get` haves
  acknowledgement and surface peer/control errors, so failed remote cleanup does
  not look like a completed replication drain.
- Link-based remote propagation control waits now surface authenticated
  link-close peer/control signals immediately, so denied or closed remote
  fetch/download/sync requests do not sit until the request timeout.
- Remote fetch/download acknowledgements now use canonical propagation
  transient IDs for stamped payloads, so `/get` haves purge the peer's offered
  queue entry instead of acknowledging the stamped payload bytes under a
  different hash.
- Repeated remote fetch/download/sync imports now increment source peer
  incoming counts and receive bytes only for payload IDs not already marked
  received from that source, while still replaying known payloads into relay
  queues when their live marks were cleared.
- Repeated peer-origin propagation ingests now also avoid double-counting
  source peer incoming counts and receive bytes for already received payload
  IDs, while still refreshing relay queue marks for peers that need the
  payload.
- Remote peer-sync imports now accept transferred payload arrays from full
  Python-style responses where top-level `messages` is a peer counter object
  and payloads live under `propagation.messages`/`propagation.payloads`, as
  well as legacy top-level `messages`/`payloads` envelopes.
- Propagation purge cleanup removes deleted local payload IDs from active peer
  record snapshots, so restart/export state does not retain purged queue entries
  after the live peer marks have been cleared.
- Duplicate or replayed propagation queue attempts respect already-completed
  peer marks when updating peer record snapshots, avoiding restart/export drift
  that would reopen handled IDs as unhandled.
- Duplicate or replayed propagation queue attempts also respect case-variant
  completed live marks, so a handled, transferred, received, or
  transfer-limited ID cannot be serialized as retryable unhandled work through
  the stored peer key.
- Peer sync queue replay records preexisting live unhandled marks into the peer
  record snapshot even when the store did not insert new rows, preserving
  restart/export visibility for already-queued work.
- Peer activation now also snapshots preexisting live completed marks, so
  transfers recorded before the peer record exists survive restart/export as
  handled IDs once the propagation peer is active.
- Peer activation also merges case-variant preexisting live completed marks
  into the activated peer key before queue replay, avoiding restart/export
  drift when transfer accounting arrives before the peer record case is known.
- Selected propagation node activation now reuses the existing peer record case
  before queue replay and canonicalizes merged live marks, so caller-case
  variants do not leave duplicate peer queue rows.
- Peer unpeer cleanup now clears case-variant propagation marks as one peer,
  so completed marks merged during activation cannot survive teardown and
  reappear as handled work when that peer is later reactivated.
- Peer unpeer cleanup now also removes the peer from configured static
  propagation membership, so an explicit unpeer cannot be undone by the next
  static-peer activation pass.
- Peer unpeer cleanup accounting now also reads case-variant live queue marks
  as one effective peer before clearing them, so the response and event report
  the same handled/unhandled IDs and byte totals that teardown actually
  removes.
- Reactivating a persisted `unpeered` record clears stale serialized peer queue
  snapshots before the peer becomes active again, avoiding restart/export
  resurrection of pre-unpeer propagation work.
- Reactivating a persisted `unpeered` record also clears stale live completed
  propagation marks before queue replay, so still-local payloads are offered
  again after the peer rejoins as manual or configured static.
- Persisted `unpeered` non-static records now re-run peer admission before
  reactivation, so static-only propagation policy cannot be bypassed by a
  stale teardown record.
- Static peer activation now clears stale serialized queue snapshots when it
  revives a persisted `unpeered` record, so configured static peering cannot
  resurrect pre-unpeer propagation work on restart/export.
- Reactivating a persisted `unpeered` record now also clears stale sync
  backoff postponement fields, so rejoined manual or configured static peers
  are not blocked by pre-unpeer retry scheduling.
- Peer sync reactivation now bypasses stale pre-unpeer backoff postponements
  before admission and queue replay, so manual rejoins are not returned as
  postponed `unpeered` peers.
- Peer sync reactivation now also applies the active peer type even when a
  restored `unpeered` record has a future `last_seen` timestamp, so clock-skewed
  restart state cannot leave a successfully rejoined peer marked unpeered.
- Peer sync stale queue cleanup now removes matching unhandled and completed
  IDs from active peer record snapshots when the underlying propagation payload
  no longer exists, keeping export/restart state aligned with live queue
  cleanup.
- Peer sync stale queue cleanup now also treats case-variant live peer marks as
  the same peer, so stale unhandled or completed rows cannot survive under a
  caller-case variant and later reappear in restart/export state.
- Restored peer records now accept Python MessagePack binary
  `destination_hash`, handled, and unhandled IDs, prune serialized queue IDs
  whose payloads are missing during replay, and canonicalize/deduplicate the
  surviving IDs, avoiding restart/export drift when Python snapshot entries
  outlive or duplicate local propagation storage.
- Early transfer-limit decisions made before peering-key handling now update
  active peer record snapshots as completed work, keeping serialized state in
  sync with the live transfer-limited mark.
- Early transfer-limit handling now also ignores explicit "wants none" offer
  responses before peering-key gates, so oversized queued entries complete as
  transfer-limited instead of remaining retryable behind a postponed sync.
- Persistent peer sync now preserves explicit offer-response boundaries by
  leaving sync-limit-skipped IDs queued for the next offer instead of
  auto-transferring messages outside the peer's current response.
- Peer maintenance now replays payload-backed restored unhandled queue
  snapshots before choosing a sync candidate, so restart-loaded peers can be
  selected and transferred without waiting for a manual `peer_sync`.
- Peer maintenance rotation now also replays restored queue snapshots before
  low-acceptance drop decisions, so restart-loaded peers with pending transfer
  work are not rotated out as if their queues were empty.
- Shared unpeer cleanup now replays restored queue snapshots before computing
  and clearing propagation marks, so policy culls and explicit teardown do not
  discard restart-loaded peer queue work without cleanup accounting.
- Inbound propagation offers now mark already-known offered payload IDs as
  received from the offering peer after peering-key validation, so later peer
  admission does not queue those source payloads back to the sender.
- Valid inbound propagation offers now start the peer offer throttle window
  after peering-key and transient-ID validation, so repeated replication offers
  from the same peer take the throttled response path even when the peer changes
  the offered transient-ID set.
- Propagation ingest and Python-served alias ingest now reject payloads for
  ignored destinations before storing or queueing them, emit bounded
  `inbound_dropped` events through the RPC/SDK event stream, and enforce local
  replication policy before relay state is created.
- Inbound propagation message-get `haves` completion now applies only to
  locally known payloads or existing peer queue marks, preventing unknown haves
  from suppressing future propagation work for the declaring peer.
- The live Python compatibility gate now includes a Python-origin propagation
  `/get` haves-only case against Rust `reticulumd`, covering `true`
  acknowledgement, Rust-side payload purge, and suppression of retryable
  unhandled peer queue state for the declaring propagation peer, plus a
  Python-origin `/offer` case covering partial wanted-ID responses,
  repeated-offer throttling, and source-peer completed marks before broad
  peer/router interop is claimed.
- Link-based propagation-control waits now treat matching resource transfer
  failure and cancellation as terminal remote fetch/download outcomes instead
  of waiting for the generic response timeout.
- The live Python compatibility gate now also splits out a Python-origin
  `/offer` peer-queue lifecycle case, covering post-sync handled IDs,
  absence of retryable missing IDs, and cleared sync backoff after the Rust
  peer row is created by transfer.
- Pinned Python path-discovery interop now includes a scoped/tagged
  `rnpath-rs --on-iface --tag-hex` refresh over a learned Python delivery
  route, extending scoped daemon path-request dispatch/result evidence beyond
  local Rust-only mesh smokes.

## Current Release State

The v0.16.0 release train includes bounded announce-cache cleanup, persistence,
ZeroMQ readiness and WAL maintenance fixes. Production resource and multi-cycle
retention acceptance remain open. See [release notes](../release-notes-v0.16.0.md).

The v0.15.0 release train aligns 21 public packages and carries the delivery,
interface lifecycle, Bluetooth, bare-metal and embedded custody changes since
v0.14.0. Its software/artifact qualification does not close announce-cache disk
exhaustion (#678) or production resource acceptance (#663). See the
[release notes and operating limitations](../release-notes-v0.15.0.md).

The unpublished embedded custody API keeps application-domain classification
outside LXMF-rs. Generic `MessageKind::Application` retains persisted kind `1`;
R3AKT's mission classification lives in its shared mesh-delivery crate, with
translation owned by the embedding application. Protocol storage and handlers
stay shared by the daemon and embedded runtime. See the
[API migration note](../migrations/propagation-application-kind.md).

Stable v0.14.0 is the preceding published release. Its package alignment, opt-in
durable broker, migration requirements and qualification boundaries are
summarized [above](#v0140-release) and in the
[release notes](../release-notes-v0.14.0.md). The older records below retain
their original version and evidence scope.

Stable `v0.9.9` publication is historical. Stable `v0.10.0` publication is
complete on the software, hosted-PR, release-artifact, independent-interop,
provenance, OCI, and crates.io axes for immutable commit
`5436ee715f94f81e18abb0808cfca52fcd7cc9bc`. The performance comparison and all
four public performance assets are verified and tracked in
`docs/status/v0.10.0-release.md`.

Real-world evidence is already available for specific physical and external-client
rows: REM has exercised LXMF-rs on physical RNodes over LoRa and on two-phone
TCP paths; Sideband has been exercised in live phone HIL; Columba has a retained
passing bidirectional direct-LXMF gate; and RCH has live integration evidence.
Those proofs are bounded to the recorded versions and workflows. RNodeMulti,
Weave, VR-N76, the complete serial/TCP-Wi-Fi/BLE hardware matrix, public
I2P/public Reticulum operation, long soak, and release-specific client reruns
remain separate operational evidence tracks under #616/#624.

Rust also matches the pinned `pages.py::get_template` fallback for dynamic
template process failures: spawn/I/O/timeout/decode errors are logged and the
override is treated as unavailable, while stdout from nonzero exits remains
usable as in Python's `check=False` call. Unit regressions cover missing and
unlaunchable interpreters plus nonzero exit; a pinned-Python client over a
production TCP Link proves missing-interpreter fallback. Rust keeps a 2-second
and 256-KiB safety bound, which is documented as a deliberate divergence. The
broader #613 rendering and lifecycle acceptance remains partial.

## Active Execution Order

1. Keep the generated RNS 1.5.2 inventory and both parity matrices at zero
   partial or unmapped software entries as maintenance changes land.
2. Preserve exact-SHA Python-reference, independent-interoperability, and
   performance evidence for release-facing changes.
3. Treat physical hardware, public-network operation, and third-party clients
   as separate evidence programs for the v1.0 boundary.
4. Preserve the exact-SHA release ledger and evidence while maintenance work
   proceeds toward the next release boundary.

## Verification Baseline

- Primary CI: `.github/workflows/ci.yml`
- Pinned Python interop: `.github/workflows/verify.yml` (repository-native `cargo xtask hil` controller)
- Reference revisions are declared in `.github/workflows/verify.yml` and the
  repository-owned HIL case definitions rather than copied into status prose.
- Current run status belongs in GitHub Actions, not in this maintained document.
- A passing Python-reference workflow proves only the scenarios it executes.

## Status Rules

- `implementation=complete` requires active implementation; evidence is
  recorded independently and must name the validation level actually run.
- `hardware-unverified` must never be described as physical or production
  validation.
- A local model, RPC projection, or SDK state machine alone does not establish
  Python protocol/runtime parity.
- A passing interop workflow does not promote unrelated matrix rows.
- Update this file and the affected matrix in the same change.
- Keep implementation history in Git and historical plans, not in this file.

Preview.26 regression implementation now bounds dirty path-table saves to a
300-second minimum (configurable), delays cleanup startup, and seeds validated
canonical restore fingerprints. The regression package tracks the remaining
readiness/control and WAL connection increments and paired ingress evidence.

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

The preview.26 regression stack is available as PRs #695 (dirty persistence),
#696 (readiness/control and SDK deadline recovery), and #697 (WAL connection).
Paired 600-second musl ingress reduced persistence 210→1 runs and CPU
14.33→7.83%, but retention still caused memory/reclaim pressure, and logical
reads / aggregate writer wait worsened. Resource acceptance stays open.
A separate control stress achieved negotiate p99 1.087 ms during saves and
checkpoints; failed binds truthfully keep readiness at 503. Conditional PR 4
is deferred until repeated-cycle or phase-specific evidence establishes its
trigger. Details and prerelease evidence are in the regression package.

The #663 retained-state restart follow-up also checkpoints before configured
interface retirement removes the export identities, and fences later background
saves with a shared asynchronous persistence gate. Real signed-UDP route tests
fail on the prior shutdown ordering and restore successfully with the same live
interface after the correction, in both daemon feature configurations. The
checkpoint covers snapshot capture rather than later native arrivals; see
[shutdown evidence](../performance/path-shutdown-checkpoint-663.md).

The shutdown checkpoint also preserves replay hashes accepted after the route
snapshot: a separate hash-list-only save runs after native interface shutdown
and receipt draining, with background route persistence still fenced. The
deterministic late-Proof regression retains the original route snapshot bytes;
the accepted pre-retirement route boundary does not weaken replay persistence.

The #663 snapshot codec preserves exact Python bytes while eliminating the
whole-table MessagePack object tree and reserving counted output once. A
100,000-route native-export probe reduces remaining scratch peak from 54.48 MB
to 43.01 MB, with an extra metadata pass and a measured debug-time cost. This is
allocation evidence, not cgroup acceptance: c37's constrained regular stage added
four high events; exact-build retained-state recovery and hours-long no-continuing-
reclaim acceptance remain open. See
[the scoped measurements](../performance/path-snapshot-exact-output-663.md).

The #663 restart authentication correction retains validated source identities
while detached tunnel paths still reference them, and releases them after final
tunnel expiry. A signed-cache regression fails before the fix; an independent
actual TCP/service restart control preserves exact public keys and verifies fresh
bidirectional messages without scoped reannouncement after cleanup. This is a
focused debug-binary correctness result; final retained-state resource acceptance
remains open. See [the evidence](../performance/tunnel-identity-cleanup-663.md).

## Outgoing Link packet-signal isolation (#750)

Data ingress checks the outgoing Link ID before updating its packet-signal reading,
matching outbound proof selection. A native `handle_data` regression alternates
valid encrypted packets between two established outgoing Links and verifies exact
plaintext/event signals plus unchanged RSSI, SNR and quality on the other Link in
both directions. Interface/crypto policy is unchanged; this does not establish
physical RNode acceptance or promote a carrier parity row.
## Issue 663 retained-history read work (2026-11-08)

The completed b57/b360 four-hour ingress passed correctness, restart and retained
identity checks but recorded regular reclaim and growing logical-read work.
Announce retention now uses a persisted conservative bound to skip under-window
walks, validates mutation revisions before resuming bounded cursor work, and
seeks from the shorter indexed end after an exact new-window count. Current
newest-N, latest-peer and non-null stamp protection survive deletion/replacement,
restart and concurrent handles. The unchanged outbound retry query gains a partial
index excluding completed rows. This is local storage correctness/cost evidence,
not a Python wire-parity promotion or hours-long resource acceptance. Count-page
I/O, startup/index costs and residual daemon reads remain explicit in
[the controlled report](../performance/retained-history-read-cost-663.md) and
[the migration note](../migrations/announce-retention-bound-and-retry-index-663.md).

The ordinary message-budget check also uses a persisted conservative length bound.
Positive growth is charged before writes; deletion/uncertainty requires the original
exact SUM before any pruning decision. Native synthetic controls preserve NULL,
REPLACE/FAIL, rollback/reopen and individual-delete error semantics while bounding
under-cap prune work across retained populations. These measurements do not
attribute runtime reads or qualify production resources; see
[the design and controlled evidence](../performance/message-budget-bound-663.md).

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

## RDO owner binding v1 in Rust (RDO #1; 2026-11-19)

The new `rdo-core` crate implements the RDO shared-Identity owner binding v1
and now owns the deterministic CBOR codec and Identity arithmetic `rpp-core`
uses. It reproduces every `owner-v1` vector (Destinations, raw announce
lookups and rejections, re-signed revisions, all six owner-operation results),
and its `rns` feature resolves an object from only its Destination and serves
`/rdo/1/op` over identified Links. The network gate passes Rust owner/Python
client and Python owner/Rust client against Python RNS 1.3.8, with
byte-identical owner signatures. Rust path responses for registered objects
now carry the signed app data. Owner commits can be durable since 2026-12-24
(#862): feature `sqlite` stores revisions, heads and replay records in one
SQLite transaction before a result leaves the owner. Object private keys are
not stored. Stamp enforcement (#768) remains open; see
[rdo-core](../rpp/rdo-core.md). No Python parity row changes.

Since 2026-12-24 binding v1 is the legacy form, kept for `rpp-core`. `rdo-core`
also implements the candidate binding v2, which gives every object its own
Identity, with signed records and batch reads over one Link. Relationships have
optional roles, an owner can withdraw an object for good, with a list of the
objects that a withdrawn Relationship or Property named (RDO-0004), and a record
can carry a statement of which twin owns it. A node answers which Relationships and
Properties name an object, its own and those that other twins offered to it. It
reproduces every `owner-v2` and `relationships-v2` vector. Both bindings pass the network gate in both directions against Python
RNS 1.6.2 with stamps enforced, at a lowered announce cost.

## RPP 0.3 RC1 engine and Resource contract (#766, #767; 2026-11-19)

`reticulum-rs-transport` adds two public Resource APIs for application
protocols: a reader-backed send with explicit compression control and a
completion receiver registered before dispatch, and a per-Link inbound budget
(`LinkResourceAdmission`) that refuses over-size or over-concurrency
advertisements before any receiver state exists. Native regressions cover both.
The new transport-independent `rpp-core` crate implements the RPP 0.3 RC1 wire
profile: it reproduces every RC1 fixture byte (manifests with signatures,
commands, results, RDO publication records), rejects the codec/manifest
negative cases, and runs an in-process sender/receiver that resumes after a
simulated crash with the cached manifest and only the missing chunks, ending in
`complete_verified`. Its optional `rns` feature runs the engines over public
Link requests and native Resources; a two-transport loopback TCP test
interrupts a pull, resumes it over a new identified Link with the cached
manifest and reaches `complete_verified`. Python network interop, loss/LoRa
runs, REM priority lanes and the RDO network gate remain open; see
[the contract](../rpp/rpp-core.md). No Python parity row changes.

Since 2026-12-30 (#914) a publisher or inbox can keep its replay records on disk
(`ReplayCache::open`, `ShareNode::start_with_replay_dir`). It then refuses a copy
of a request that a clock up to 60 seconds ahead issued before the restart, and
new requests still run. Applications must opt in. Cancelling `run_pull` now closes
its Link, so a retry starts with a free window and asks only for the missing
chunks. Live mixed-carrier evidence stays open in #766.

## RNS 1.6.1 network stamp primitive (#768 WP1, 2026-12-19)

`reticulum-rs-core` gains `stamp`, a `no_std`-compatible port of the shared
algorithm in Python RNS 1.6.1 `RNS.Stamps`: fixed-point costs, targets,
fractional and legacy values, validity, and cancellable stamp and stamped-key
search, plus announce, path request and Link request stamp material. Vectors
generated from the pinned reference (`cff4d03fdbd6`) cover every capped
target, 348 digest values and validity probes, and Python-mined stamps and
keys; Rust-mined stamps were checked back against the reference. Nothing on
the wire changes yet: announce, path request and Link request stamping and
enforcement follow in the pieces listed in
[the plan](../goals/upstream-2026-11-parity/PLAN.md). No parity row changes.

## RNS 1.6.1 announce stamps on ingest (#768 WP1, 2026-12-19)

Both announce validators (`reticulum-rs-core` and `reticulum-rs-transport`)
now read the RNS 1.6 stamp trailer after the signature check. As in Python
`Identity.validate_announce`, a stamp that meets the required cost (23.5 by
default) is removed from `app_data` and its value and announced Link request
cost are reported; an insufficient or missing stamp leaves `app_data` whole.
Python 1.6.1 peers append the trailer by default, so their announce
`app_data` no longer reaches LXMF and other consumers with 18 extra bytes.
Enforcement is optional and off by default. Nine announces built and judged by
the pinned Python reference, at several required costs, are reproduced
exactly; a Rust-stamped announce was checked back with Python. Fabric does not
yet stamp its own announces. No parity row changes.

## RNS 1.6.1 stamps on own announces (#768 WP1, 2026-12-19)

`reticulumd` now stamps its own announces by default, as Python RNS 1.6.1
does (`TransportConfig::set_announce_stamp_emission`; the bare library config
leaves it off). Each destination mines one stamp (25.0 with Link cost 12.5 by
default) on half the cores at niceness 16, one destination at a time, so links and
keepalives stay on time while it mines (upstream uses every core), keeps it in `<storage>/stamps/<hash>.dstamp`,
a file Python RNS 1.6.1 also reads and writes, and appends the 18-byte
trailer. A destination's first-ever announce goes out unstamped at once and its
next scheduled announce carries the stamp, with no extra announce when mining
ends; restarts reuse the stored stamp. Stamped
announces validate in Python 1.6.1 and in both Rust validators. No parity row
changes.

## RNS 1.6.1 path request stamps (#768 WP1, 2026-12-20)

Path requests now follow RNS 1.6.1. Received requests are parsed in the
stamped 64-byte form and the 48- and 32-byte legacy forms, other sizes are
dropped as Python drops them, and the stamp is judged against 15.8; a request
without a valid stamp is still answered unless enforcement is turned on
(`TransportConfig::set_path_request_stamp_policy`). Own requests always carry
the transport id and, with `set_path_request_stamp_emission`, a stamp mined to
15.8; `reticulumd` turns this on. A relay forwards the origin's stamp unchanged
and marks unstamped requests with `0xFF` while it stamps its own. Nine
requests built and judged by the pinned Python reference are reproduced
exactly, and Rust-stamped requests validate in Python 1.6.1. No parity row
changes.

## RNS 1.6.1 Link request stamps (#768 WP1, 2026-12-20)

Link requests now follow RNS 1.6.1. The transport remembers the Link cost each
destination's latest validated announce carries and, when
`TransportConfig::set_link_request_stamps` turns stamping on, as `reticulumd`
does, draws X25519 keys off the runtime until the request key meets that
cost, for up to 15 seconds; a search that runs out sends an ordinary request.
A responder values every request key against its own Link cost and refuses
misses only when enforcement is on, which is off by default. Six keys judged
by the pinned Python reference are reproduced exactly, and Rust-stamped keys
validate in Python 1.6.1. No parity row changes.

## LXMF 1.3.1 stamp values and Link costs (#768 WP2, 2026-12-21)

LXMF stamps now follow LXMF 1.3.1. Delivery stamps, propagation stamps and
peering keys are judged with the shared RNS 1.6.1 fractional target, and,
as upstream does during its transition (`fbcb642`), the non-expanded
workblock is tried before the expanded one. Whole-number costs keep their
meaning (the target is still `2^(256 - cost)`) and costs above 100 clamp to
100 like `cost_to_fp`. Announce parsing reads the exact costs LXMF 1.3.1
adds (delivery slot 3, propagation slot 7) and accepts floats where Python's
`float()` does; the daemon keeps whole-number costs and rounds a fractional
one up, which a stamp then always meets. `reticulumd` announces a 3.25 Link
request cost on its LXMF delivery and propagation destinations, as
`LXMRouter` does, through the new `Transport::set_destination_link_cost`.
Rust still mines against the expanded workblock and announces whole costs
without the transitional exact slots. Verify now also runs the Direct,
Opportunistic and Propagated messaging cases in both directions against the
pinned Python RNS 1.6.1 and LXMF 1.3.1 with `[stamps] enforce_stamps = yes`,
so every announce, path request and Link request Rust sends must carry a
valid stamp; all six pass. No parity row changes; the rest of piece 5
(daemon options, RPC fields, the full matrix) is still open.

## Operator control over network stamps (#827, 2026-12-22)

`reticulumd` has a `[stamps]` section with the RNS 1.6.2 key names.
Generation (`stamp_destinations`, `stamp_prs`, `stamp_lrs`,
`always_stamp_lrs`) and inbound enforcement (`enforce_stamps`) are separate
settings. The default stays upstream-compatible: every announce, path
request and Link request is stamped, so RNS 1.6.2 peers accept the node, and
nothing is enforced, so older Fabric, RNS 1.6.1, the Rust tools and embedded
nodes still connect. `enforce_stamps = true` behaves as stock RNS 1.6.2; an
isolated mesh can turn generation off as an explicit opt-in. The daemon logs
the effective policy and shared-instance ownership at every start, refuses
unknown keys and warns about upstream keys it ignores. End-to-end tests
between configured transports cover each direction independently, the
absence of an unstamped fallback at an enforcing Link responder and a
restart that reuses the stored stamp. Operator guide, examples, rollback and
measured timings: [network stamps](../network-stamps.md). This lands the
configuration part of #821 item 2; per-interface costs, `lr_cost`, worker
settings, the Link stamp timeout fallback and tool and embedded stamping
remain with #821.

## LXMF 1.3.2 propagation node costs (#821, 2026-12-22)

A propagation node's own costs are fractional, as in LXMF 1.3.2, and default
to its values: stamp target 22.5, flexibility 3.0, peering cost 23.2 and
remote peering cost maximum 31.5 (previously 16 / 3 / 18, with no maximum
applied). `reticulumd` `[propagation_node]` and the Rust `lxmd` launcher read
`22.5`-style values instead of falling back to the defaults, raise a target
below 13.0 to 13.0 as `LXMRouter` does, and `reticulumd` gains
`remote_peering_cost_max`. Ingest validates propagation stamps at the exact
fractional minimum (target minus flexibility, 19.5 by default) and peering
keys at the exact peering cost. The node announces the ceiled costs in slot 5
and the exact ones in slot 7, as LXMF 1.3.2 does. `lxmf-wire` accepts
propagation announces whose transfer and sync limits are floats (Python
checks them with `int()`, and `lxmd` sends `256.0` after reading
`propagation_transfer_max_accepted_size` with `as_float`); before, such a
Python node was ignored. Status and SDK surfaces report the costs as numbers
(integers when whole). Pinned evidence: a byte-for-byte LXMF 1.3.2
`get_propagation_node_app_data` vector and the 9.25-cost LXMF 1.3.2 stamp
vector accepted at 9.25. Remote peers' costs are still kept as the ceiled
slot-5 integers, so Rust mines a peering key or propagation stamp for a remote
node at `ceil(cost)`, which the remote accepts.

## Network stamps in the Rust tools (#821, 2026-12-22)

`rncp`, `rnsh` and `rngit` (service and client) now stamp their announces,
path requests and Link requests as RNS 1.6.2 tools do, so a stamp-enforcing
1.6.2 peer no longer drops them. Mined announce stamps are kept beside the
`--identity` file or in `--stamp-store`, so the 25.0 search runs once per
destination. `--no-stamps` sends everything unstamped for meshes on RNS
1.6.1 and earlier; the pinned RNS 1.5.4 tool suites use it, because the
25.0 search at startup stalled the pinned Python `rngit` client about one
run in five (it sets its Link established callback after sending the
request, so a proof that arrives first under load is lost). New strict
tests run `rncp` both ways against Python RNS 1.6.2 with enforcement on,
starting from stamps mined ahead of time. `independent-interop-node` stays
unstamped: its peers (rns-rs, reticulum-go) do not use stamps. Embedded
nodes remain with #821.

## Announce stamps on embedded mini nodes (#821, 2026-12-22)

`rns-embedded-mininode`, the embedded crate that sends Reticulum announces
itself, now stamps them as RNS 1.6.2 does once it holds a stamp. A stamp
mined elsewhere over `announce_stamp_material()` is taken with
`set_announce_stamp` (it must reach 23.5), or the node finds one with
`search_announce_stamp` in bounded slices of candidates. The stamp is kept in
the node snapshot and checked against the destination when restored. A
stamped mini node announce is accepted by Python RNS 1.6.2 with enforcement
on. Until it holds a stamp the node announces unstamped. The node sends no
path or Link requests. `rns-embedded-runtime` and `rns-embedded-ffi` speak
their own framing to a host-side peer and send no Reticulum packets, so RNS
stamps do not apply to them.

## Link request stamp edge cases (#821, 2026-12-22)

A Link request whose stamped-key search runs past `lr_stamp_timeout` is no
longer sent unstamped: the Link closes with the new
`LinkCloseReason::StampFailure` (`0x04`, Python `Link.STAMP_FAILURE`) and no
request goes out, as `Link.__stamp_failed` does; the next attempt retires it
and searches again. The Link cost a destination announced is now restored
from its cached announce when the persisted path table is restored, judged
against the node's own announce stamp cost, so after a restart a request to a
destination that asked for more than 12.5 is still stamped to its cost
instead of falling back to 12.5 and being refused. A cost heard from a newer
announce since start is kept. Upstream also keeps the cost for known
destinations without a stored path; Fabric does not yet.

## Per-interface stamp costs (#821, 2026-12-22)

An interface entry's `destination_cost` and `pr_cost` (RNS 1.6.2
`Interface.destination_cost` / `pr_cost`) are now read instead of ignored.
Announces and path requests arriving on that interface are judged against
them in place of the `[stamps]` values; `enforce_stamps` still decides
whether a miss is dropped. The costs are clamped to `0..=100` and refused
when not finite, are copied onto clients a listener accepts, follow a
hot-applied reload, and are what the node reports for that interface in an
extended tunnel synthesis, as `Transport.synthesize_tunnel` does. Interface
discovery records do not carry them yet, so Rust discovery neither
publishes them nor filters auto-connect on them.

## Slow peers no longer hold the transport locks (#861, 2026-12-23)

A direct packet for an interface whose 128-slot send queue is full used to
wait up to 200 ms with the transport handler and interface manager locked, so
one peer that stopped reading held up every Link, lookup and announce on the
node, packet after packet. The dispatcher now parks such a packet behind the
queue, in order, for the same 200 ms and returns at once. At most 128 packets
are parked per queue; past that, direct packets are dropped.

Link, Channel, request and Resource senders on this node still wait for room,
but before they take a lock. A request that is answered, cancelled or closed
during that wait is not sent. A peer that takes nothing for 200 ms is
remembered as stalled, and sends to it fail at once until its queue moves. A
Link fan-out serves peers with room first. A subscriber that keeps reading,
only slowly, still slows its publisher to its own pace: per-subscriber queues
with a drop or replay policy remain open in #861.

## Relayed path requests (#858, 2026-12-23)

A relay now checks and spends the announce budget of each interface it sends
an unknown path request on, as Python's `Transport.request_path(on_interface,
recursive=True)` does. It used the requesting interface's budget before, so a
busy requester blocked every other interface, and a request from TCP went out
on a slow radio without regard to that radio's cap.

When no interface sent the request, the next retry is relayed instead of being
batched onto it until the discovery expires (30 seconds by default). RNS 1.6.2
swallows such retries for 15 seconds, so this goes further than the reference.
Requesters keep waiting, so an announce still answers them. A request sent on
some interfaces but over budget on others is still not repeated on the
latter before it expires, as upstream. Over-budget requests were dropped
until the queue described under the next heading.

One interface may have at most 1,024 unanswered lookups waiting, and a stamped
RNS 1.6 path request (64 bytes) no longer counts as a protocol violation.

## Announces to TCP clients (2026-12-26)

A client accepted by a TCP server interface now gets each relayed announce once.
Like Python (`PATHFINDER_R`), the transport repeats an announce after about five
seconds unless it hears a neighbour pass it on. End devices never do, so they
got every announce twice: on a public hub, 47 of the 126 announces a phone
received each minute were repeats. A client that connects after the first copy
still gets the second; recovery after a relay restart depends on it. The first
copy travels on the client's own TCP stream, so otherwise the repeat only
helped a client whose send queue was full. Such a client now waits for the
destination's next announce or requests a path. This differs from the
reference and has no setting. Outgoing TCP connections, radio and other
interfaces, and local shared-instance clients keep the repeat.

## Links without a session (2026-12-24)

A Link has a session key from its handshake until it closes. Without one,
`Link::encrypt` and `Link::decrypt` used to fall back to an empty key. They now
return `RnsError::ConnectionError`, as `RNS.Link.encrypt` raises, so an answer
that is ready after the other end closed its Link is not sent, and nothing is
accepted on a Link that is pending or closed. `Transport::send_response` reports
the error to the caller.

`resource::build_resource_request_packet`, hidden from the documentation, now
returns a `Result`.

## Queued lookups and shorter waits at relays (#858, 2026-12-24)

A relayed path request that is over an interface's announce budget now waits
for that budget. RNS 1.6.2 drops it, and so did Rust. A drop at the second relay
cost 30 seconds, because the first one ignored retries meanwhile. With the
defaults of `reticulumd` on loopback TCP, two relays resolved 16 to 205 of 1,000
unannounced destinations in a minute; now they resolve all of them in 3 seconds.

What an interface sends does not grow: lookups and announces still share
`announce_cap`, 2% of `bitrate`. The limits on waiting are:

| Limit | Value | Reason |
|---|---|---|
| Time | A lookup waits only if its turn comes within the path request timeout, 30 s, or more on a very slow medium | Nobody waits for the answer after that. This is what limits radio: at 1,200 bit/s one lookup waits, at 62.5 kbit/s about 70, at 10 Mbit/s as many as the next limit allows |
| Number | 1,024 lookups for each requesting interface | As many as may be unanswered. One needs about 0.6 kB, shared by all interfaces it waits on |
| Fairness | Requesting interfaces take turns, and so do lookups and announces | A flood from one neighbour delays only its own lookups |

A lookup that has no room is dropped as before and its next retry is let
through. One that is answered or expires while it waits is not sent. Egress
control (`ec_pr_freq`) also holds for waiting lookups, and ingress control is
unchanged. A worker sends each lookup when the budget allows it instead of at
the next announce tick, a second later. Library callers get the queue with
`InterfaceManager::relay_path_request`.

A relay now waits for the proof of a Link request as long as Python does: six
seconds for each hop left, plus the time of one packet on the outgoing
interface. It was 600 seconds, checked every 90. Until then the relay kept the
path to a destination that had restarted elsewhere. The link table is checked
every second. `set_link_proof_timeout_secs` still fixes the wait, and a request
handed to a shared instance, whose distance is unknown, still waits 600 seconds.

Known limit, as upstream: each destination has a path of its own, so the first
Link to each destination of a restarted node can still time out.

## Path answers sent when they are due (2026-12-26)

A relay that knows the path to a destination waits 400 ms before it answers a
path request, and 1.9 seconds for a requester on a roaming interface, so that
better placed nodes can answer first. Those waits are Python's
`PATH_REQUEST_GRACE` and `PATH_REQUEST_RG` and have not changed. The answer then
waited for the next announce tick, which comes once a second. RNS 1.6.2 checks
once a second too. A worker now sends each answer when its wait ends, so an
answer takes 400 ms instead of up to 1.4 seconds.

An announce that a save has moved to disk is read back right after the request,
in batches of 32. It was read at the announce tick, at most 32 a second, so a
burst of requests after a restart could wait much longer. Ordinary announces keep
their schedule.

Known limit: a stock Python relay still answers at its next check. Python also
skips the wait for a requester or a destination that is a local client of the
relay; Rust waits 400 ms for them as well.

## TCP_NODELAY on plain TCP (#861, 2026-12-23)

`TcpClient` and the streams a `TcpServer` accepts now disable Nagle's
algorithm by default, as Python's `TCPClientInterface` and
`LocalClientInterface` do. Until now only the Backbone and I2P-tunneled
profiles did, so `tcp_client`, `tcp_server` and shared-instance `local`
interfaces could hold a small packet back until the peer's delayed ACK.
Library callers can opt out with
`with_socket_tuning(TcpSocketTuning::default())`. Python's keepalive probes
and 24-second user timeout on plain TCP remain a gap.

## Delivery proofs on Links (#860, 2026-12-23)

Plain data received over a Link is now proven only when the receiving side
asked for it, as `RNS.Link.receive` does. Fabric used to sign and send a proof
for every such packet, so an event fan-out over Links cost a signature, a
return packet and a verification per event. A Link accepted by a local
destination follows that destination's `ProofStrategy`, also when it changes
while the Link is up. A Link opened from here proves nothing until its owner
calls `Link::set_proof_strategy`. Channel messages are still always proven;
requests, responses and Resources keep their own acknowledgements.

`reticulumd` asks for proofs where Python's `LXMRouter` gives them: on its own
and its services' `lxmf.delivery` destinations, for uploads to its propagation
node, and on a direct Link it opened and identified on, over which the peer may
answer. Without that, senders would no longer see "delivered" for messages sent
over a Link.

Library callers that relied on the unconditional proof must now set
`ProofStrategy::All` on their destination. This includes hosts that register
their own `lxmf.delivery` destination. A propagation upload is still proven
before its stamps are checked, while Python proves it afterwards.

## Split Resource segments built off the locks (#863, 2026-12-24)

Segments after the first are no longer built when the preceding proof arrives,
under the transport handler and Link locks. One segment per transfer is prepared
ahead on the blocking pool, as `RNS/Resource.py::__prepare_next_segment` does on
a thread; the first segment is built without the Link lock too. A build that is
still running when its turn comes delays only its own transfer. Cancellation,
rejection, Link closure and shutdown during a build end the transfer at once and
discard the result, a reader error or panic ends it with `OutboundFailed`, and a
receiver now also accepts an initiator cancel that names the segment it
completed last. The wire format is unchanged.

`cargo run --release -p reticulum-rs-transport --example resource_split_send`
measures it. For 50 MiB of random bytes on loopback TCP, with compression, the
99th percentile echo latency on another Link of the sender fell from 178 ms to
1.3 ms (two runs each on an idle 4-core VM). Without compression the transfer
went from 49 to 67 MiB/s. With compression it stays at 8 to 10 MiB/s, bounded by
one bz2 stream per transfer. Mixed-peer Resource tests pass
locally against Python RNS 1.6.2 with its stamp enforcement switched off, and
split `rncp` transfers in both directions with it on.

## Link requests held for a restarted destination (#889, 2026-12-26)

A relay that gets a Link request addressed to it, but has no path or one that
ends at a closed connection, now holds the request for up to 6 seconds and asks
for a new path, again every 2 seconds. It sends the request on as soon as the
path is there. Before, the request was lost, and other relays dropped its
repeats as duplicates, so the client waited about 30 seconds for its Link to
time out, once for every destination of the node that restarted.

Python drops such a request, so this goes further than the reference. The wire
format is unchanged. A relay holds at most 1,024 requests, searches only for
interfaces whose path requests it would relay too, and stays within the announce
budget. It can't help while the old connection still looks open, or behind a
stock relay next to the destination: the old timeouts apply there.

In the RDO network test on loopback, with Fabric relays, all 400 objects of a
restarted node are found again in 1.1 to 1.7 seconds (34 before), also with 50 ms
of round trip or default stamps. The first is found within 2.6 seconds, also when
the node is still starting.

## Resource retry budget restored on progress (2026-12-30)

An inbound Resource segment now fails with `retry_limit_exhausted` only after
its stalls in a row reach the retry limit. Before, stalls were counted over the
whole segment, so a slow transfer that kept progressing still failed. An
accepted part or a matching hashmap update restores the budget, as
`RNS/Resource.py` does in `receive_part` and `hashmap_update_packet`.

Python also restores it for duplicate and unmatched parts. Fabric does not,
because those parts do not advance the transfer, and one that matches nothing
may belong to another transfer. Unit tests cover all four cases; there is no
live slow-link trace. The wire format is unchanged.
