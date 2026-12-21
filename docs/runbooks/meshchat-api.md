# MeshChat API on reticulumd

`reticulumd` can expose a local MeshChat HTTP and WebSocket API from the dedicated
`meshchat-api` crate. The source contract is in `docs/contracts/meshchat/`.

```bash
cargo run -p reticulumd --bin reticulumd -- \
  --db /path/to/reticulum.db \
  --config /path/to/reticulumd/config.toml \
  --meshchat-bind 127.0.0.1:8000 \
  --meshchat-assets /path/to/reticulum-meshchat/src/frontend/public
```

The bind is opt-in and must be loopback. The frontend assets must be a built
`public/` directory; the server uses that directory for `/` and static files.
Configure at least one network interface for live peers; see the
[UDP interface runbook](reticulumd-udp-interface.md) for a local example.
With no assets path, the API still runs but there is no browser entry page.

HTTP requests, static assets, and WebSocket upgrades require a single `Host`
matching the listener's IP or `localhost`, at its actual port (including an
assigned port when binding to port zero). IPv6 literals use brackets. Browser
`Origin`, when present, must be `http://` with the same hostname and effective
port as the request; `localhost` and an IP literal are separate origins.
Cross-site and same-site browser requests are denied through `Sec-Fetch-Site`,
including image/navigation requests without `Origin`. Requests rejected by this
policy return HTTP 403 before routing or a WebSocket upgrade. Forwarded headers
do not override this policy; reverse-proxy and cross-origin UI deployments are
not supported. Direct navigation and local non-browser clients can omit browser
headers, but must send a valid `Host` (or HTTP/2 `:authority`). A client that sends
neither `Origin` nor Fetch Metadata is treated as a non-browser client; this is
not authentication against other local processes.

The public `meshchat_api::router` constructor has no listener address and accepts
loopback IP literals or `localhost` at any port, with the same browser checks.
Its caller must bind the listener to loopback. The daemon's `serve` path also
checks the configured IP and actual listening port.
Local UI settings, favourites, name overrides, and read timestamps persist to
`/path/to/reticulum.meshchat.json` beside the selected daemon database. A
corrupt state file stops the API at startup instead of silently discarding it.

## Current compatibility boundary

The following operations use the active daemon state: status, local announce,
text and file/image send, inbound file/image/audio decoding,
conversation/history reads, send cancellation, durable message and
conversation deletion, route lookup/drop, stamp cost, stored signal readings,
live interface snapshots and serial-port discovery, discovered propagation nodes, propagation status,
remote propagation fetch, and control WebSocket config/ping plus
inbound/outbound message events. The same
origin serves both REST and the control WebSocket. Local UI settings,
favourites, name overrides, and read state are persisted by the API crate.
The application shell's calls poll returns an empty list because this daemon
does not run an audio-call manager.

With `--config`, `GET /api/v1/reticulum/interfaces` reads the saved TOML
configuration by interface name. The add, enable, disable, delete, import,
export, and transport-toggle routes edit that same file. Both `[[interfaces]]`
and `[interfaces.<name>]` layouts are supported; unrelated TOML settings and
comments are preserved. Import/export use MeshChat's ConfigObj-style text for
the supported interface types. `GET /api/v1/interface-stats` reads the daemon's
live interface snapshot, and `GET /api/v1/path-table` the daemon's path table
(`get_path_table`: hash, timestamp, via, hops, expires, interface), as MeshChat's
network visualiser reads it; interface names match the interface snapshot's. Saved edits take effect after restarting `reticulumd`;
the API does not claim to hot-apply them. Without `--config`, saved-config
operations return HTTP 503 rather than reporting a successful write.

### Reticulum Community Hub topics (extension)

These routes are not part of the MeshChat contract. They let a client use the
topics of a Reticulum Community Hub (RCH) as channels:

- `GET /api/v1/rch/hubs` lists announced destinations with the `topic_broker`
  capability, newest announce first.
