# RDO owner binding v1 (`rdo-core`)

This page covers [RDO #1](https://github.com/FreeTAKTeam/ReticulumDistributedObject/issues/1)
(Mission Library 2/9): the Rust side of the
[shared-Identity owner binding v1](https://github.com/FreeTAKTeam/ReticulumDistributedObject/blob/main/profiles/owner-v1.md).
RPP consumes it; RDO does not depend on RPP or LXMF.

`crates/libs/rdo-core` holds the strict deterministic CBOR codec and RNS
Identity arithmetic that `rpp-core` previously owned, so the dependency runs
`rpp-core -> rdo-core`. `rpp-core` re-exports both modules unchanged, and its
publication records are now verified by `rdo_core::Revision`.

| Module | Responsibility |
|---|---|
| `lookup` | `rdo.object.<hex token>` derivation, the 19-byte `CBOR([1, token])` announce payload, and `bind`: the signed token and public Identity must rebuild both the advertised and the requested Destination. With feature `rns`, `verify_announce` validates a raw RNS announce packet first. |
| `revision` | `[1, object, parent, type, body, signature]`: sign, verify, revision ID over the signed bytes, successor rule, Property/Relationship body structure. |
| `owner` | `/rdo/1/op` READ and PROPOSE. NOT_AUTHORIZED before anything is disclosed, replay keyed by (initiator, request ID) with exact-byte retries, conflicting reuse REJECTED, 1–300 s freshness, STALE with the current head, only the owner signs successors. The caller supplies a `Policy`, which decides by (initiator, object, read or propose). The object is the one the Link reaches, never the one named in the request. |
| `rns` (feature) | `register_object` (also sets the path-response app data), `resolve_object` (starting from only the Destination: path request, signed announce, binding), `open_object_link` (identified Link), `call`, and `OwnerService` serving every registered object. |

### Requests over RNS

- A lookup sends one path request, then another 2 s after each unanswered one.
- `OwnerService` answers a request in either RNS framing: a packet up to the
  Link MDU, a Resource above it. Replay is keyed by the request, not by its
  framing. Results follow the same rule.
- A request Resource that would transfer more than a 64 KiB request takes
  (65,632 bytes with envelope, encryption and padding) is refused at its
  advertisement. The transport compares the transfer size, so a compressible
  oversized request still arrives; it is dropped unanswered when decoded. So is
  an oversized packet, which only a Link with a larger MTU, such as TCP, allows.

## Evidence

- `tests/owner_vectors.rs`: every binding Destination and announce payload;
  revisions verified and re-signed byte for byte; the invalid revision; all six
  operation cases (read, apply, foreign mutation, stale, identical and
  conflicting retry) reproduce the exact result bytes and commit counts. A
  grant for one object gives nothing on another, and naming that other object
  does not reveal the grant.
- `tests/lookup_vectors.rs` (`--features rns`): the seven raw announce packets
  bind to their owner; the five negative lookups are refused.
- `tests/rns_multi_hop_lookup.rs`: four unannounced objects looked up together
  across two relays over loopback TCP, with the default 2% announce cap.
- `tests/rns_owner.rs`: two Rust transports over loopback TCP. The client
  starts with only the Destination, then READ, PROPOSE, identical retry,
  STALE, a second client's foreign mutation (NOT_AUTHORIZED), and an offline
  read of the cached revision after the owner is gone.
- `tests/rns_requests.rs`: path requests per lookup; and, over Links with the
  500-byte RNS MTU, a 48 KiB revision proposed and read, the 64 KiB bound,
  replay across framings, and a service that lagged on both event streams.
  `rpp-core/tests/rns_share.rs` checks that owner, publisher and inbox services
  on one transport each answer only their own Resource requests.
- `tests/python_interop.rs` (ignored; needs `RETICULUM_PY_REPO`): Rust owner
  with a Python Reticulum client, and Python owner with a Rust client, both
  starting from only the Destination. The Python owner signs byte-identical
  successors, and the Python client also sends a 40 KB request as a Resource.
  Passed against Python RNS 1.3.8 (before the Resource step) and 1.6.2 with its
  stamp enforcement switched off; RNS 1.6.2 enforces stamps by default and the
  test does not send them (see below).

```sh
RETICULUM_PY_REPO=../Reticulum cargo test -p rdo-core --all-features \
  --test python_interop -- --ignored --test-threads=1
```

## Not yet done

- Stamped path requests, announces and Link establishment against an enforcing
  peer ([#768](https://github.com/FreeTAKTeam/LXMF-rs/issues/768)).
- Owner replay and history are in memory; a durable store and the
  lost-response-after-restart case belong to the embedding application.
- Text items are capped at 1 KiB (the RPP limit); RDO itself only caps the
  whole revision at 48 KiB.
