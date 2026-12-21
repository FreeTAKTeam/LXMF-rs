# LXMF 1.2.0 compatibility delta

Issue: [#648](https://github.com/FreeTAKTeam/LXMF-rs/issues/648).
The baseline remains LXMF `727830cefda83d9c6e3982b48675425f3f988f9c`;
the additional target is `c3ff2d6dc2f256daab896dadc044dd5a913ecbb7`.
Both use RNS `99de23c040d507e3fefca19e87b182302902725d` for these fixtures.
The [pin-to-target comparison](https://github.com/markqvist/LXMF/compare/727830cefda83d9c6e3982b48675425f3f988f9c...c3ff2d6dc2f256daab896dadc044dd5a913ecbb7)
includes accumulated changes; this table does not attribute every row to 1.2.0.

| Upstream behavior | Rust owner and disposition | Evidence and remaining boundary |
| --- | --- | --- |
| Correct opportunistic serialized content budget: 287, removing the extra timestamp | `lxmf-core` constants and delivery selection; covered locally | Eighteen exact-pin size fixtures include title, fields and stamps. Core/runtime/daemon tests compare 398/399/400 full-wire bytes and mode selection. |
| Medium-aware request debounce, path and delivery waits, attempt limits, awaiting-path wakeups | Shared `DeliveryTiming`/`DeliverySchedule`, daemon path history and retained delivery owners; implemented locally | Exact measurement/decision fixtures, 66 Opportunistic snapshots and native discovery/retry tests pass. The additional 47-case/263-row Link adapter passes against the production admitted owner. Native watchdog and physical slow-interface reliability are separate claims. |
| `PN_META_IMPL_NAME = 0xFE` and string implementation/version metadata | `lxmf-core` announce encoder/parser and daemon announce producer; locally qualified | Old/new/unknown/malformed fixtures pass. Both clean mixed-peer matrices pass: target Python's `lxmd`/`1.2.0` is ingested, baseline missing values remain absent, and both Python peers decode Rust's actual `reticulumd`/`0.14.0` wire metadata. |
| Sequential outbound processing and recovery when notification callbacks fail | Existing retained scheduler and sole receipt worker; external `EventSinkBridge` notifications remain outside committed storage locks | Canonical public SDK/ZeroMQ qualification now passes two real send failures, external sink error/panic and subsequent signed native delivery through the same client. Status, replay and persisted terminal outcomes remain coherent. The sink is enabled via public configure; startup field propagation is not claimed. |
| Peer stamp minimum changes from the erroneous zero floor to `max(0, cost-flex)` | Existing peer owner uses `saturating_sub`; covered arithmetic | Focused minimum-cost regressions and Python fixtures cover underflow and positive floors. This does not establish autonomous network offers. |
| Missing Opportunistic packet receipt no longer raises while installing a callback | Retained Opportunistic owner handles no-route explicitly; covered bounded Rust behavior | Unused correlation is removed; pending status and the existing retry budget remain owned. Rust status vocabulary and cancellation are explicitly stronger than the Python callback behavior. |
| Python lxmd's default accepted delivery size drops from 1 MB to 1 KB | Mixed-peer Resource lane explicitly configures the same 1 MB receiving policy at both pins | An initial target run correctly rejected the 16 KB Resource under the new default. Configured Resource interoperability must not be described as matching every default limit. Rust default-limit alignment is not claimed by these four slices. |
| Per-message file writes gain a lock, unique temporary file, flush, best-effort fsync, replacement and cleanup | **Implemented locally:** `WireMessage::pack_to_file`/`pack_storage_to_file` (`lxmf-wire` `message/file_export.rs`) and the lxmd inbound file sink (`lxmd/atomic_file.rs`) write a `create_new` temporary file named `<name>.tmp.<pid>.<unique>` in the target directory, flush, fsync best-effort (failure logged), rename over the target and remove the temporary file on any error. Each writer owns its temporary file, so no per-message lock is needed for the same no-partial-target guarantee | `lxmf-wire` `tests/file_export.rs`: `pack_to_file_round_trips_and_leaves_no_temporary_file`, `pack_storage_to_file_round_trips_and_leaves_no_temporary_file`, `pack_to_file_replaces_existing_target_completely`, `pack_to_file_into_missing_directory_returns_error_without_files`, `failed_replacement_removes_temporary_file_and_keeps_target`, `pack_to_file_rejects_path_without_file_name`; lxmd `atomic_file` unit tests cover replacement, failed rename cleanup and a missing directory, and `inbound_message_file_replaces_previous_file_without_temporary_files` covers the inbound sink. Crash or power-loss durability is not fault-injected, and no Python file interop is claimed. |
| Router cache/statistics/ticket/peer persistence uses replacement and locked snapshots | Existing `MessagesStore` writer and transactions own database-backed values; partial evidence | Do not duplicate Python cache filenames. Restart and fault tests must be mapped per value; the native custody tests cover dispatch/custody, not every Python cache. |
| Unpacking records the source identity's blackhole state; inbound router rejects before ticket processing/storage | **Implemented locally:** `drop_if_source_blackholed` (`reticulumd` `inbound_delivery_events_parts/source_blackhole.rs`) resolves the source destination's identity from the transport and checks the transport identity blackhole owner before stamp/ticket evaluation, signature annotation, ignore policy and storage on Direct/Link and Opportunistic packets, Direct Resources, locally decrypted propagated messages and fetched/downloaded propagated messages. Drops log the source and identity hashes and emit `inbound_dropped` with reason `source_blackholed` and the redactable `source_hash` key. Unknown source identities are not blackholed, as in Python | `reticulumd` binary tests: `direct_packet_from_blackholed_source_is_dropped_before_storage`, `opportunistic_packet_from_blackholed_source_is_dropped_before_storage`, `direct_resource_from_blackholed_source_is_dropped_before_storage`, `direct_packet_from_unblackholed_source_is_still_delivered`, `locally_decrypted_propagated_message_from_blackholed_source_is_dropped`, `fetched_payload_from_blackholed_source_is_rejected_before_storage`, `downloaded_payload_from_blackholed_source_is_rejected_before_storage`. Python proves a delivery packet before `lxmf_delivery`; Rust keeps its existing rule that a rejected packet gets no transport receipt, as for ignored sources. Locally propagated drops are marked processed like Python's delivered transient, but before peer activity accounting. No live Python interop is claimed. |
| GROUP encryption description changes from AES-128 to AES-256 | Not applicable to the inspected SINGLE/Direct metadata; native Fernet already defaults to AES-256 | SINGLE and Direct correctly remain Curve25519. AES-128 requires its explicit feature. Generic GROUP descriptor parity is not claimed; this text delta does not require changing Link ciphers. |
| An unanswered autonomous-peer path request waits 7.5 seconds, then adds 720 seconds of backoff and clears `alive` | **Confirmed autonomous-peer gap:** management maintenance is a local RPC path | Claiming a management backoff before local `peer_sync` is not this path-wait/Link transition. No production autonomous outbound `/offer` caller is present. |
| Empty, filtered autonomous offers return before sending `/offer` | **Confirmed autonomous-peer gap** | Inbound offer handling, empty local synchronization results and `/pn/peer/sync` tests cannot establish suppression of an outbound network offer. |

`lxmf_1_2_0_link_traces.json` now contains 47 controlled Python scenarios and
263 snapshots. Five additions characterize creator-bound propagation signals,
including proof-before-retirement, retired creators, replacement Links and
malformed input. The production-owner adapter consumes every snapshot with declared inputs and
explicit monotonic-cancellation projections.
Actual Rust handshakes, packet/Resource proofs and blocked SQLite commits have
separate native tests; they are not Python interoperability results.

The retained native packet observer accepts late proofs after timeout/teardown
while its original key remains owned. Terminal SQLite state remains monotonic
after cancellation. Those are deliberate stronger Rust boundaries. The signal
decoder has a 32-container safety budget; deeper extra values are ignored and
leave the observer armed. These differences must remain visible in comparison
results instead of being counted as exact Python matches.

Clean candidate `5a0a30f55eac94f6bf5dcb7963f5be28771a8abd` passes both full
30-case matrices (23 live Python/Rust, seven local policy cases each), with no
skips or ignores. Reports and exact invocation/reference/environment records are
under `target/interop/item3/5a0a30f5/{baseline,lxmf-1.2.0}/matrix.json`.
Direct, Opportunistic and propagated messages pass in both directions. Native
Resource delivery and typed propagation custody are checked separately from
stored recipient content; a later negative terminal, event-stream gap or missing
native proof fails the evidence gate. The eight predeclared native input-barrier
stress iterations also pass all 47 scenarios/263 snapshots.

These results qualify the four approved slices, not every accumulated Python
change in this ledger. The default size, persistence and autonomous-peer
boundaries above remain explicit. Atomic per-message file export and the inbound
source-blackhole check were added later as local, test-backed behavior; they were
not part of the 30-case matrices or the hosted runs below. Workspace
tests and all-feature Clippy pass. Release-check reaches the existing published
ZeroMQ/UUID conflict after its software test stages; it is not a release pass.

The [roadmap](current-roadmap.md), [parity matrix](lxmf-parity-matrix.md) and
[execution contract](../goals/open-issues-2026-10/LINK-OWNER.md) remain authoritative.
Item 3 merged in [PR #673](https://github.com/FreeTAKTeam/LXMF-rs/pull/673)
at `9c27747753488ed950c52a2c7717ddec14478786`, after final-head review and
verification of 20 successful hosted checks and one deliberate publication skip.
Hosted baseline compatibility passes 30/30 and PR HIL passes 23/23 on first
attempts. The independent peer gate retains three known peer failures and two
dependency-blocked cases alongside 79 passes; it is not full peer conformance.
