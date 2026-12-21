# Reticulum 1.5.5 feature update for LXMF-rs v0.13.0

The update target is the official Python Reticulum `1.5.5` tag, peeled to
`7f2b3b9b524c9386316379af1313b43a5e4f7a5d`. Compare that tag with the
official `1.5.4` tag for the changed behavior below. This is a feature-update
ledger, not a claim of complete Python Reticulum parity. The tested RNS 1.5.2
release baseline and the historical pinned 1.5.4-dev #605 feature record remain
separate until their reference policy is deliberately changed.

| Changed upstream behavior | Existing Rust owner | v0.13.0 work |
| --- | --- | --- |
| `rnstatus` named attach/detach/reload and `enable_interface_management` switch | `rns-tools` `rnstatus`; `reticulumd` configuration and hot-apply bridge; `rns-rpc` | v0.13.0 implements named operations for `tcp_client`, `tcp_server`, `udp`, and `pipe`, with local-start readiness, child-worker teardown, failure/rollback reporting, and focused CLI/RPC/loopback regressions. Other interface kinds remain explicit follow-ups. |
| Discovery auto-connect accepts only Backbone announcements from verified `RNS` 1.5.2+ by default, with explicit unverified override; `rnstatus` stale/unknown display is opt-in | `rns-transport` discovery; `reticulumd` policy; `rns-tools` `rnstatus` | Add implementation/version retention, safe qualification, override, display flags, and focused tests. |
| Empty/ambiguous `None` IFAC values are not published or adopted; I2P discovery config adds `.b32.i2p` | `rns-transport` discovery; `reticulumd` publish/config examples | Add IFAC sanitation and legacy-record regression. Rust I2P example already uses `.b32.i2p`; retain its test. |
| rngit permits Markdown download converted to `.mu`, and counts readable work documents in scope links | `rns-tools` `rngit_parts` page media and work pages | Add bounded conversion and permission-filtered counts/links with pinned-Python Link evidence. |
| Local client initializes owner and bitrate before connecting; detach stops listener/reconnect workers and spawned children inherit policy | `rns-transport` local and interface workers | Audit existing Rust lifecycle, add regressions only for uncovered equivalents. |
| Link request timeout and rejection can fail receipts still in `SENT` state | `rns-transport` Link/request path | No equivalent retained state at v0.13.0. The later item-4 follow-up adds a Link-owned receipt book, native phases/cleanup and exact-target guard evidence; see REQUESTS.md below. |
| Default announce cap is a percentage, including virtual children | `rns-transport` interface manager | Existing 2% default and child inheritance are present; verify with focused tests. |

## Release evidence and remaining gaps

The focused Rust `rns_1_5_5` tests pass for discovery metadata, legacy IFAC
sanitation, Backbone auto-connect qualification, converted rngit downloads, and
readable workdoc counts. The full rngit binary suite passed (96 passed, 43
pre-existing pinned-reference tests ignored). The ignored, exact-tag Python
1.5.5 Link test was run locally against commit
`7f2b3b9b524c9386316379af1313b43a5e4f7a5d`: it received `README.mu` from
the Rust server with bytes matching Python's MarkdownToMicron on that fixture.
The same exact-tag check is now in normal Verify CI. This is one converted
download trace, not general Markdown renderer parity.

The discovery library planner applies the 1.5.5 safe default. The later item-4
native checkpoint now consumes it in the existing interface mutation worker and
creates prepared live clients. Three exact-target Python process cases now pass
for both default policies and Python's explicit override, including honest Rust
metadata, exact recipient content/native provenance and separate sender receipts.
`rnstatus --discovered` shows filtered human
rows while JSON retains the unfiltered discovery set, matching the Python
display boundary. The Rust publisher already requires `publish_ifac` and
configured IFAC fields; encoding now drops empty or literal `None` values. The
sample I2P discovery entry already uses `.b32.i2p`.

The item-4 preparation now reads startup configuration once for all typed views,
with a private, independently falling-back unverified override. An additive
policy-aware initial planner reserves names and applies endpoint exclusions.
A controlled exact-target comparison passes 78 qualification cases, nine
endpoints and sequential name collisions; large numeric version components
retain Python's ordering against the fixed 1.5.2 minimum. The override now feeds
native admission, initial/persisted/periodic paths and monitoring. Bounded native
tests cover exact packet provenance, blackholes, operator suppression, contention
and teardown; trusted bootstrap composition covers four managed kinds plus
private Backbone clients. Broader family recovery remains open in
[DISCOVERY.md](../goals/open-issues-2026-10/DISCOVERY.md). The Rust
publisher retains its honest LXMF-rs implementation metadata.