- `GET /api/v1/rch/{hub}/topics` sends the hub a field 9 `topic.list` command
  and waits up to 60 seconds for its reply (field 10 result, field 13 event),
  matched by `command_id`. Each topic has `topic_id`, `name`, `path`,
  `description`, `subscriber_count`, and `subscribed`.
- `POST /api/v1/rch/{hub}/topics/{topic}/subscribe` and `/unsubscribe` send
  `topic.subscribe` or `topic.unsubscribe`. The API saves this node's
  subscriptions per hub in its local state, under `rch_subscribed_topics`.

A hub refusal returns HTTP 403 with the hub's reason, and no answer within the
timeout returns 504. Sends accept `fields.topic_id`, sent on the wire as
`TopicID`. Message reads expose `topic_id`, `sender_id` (from a relay's
`SenderID`), `command_result` (field 10) and `event` (field 13). The config
key `rch_hub_destination_hash` stores the hub the client chose.

This is a **partial implementation** of the 2.4.0 contract. Every declared
route is registered, but operations without a matching daemon capability
return HTTP 501 with a JSON `message`. These include audio call actions and
binary audio WebSockets, NomadNet downloads/identify, delivery ping,
propagation sync cancellation, and audio attachment sends. Config PATCH rejects
keys that would need a daemon side effect. Other unsupported attachment kinds
are rejected explicitly.

Some available reads also remain partial: announce records lack the upstream
identity public key, aspect, and hop count; history uses the daemon's SQLite
row IDs, which are local to its message store; app info lacks
Python-specific paths/version data; and the daemon lacks MeshChat's call and
propagation-transfer state. When no transport is configured, path reads return
`null`; a configured transport is needed for path discovery and delivery.
Live interface statistics expose the daemon snapshot and do not yet provide
every Python RNS field. Config import accepts the supported MeshChat interface
types and rejects unsupported types instead of saving a daemon config it
cannot activate.
Do not use this build as evidence of full API conformance or network
interoperability.

## Validation and field trial

`cargo test -p meshchat-api` checks HTTP send/history/deletion, file and image
round trips, incoming audio/telemetry mapping, conversation reads, and explicit
unsupported behavior. A local daemon smoke check covered HTTP status, static
assets, WebSocket config/pong, and persistence across restart. The pinned
MeshChat 2.4.0 frontend built and loaded in Chromium; its messages page opened
a conversation, sent a text message, and displayed that message after reload
without browser console errors. The 32 synthetic contract fixtures pass their
offline validator. The implementation is not certified against every route in
the pinned contract.
Focused config tests cover both daemon TOML layouts, saved interface edits,
transport toggles, import preview, selected export, and failed writes. These
are local file/API checks; no hardware interface was changed during testing.

The companion `reticulum-meshchat` launcher, outside this repository, ran one
`reticulumd` process with `rmap.world:4242` and the serial RNode on
`/dev/ttyUSB1` (915 MHz, 500 kHz, SF10, coding rate 4/5, 22 dBm). It set
`[reticulum] enable_transport = true`, the measured 3,906 bps radio bitrate,
and a 2% announce cap. In that manual session:

| Observation | Limit of the evidence |
| --- | --- |
| The user reported two-way text exchange with external LoRa chat peers. | One device/profile and interactive test; no repeatable throughput or soak result. |
| Small images were eventually received after propagation activity. Local file and image API round trips pass. | A roughly 271 KB attachment failed earlier; large-file and broad attachment compatibility remain unverified. |
| A remote propagation fetch imported 12 messages for this daemon's identity. | It cannot fetch messages queued for another recipient. Columba showed three other messages as "in propagation" without confirmed receipt. |
| TCP stayed connected, the RNode stayed online, and the one-hop LoRa route persisted during about four idle minutes; the next message was reported delivered. | No packet-level evidence establishes that a specific message crossed between the TCP and LoRa interfaces. |

These observations do not establish a sustained delivery rate, full attachment
interoperability, or a complete forwarding bridge. The [roadmap](../status/current-roadmap.md),
[LXMF matrix](../status/lxmf-parity-matrix.md), and
[Reticulum matrix](../status/reticulum-parity-matrix.md) keep those boundaries
separate from Python software-parity counts.
