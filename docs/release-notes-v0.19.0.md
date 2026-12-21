# Fabric v0.19.0

This candidate contains the changes merged since v0.18.0. The daemon, SDK and
public package manifests are aligned at `0.19.0`.

## Changes

- RNS 1.6.1 network stamps (#768 WP1): `reticulum-rs-core` gains the shared
  stamp primitive (#801). Announce stamps from Python RNS 1.6.1 peers are judged
  on ingest and stripped before `app_data` reaches LXMF (#802). `reticulumd`
  stamps its own announces by default, and a stamp mined in the background is
  attached to the destination's next announce (#803, #805). Path requests and
  Link requests follow the RNS 1.6.1 stamped forms (#806, #807).
- Announce queues drain at the configured rate, so they no longer grow on hubs
  with many clients (#709, #811).
- MeshChat exposes Reticulum Community Hub topics as channels: hub discovery,
  topic lists, topic-tagged sends and hub command replies (#810).
- `rpp-core` ShareNode can announce its `rpp.receive` inbox on demand and
  refreshes package routes (#808).
- `lxmf-runtime` supports cursor subscriptions with `async-events` and reports
  event retention gaps (#797).
- Test and tooling fixes: an attached memory-soak collector (#799), a
  deterministic rns-rs restart rediscovery check (#800), and two flaky test
  fixes (#804, #809).

## Upgrade notes

`reticulumd` now stamps its own announces by default. Stamping costs CPU when a
destination is first announced; the stamp is mined in the background and does
not delay that first announce.

Back up configuration, identities, databases and consumer state before upgrading.
Do not open migrated databases with older binaries.

## Qualification and remaining work

This candidate adds part of current Python parity (#768 WP1) and does not claim
full parity. Python compatibility live cases have failed intermittently on pull
requests in this train (for example `propagated_rust_to_python` and
`opportunistic_python_to_rust` not producing a report) and passed on re-run; the
cause is not established. Required release checks must pass on the exact
candidate before publication; physical radios, production memory stability and
long-duration field acceptance are not established here.
