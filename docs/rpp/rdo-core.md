# RDO owner binding (`rdo-core`)

This page covers [RDO #1](https://github.com/FreeTAKTeam/ReticulumDistributedObject/issues/1)
(Mission Library 2/9): the Rust side of the RDO owner binding. RDO does not
depend on RPP or LXMF.

| | Binding v2 (use this) | Binding v1 (legacy) |
|---|---|---|
| Profile | `profiles/owner-v2.md`, candidate for RDO Draft 0.4 ([RDO PR 8](https://github.com/FreeTAKTeam/ReticulumDistributedObject/pull/8), not merged yet) | [`profiles/owner-v1.md`](https://github.com/FreeTAKTeam/ReticulumDistributedObject/blob/main/profiles/owner-v1.md) |
| Key | One Reticulum Identity per object | One shared Identity for many objects |
| Destination | `rdo.object` | `rdo.object.<hex token>` |
| Announce payload | Empty; ignored on receipt | `CBOR([1, token])` |
| Rust | `object`, `rns::object`, `Owner::for_object` | `lookup`, `rns::register_object`, `rns::resolve_object`, `Owner::new` |
| User | New objects | `rpp-core`, which pins v1 |

The two share revisions, owner operations, `OwnerService` and `call`. An object
has a different RDO ID under each, and neither lookup accepts the other's
announces. The v2 functions take and return `ObjectIdentity`, which can only be
built by deriving the Destination from a key, so a v1 lookup result cannot
reach them. An `ObjectIdentity` never changes and may be cached without expiry.

`rdo-core` stores no private keys. With binding v2 the application keeps and
backs up one key per object. An object whose key is lost can no longer be
changed or served.

`crates/libs/rdo-core` holds the strict deterministic CBOR codec and RNS
Identity arithmetic that `rpp-core` previously owned, so the dependency runs
`rpp-core -> rdo-core`. `rpp-core` re-exports both modules unchanged, and its
publication records are now verified by `rdo_core::Revision`.

| Module | Responsibility |
|---|---|
| `object` | Binding v2. `ObjectIdentity` derives the Destination from the object's key. `bind` and, with feature `rns`, `verify_announce` require the announced key to rebuild both the advertised and the requested Destination. `ObjectIdentity::verify_revision` and `Owner::for_object` refuse a revision about any other object, so one Identity cannot own two. |
| `lookup` | Legacy binding v1. `rdo.object.<hex token>` derivation, the 19-byte `CBOR([1, token])` announce payload, and `bind`: the signed token and public Identity must rebuild both the advertised and the requested Destination. With feature `rns`, `verify_announce` validates a raw RNS announce packet first. |
| `revision` | `[1, object, parent, type, body, signature]`: sign, verify, revision ID over the signed bytes, successor rule, Property/Relationship body structure. |
| `owner` | `/rdo/1/op` READ and PROPOSE. NOT_AUTHORIZED before anything is disclosed, replay keyed by (initiator, request ID) with exact-byte retries, conflicting reuse REJECTED, 1–300 s freshness, STALE with the current head, only the owner signs successors. The caller supplies a `Policy`, which decides by (initiator, object, read or propose). The object is the one the Link reaches, never the one named in the request. |
| `rns::object` (feature `rns`) | Binding v2 on the network: `register`, `resolve` (starting from only the Destination) and `open_link` (identified Link to a resolved or cached object). |
| `rns` (feature) | The parts both bindings use, and v1: `register_object` (also sets the path-response app data), `resolve_object` (starting from only the Destination: path request, signed announce, binding), `open_object_link` (identified Link), `call`, and `OwnerService` serving every registered object. |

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

- `tests/object_vectors.rs` and `tests/object_lookup_vectors.rs`: the binding v2
  vectors. Seven Destinations and announces, the ignored announce payload, six
  negative lookups, four revisions re-signed byte for byte, the invalid
  revision and all seven operation cases. The record and batch vectors are not
  covered yet. An Identity that signs a revision about a second object is
  refused on both the owner and the receiving side.
- `tests/owner_vectors.rs`: the v1 vectors. Every binding Destination and
  announce payload; revisions verified and re-signed byte for byte; the invalid revision; all six
  operation cases (read, apply, foreign mutation, stale, identical and
  conflicting retry) reproduce the exact result bytes and commit counts. A
  grant for one object gives nothing on another, and naming that other object
  does not reveal the grant.
- `tests/lookup_vectors.rs` (`--features rns`): the seven raw v1 announce packets
  bind to their owner; the five negative lookups are refused.
- `tests/rns_multi_hop_lookup.rs`: four unannounced objects looked up together
  across two relays over loopback TCP, with the default 2% announce cap.
- `tests/rns_owner.rs`: two Rust transports over loopback TCP, once per
  binding. The client starts with only the Destination, then READ, PROPOSE, identical retry,
  STALE, a second client's foreign mutation (NOT_AUTHORIZED), and an offline
  read of the cached revision after the owner is gone.
- `tests/rns_requests.rs`: path requests per lookup; and, over Links with the
  500-byte RNS MTU, a 48 KiB revision proposed and read, the 64 KiB bound,
  replay across framings, and a service that lagged on both event streams.
  `rpp-core/tests/rns_share.rs` checks that owner, publisher and inbox services
  on one transport each answer only their own Resource requests.
- `tests/python_interop.rs` (ignored; needs `RETICULUM_PY_REPO`): Rust owner
  with a Python Reticulum client, and Python owner with a Rust client, both
  starting from only the Destination, once per binding. The Python owner signs
  byte-identical successors, and the Python client also sends a 40 KB request
  as a Resource. Passed against Python RNS 1.6.2, which drops unstamped
  traffic: Rust stamps announces, path requests and Link requests as
  `reticulumd` does by default. The announce cost is lowered from 25.0 to 8.0
  on both sides so that the test does not spend minutes mining.

`RETICULUM_PY_REPO` is the directory that contains the `RNS` package: a
Reticulum checkout, or the `site-packages` of an installed `rns`.
`LXMF_PYTHON_BIN` names the interpreter, by default `python3`.

```sh
RETICULUM_PY_REPO=../Reticulum cargo test -p rdo-core --all-features \
  --test python_interop -- --ignored --test-threads=1
```

## Not yet done

- Announces stamped to the stock cost of 25.0 against an enforcing peer in the
  RDO network test ([#768](https://github.com/FreeTAKTeam/LXMF-rs/issues/768)).
- Owner replay and history are in memory; a durable store and the
  lost-response-after-restart case belong to the embedding application.
- Text items are capped at 1 KiB (the RPP limit); RDO itself only caps the
  whole revision at 48 KiB.
