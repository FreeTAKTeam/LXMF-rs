# Fabric connectors: goTenna first

Approved 2026-12-01. This goal replaces stage 5 of the
[shared Bluetooth goal](../shared-bluetooth/GOAL.md).

Goal: Fabric owns every connection to an external network or device. A client
such as YARA keeps one connection, to the Fabric daemon, and shows what the
daemon reports. This follows Fabric's role as the communication layer
([Fabric: purpose and boundaries](../../fabric.md)).

```text
YARA -> Fabric daemon -> connector host -> goTenna connector -> goTenna radio
                      -> Reticulum / LXMF
```

## Rules

- Fabric owns connector configuration, start, stop and access. Each connector
  owns one device session and its protocol.
- A connector is a separate executable in its own repository. No connector
  protocol code and no connector dependency enters this workspace.
- A connector that is absent from the configuration, or disabled, starts no
  process, opens no device and reports no capability.
- A connector that is missing, incompatible or crashed is reported as
  unavailable. The rest of the daemon keeps running.
- One owner per radio. A connector and a standalone copy of the same tool never
  run against the same device.
- Forwarding between networks is a separate feature. It is not part of this
  goal and stays off.
- The goTenna rules of the shared Bluetooth goal still apply: its Forbidden
  list, and its rules for saving a received message before advancing the queue.
- Software can progress without hardware. A hardware support claim cannot.

## Steps

Work is sequential. Each step ends with one proof.

### 1. goTenna baseline

Create a Git repository for the connector from the Rust backend of the goTenna
prototype, which is not version controlled today.

- Leave out captures, identities, location evidence, build output and the pyGT
  sources.
- The Rust protocol code is a port of pyGT. Carry pyGT's MIT notice and give
  the repository a licence. The prototype is marked `UNLICENSED`.
- Do not import the battery lookup table that came from the vendor SDK. Report
  the raw value and show the level as unknown until a table has been measured.

Proof: the repository builds and its tests pass from a clean clone.

### 2. Connector host in the daemon

Add a `connectors` list to the daemon configuration, with the same shape as
`interfaces`:

```toml
connectors = [
  { type = "gotenna", name = "radio-1", enabled = true, command = "gotenna-connector" }
]
```

For each enabled entry the daemon starts the command, gives it a private Unix
socket, and asks it to describe itself: contract version, type and
capabilities. Requests and replies are HTTP with JSON, which the prototype
already speaks. Configuration applies when the daemon restarts. Follow the
child-process handling of the existing pipe interface.

Proof: tests with a fixture executable cover no entry, a disabled entry, a
normal start, a missing executable, a wrong contract version, a crash and
daemon shutdown.

### 3. Client surface

Add two things to the MeshChat-compatible HTTP API, under a path MeshChat does
not use: a list of connectors with their state and capabilities, and a route
that forwards a request to one connector. The daemon hands the connector host
to the API the same way it hands over the configuration store today.

Proof: an API test through the fixture executable. A request to an unavailable
connector returns a clear error, never an empty success.

### 4. goTenna connector

Change the connector to listen on the socket the daemon passes, in place of TCP
port 8766, and to answer the describe request. Its capabilities are discovery,
connect and disconnect, battery, and Shout send and receive. Keep
save-before-advance for the receive queue, and keep radio acceptance separate
from recipient delivery. The connector uses BlueZ, so it is Linux only. On
other platforms it is not installed and the daemon reports no capability.

Proof: the connector's existing tests pass over the socket.

### 5. YARA

Revise [YARA PR #14](https://github.com/FreeTAKTeam/YARA/pull/14).

- Pin the Fabric commit that contains steps 2 and 3, and re-apply YARA's daemon
  patches.
- Replace the direct client on port 8766 with YARA's existing daemon
  connection.
- Show the goTenna panel only when the daemon reports the capability.
- Remove the link to the prototype's web console.
- Keep polling for state in this change.

Proof: YARA's tests pass, YARA holds one daemon connection, and no reference to
port 8766 remains.

### 6. Cutover check

- `cargo tree -p reticulumd` lists no `bluer` and no goTenna crate.
- A daemon with the default configuration starts no connector process.
- With a real radio: discovery, connect, battery, Shout send and receive, and a
  daemon restart. Record this evidence before any hardware support claim.

## Not in this goal

- **Meshtastic.** The existing
  [Meshtastic interface](../../interfaces/meshtastic.md) carries Reticulum
  packets and runs in simulation only. It stays as it is. A connector for
  native Meshtastic messages gets its own goal when something needs it.
- **goTenna on Android through REM.** That was the earlier form of stage 5. It
  is no longer planned.
- **The SDK and ZeroMQ surfaces.** Expose connectors there when a consumer
  needs them, using the plugin model of
  [ADR 0008](../../adr/0008-plugin-extension-model.md).
- **Applying connector configuration without a restart.**
- **WebSocket events for connectors.**