Local-client forced bitrate is applied before the accepted stream worker runs,
and virtual children inherit their parent's initial announce cap and policy.
At v0.13.0 Rust had no equivalent retained pending Link request state. The later
item-4 follow-up adds the native receipt book and packet/Resource owner described
in [REQUESTS.md](../goals/open-issues-2026-10/REQUESTS.md), with exact 1.5.5
controlled guard comparisons, native signed ACK/Resource phase tests and real
rncp/rngit baseline/target traces. These bounded software checks do not complete
the broader transport/discovery acceptance. The subsequent common child-policy
slice also propagates live mode, outgoing, gravity and announce pacing through
registered descendants, with native dispatch/queue/routing controls. Existing
queue timestamps/deadlines and PathTable entries remain committed. This qualifies
the shared owner, not all carrier-specific lifecycle or Python process transitions;
those boundaries are not hidden by the 1.5.5 feature pin.

Named attach/detach/reload now has focused local tests for real TCP listener
operations, failed bind and pipe spawn, reload rollback, disabled policy,
duplicate/missing/unsupported names, RPC completion, and CLI error exits. The
new `manage_interface` RPC waits for completion; existing `set_interfaces`
still acknowledges queue admission before startup readiness and must not be
presented as the new feature. HTTP and both ZeroMQ ingress paths dispatch the
synchronous completion wait off Tokio's reactor; single-thread ZeroMQ
regressions cover the two paths. The built-in rngit
Markdown converter covers common syntax but not Python's full table and
syntax-highlighting behavior. The code-identical release candidate passed an
uninterrupted local `cargo xtask release-check`, including 3,021 nextest
tests. [PR #651](https://github.com/FreeTAKTeam/LXMF-rs/pull/651) merged; its
exact head passed normal CI, independent interoperability, and Verify.
The integrated commit `fbc75b86e15550722923b366398f0a4116182894`
passed [CI](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/37124456558)
and [Verify](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/37124456451).
The annotated `v0.13.0` tag peels to that commit. The
[GitHub release](https://github.com/FreeTAKTeam/LXMF-rs/releases/tag/v0.13.0)
is public, and tag-level
[independent interoperability](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/37126480810)
passed with its bounded, published evidence.

The official [Reticulum changelog](https://github.com/markqvist/Reticulum/blob/1.5.5/Changelog.md)
highlights live interface management, rngit converted downloads/counts, corrected
I2P examples, and the local-client startup race. The source delta also includes
the discovery/IFAC, lifecycle, and Link changes above. Documentation/editorial
changes and Python-specific implementation details are not independent Rust
features. #608–#614 remain visible parity follow-ups; #616 physical, client,
and public-network acceptance stays outside this feature update.

## #649 residual

This section closes out the unticked
[#649](https://github.com/FreeTAKTeam/LXMF-rs/issues/649) checkboxes against
the same exact 1.5.5 tag. Each row is judged from the current code and tests,
not from search misses. "Here" means the `corvo/rns-1.5.5-residual` change.

| #649 checkbox | Disposition | Evidence or reason |
| --- | --- | --- |
| 1. Test attach, repeated detach, reload, unknown interface, failed configuration, reconnection; cleanup, unrelated traffic, monitoring | Done (implemented here for the gaps) | Existing: `named_management_attaches_reloads_and_detaches_real_tcp_listener`, `named_management_failed_reload_restores_previous_listener`, `named_management_failed_startup_leaves_interface_detached`, `named_management_rejects_missing_and_unsupported_names`, and `native_owner_detach_suppresses_wakeups_until_successful_configured_attach` (discovery observations and a failed configured attach cannot resurrect an operator-detached interface). Here: `named_management_repeated_detach_unknown_names_and_reattach_leave_bystander_running` (second detach and reload after detach return NotFound, unknown names for all three operations, an unparsable config file starts nothing, an unrelated listener and its accepted child keep accepting, reattach accepts again, child workers drop with their parent) and `named_management_detached_reconnecting_client_never_dials_again` (the 1.5.5 TCP client detached-reconnect fix). Bounded to the four live-managed kinds. |
| 1. Configuration inheritance, including `internal_forced`, across reload and spawned interfaces | Done (implemented here) | `internal_forced` is not configuration: it lets Discovery call detach/attach/reload while `enable_interface_management` is off. Rust keeps that switch only at the operator entry (`named_management::dispatch`); native discovery admission, bootstrap disable and automatic teardown call the owner directly. Here: `disabled_interface_management_refuses_operators_but_not_native_discovery`. Inheritance across reload: `named_management_reload_publishes_new_inherited_policy_to_accepted_children`. |
| 2. Discovery decoding, persisted metadata, CLI display, admission policy, versions, stale, duplicates, override | Done before this change | `rns_1_5_5` discovery tests and the item-4 78-case qualification, endpoint and collision comparison recorded above and in [DISCOVERY.md](../goals/open-issues-2026-10/DISCOVERY.md). |
| 2. Both discovery directions with a Python 1.5.5 peer | Done before this change | The three exact-target Python process cases above (both default policies and the explicit override, honest LXMF-rs metadata). |
| 2. Windows/macOS carrier selection, manual detach, IFAC fields, `"None"`, I2P suffix | Partly done; platform part remains | IFAC empty/`None` sanitation, legacy record and `.b32.i2p` are covered above; manual detach coordination is the monitoring row. Windows/macOS auto-connect carrier selection needs those hosts and stays under #616. |
| 3. Request timeout/rejection before and after delivery acknowledgement, pending removal, one terminal callback | Done before this change | Item-4 receipt book: `frozen_1_5_5_request_pending_guards_ack_and_resource_delivery`, `signed_request_packet_ack_keeps_sent_stops_timer_and_cannot_reopen_rejection`, `oversized_response_cannot_reopen_the_same_request_with_a_later_valid_packet`, `existing_link_maintenance_expires_sent_packet_and_delivered_resource_requests`, `receiving_request_ignores_pending_timeout_and_size_rejection_callbacks`; see [REQUESTS.md](../goals/open-issues-2026-10/REQUESTS.md). |
| 3. Boundary tests: ingress-control watermarks, announce-cap fraction, inherited child properties | Done (implemented here); watermark not applicable | The 1.5.5 watermark change fixes Backbone's epoll data-plane ingress throttle (`DP_IC_MID_WM` producer selection excluding local clients). Rust has no Backbone producer throttle; its per-class bounded inbound queues are covered by the `rns_1_5_inbound_queues_*` tests, so there is no equivalent boundary to test. Here: `rns_1_5_5_announce_cap_percentage_is_normalized_to_a_fraction` (cap 1/2/50/100% gives `tx_time / fraction`), `rns_1_5_5_spawned_children_inherit_path_and_announce_properties`, `rns_1_5_5_live_parent_update_reaches_existing_and_later_children`, `rns_1_5_5_configured_child_properties_reach_spawned_children`. |
| 3. Immediate incoming traffic during shared/local-client initialization and reconnect | Partly done; remains | Rust registers the local client channel (owner, forced bitrate) before the stream worker runs, as recorded above, and `local_unix_connect_client_retries_initial_connect_and_reconnects_after_close` covers reconnect. A test that injects traffic in the first poll of a fresh and a reconnected shared-instance client is still open. |
| 4. rngit converted downloads, filter counts, empty/error cases | Done before this change | Release evidence above (exact-tag Python Link download in Verify CI, readable workdoc counts). |
| Completion: release commit, owner, disposition, evidence per delta | Done | The table at the top of this ledger and this table. |
| Completion: exact-reference Python to Rust request, discovery, interface lifecycle and LXMF delivery checks | Partly done; remains | Request and discovery have exact-target Python process evidence. Live interface management has only Rust-side tests; no Python `rnstatus --attach/--detach/--reload` against a Rust daemon trace exists yet. |
| Completion: update delta/parity documentation | Done | This section, the parity matrix and the roadmap. |

### New behavior in this change

`recursive_prs` was the one inherited 1.5.5 child property Rust did not have
at all. It is now a per-interface `InterfaceSharedConfig` field parsed on the
startup and hot-apply routes, copied onto virtual and accepted children, and
read through one `UnknownPathSearch` policy shared by inbound admission and the
path-request handler. As in `Transport.path_request`, it is checked before the
mode gates, so a boundary interface with `recursive_prs` searches without the
boundary-only filter. Regressions:
`rns_1_5_5_recursive_prs_searches_from_full_and_accepted_children`,
`rns_1_5_5_recursive_prs_on_boundary_drops_the_boundary_mode_filter` and
`rns_1_5_5_unknown_path_search_follows_reference_precedence`. Python copies
child attributes once at spawn; Rust also republishes a later hot-applied
parent policy onto registered children, as it already does for mode, gravity
and pacing.

The announce cap stays an integer percentage (1 to 100) in Rust configuration.
Python accepts any float above 0 up to 100, so a fractional cap such as 0.5
is still rejected by the Rust config parser; this is recorded, not changed.
