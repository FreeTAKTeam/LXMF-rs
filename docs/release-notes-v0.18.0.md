# Fabric v0.18.0

This candidate contains the changes merged since v0.17.0. The daemon, SDK and
public package manifests are aligned at `0.18.0`.

## Changes

- The daemon supervises explicitly configured external connectors, retries
  transient startup failures, and exposes connector access through MeshChat
  (#786, #792). Connectors remain dormant by default.
- MeshChat exposes the daemon path table, announce aspects and peer profile
  icons, and preserves Sideband telemetry field 2 (#783, #784, #785, #791).
- Resource transfers write inbound segments as they complete and send follow-ups
  through the Link's interface (#787, #788). TCP stream workers can cancel
  during shutdown and reuse transmit buffers (#795, #796).
- Daemon memory and path handling improvements include bounded duplicate path
  requests, disk-backed persisted announces, a peer identity index, and
  allocator and heap-holder fixes (#778, #781, #782, #794).
- Security dependency updates include dalek 3.x and serde_json 1.0.157 (#779,
  #790).

## Qualification and remaining work

This candidate does not claim current Python parity; that work is planned for
v0.19.0. On main commit `879ec86d06766eccf5cd077451b11a342981770e`, the
Python compatibility workflow failed when the Rust TCP server could not bind
port 37558 and the Python peer could not connect. The OS error was not captured.
Independent rns-rs interoperability timed out for 50 MiB Resources in both
directions. These results do not establish their root causes and have not been
superseded by passing exact-candidate evidence. HIL was pending. Required
release checks must pass before publication; physical radios, production memory
stability and long-duration field acceptance are not established here.

Back up configuration, identities, databases and consumer state before upgrading.
Do not open migrated databases with older binaries.
