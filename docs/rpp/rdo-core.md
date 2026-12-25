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
| Records and batch reads | `/rdo/1/batch` | None |
| Rust | `object`, `rns::object`, `Owner::for_object`, `record`, `batch`, `rns::records` | `lookup`, `rns::register_object`, `rns::resolve_object`, `Owner::new` |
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
| `revision` | `[1, object, parent, type, body, signature]`: sign, verify, revision ID over the signed bytes, successor rule, withdrawal. |
| `relation` | Typed Relationship and Property bodies, checked whenever a revision is signed or verified. See [Relationships](#relationships). |
| `owner` | `/rdo/1/op` READ, PROPOSE and, for binding v2, WITHDRAW. NOT_AUTHORIZED before anything is disclosed, replay keyed by (initiator, object, request ID) with exact-byte retries, conflicting reuse REJECTED, 1–300 s freshness, STALE with the current head, only the owner signs successors. The caller supplies a `Policy`, which decides by (initiator, object, operation). `may_withdraw` answers no unless a policy defines it. The object is the one the Link reaches, never the one named in the request. |
| `store` | What an owner keeps, behind the `OwnerStore` trait. `MemoryStore` is the default; `SqliteStore` (feature `sqlite`) survives a restart. See [Owner state](#owner-state). |
| `record` | Binding v2. `Record` is `[1, public_key, revision]`, with an owner statement as an optional fourth field. `Record::accept` requires the key to derive the requested object, the revision to name it, that key to have signed it, and the statement, if any, to be valid for the same object. `Revision::compare_offer` applies the successor rule for a receiver that already holds a head; a withdrawal replaces any head. |
| `statement` | Binding v2. `OwnerStatement`: which twin owns an object, signed by the object's key and by the Twin Identity. |
| `batch` | Binding v2. The `/rdo/1/batch` request and result, the node's `answer` (read policy per object, stop at 64 KiB) and the requester's `check_result`. |
| `rns::object` (feature `rns`) | Binding v2 on the network: `register`, `resolve` (starting from only the Destination) and `open_link` (identified Link to a resolved or cached object). |
| `rns` (feature) | The parts both bindings use, and v1: `register_object` (also sets the path-response app data), `resolve_object` (starting from only the Destination: path request, signed announce, binding), `open_object_link` (identified Link), `call`, and `OwnerService` serving every registered object. |

### Relationships

A Relationship is an object with its own key, Destination and owner. It names two
others, which may belong to other twins, and several may join the same two. The
revision type is always `relation::RELATIONSHIP`. The specialized type goes in
the body:

```rust
let body = Relationship {
    source: worker,
    kind: "urn:example:reportsTo".into(),
    destination: lead,
    source_role: Some("report".into()), // what the source is; optional
    destination_role: Some("manager".into()),
}
.into_body();
let genesis = Revision::sign(&key, object, None, RELATIONSHIP, body)?;
```

- `Revision::relation` returns the typed `Relationship` or `Property` again.
- **Withdrawal** (`Request::withdraw`) commits a signed revision without a body.
  Nothing follows it. READ and batch reads keep returning it, so that others
  learn of it. A receiver accepts it even if it lacks the revisions in between.
- **Owner statements** show which twin owns an object. A record alone only shows
  that the holder of the object's key wrote it. `Owner::set_statement` attaches
  one per object, for every reader, and the store keeps it. Without a call there
  is none. `OwnerStatement::same_owner` answers yes, no, or `None` for unknown,
  which must not be shown as no. The caller compares statements of its own
  objects and of records; nothing here looks one up.
- Legacy v1 has none of this: op 2 is unassigned there and gets REJECTED.
  `Revision::verify` does not know the binding, so it accepts roles and a
  withdrawal under a v1 key too.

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

### Batch reads

- `RecordService::for_owner` answers for all v2 objects of an `OwnerService` on
  the Link of any of them. It is separate from `OwnerService` because it shows
  that one node holds those objects: without it an owner answers no batch.
- `RecordService::for_node` is for a node that holds only replicas. It answers
  on its own `rdo.records` Destination (`register_node`, `open_node_link`). The
  application implements `RecordSource` over its store.
- Unknown, not held and not permitted give the same null. A node drops a
  request that is undecodable, unidentified, repeats an object, or names none
  or more than 1,024. The requester sees a timeout, as it does from a node that
  offers no batch reads.
- `RecordFetch` splits any number of objects into batches, asks again for
  entries past a shortened answer, verifies every record on blocking threads,
  and reports null and invalid entries for their object only. Batches are
  requested only while the caller takes results. `FetchLimits::in_flight`
  (8 by default) times 64 KiB bounds the records in memory. Lower it, and the
  objects per batch, on slow Links, where one batch must finish in the timeout.
- After an error, close the Link, open a new one and call `next` again. Only
  objects without an outcome are asked for.
- A record of the largest revision (48 KiB) is 49,223 bytes, so one always fits
  a result.

Measured on 2026-12-24 with the `record_fetch` example: 100,000 signed Property
revisions, one key per object, over one Link, all verified, with owner, client
and a delaying proxy as three processes on loopback, on an idle 4-core VM.

| TCP MTU | Round trip | Time | Received | Client CPU | Owner CPU |
|---|---|---|---|---|---|
| 262,144 (default, one packet per result) | 0 ms | 1.8 s | 30.5 MB | 5.6 s | 0.5 s |
| 262,144 | 50 ms | 4.1 s | 30.5 MB | 6.1 s | 0.6 s |
| 262,144, owner killed at 40% and started again | 50 ms | 23.4 s | 30.5 MB | 6.5 s | not measured |
| 500 (Resources, compressed) | 0 ms | 4.6 s | 16.7 MB | 7.4 s | 3.3 s |
| 500 | 50 ms | 21.4 s | 16.7 MB | 8.5 s | 4.1 s |

On one core and without a network, building the 468 answers takes 0.2 s and
decoding and verifying them 4.5 s. The restart run includes the 15 s batch
timeout set for the test, because a Link does not report a lost TCP peer.

```sh
cargo run --release -p rdo-core --features rns --example record_fetch
```

## Owner state

`Owner::new` keeps history and replay records in memory. `Owner::create`
publishes a chain to an `OwnerStore`, and `Owner::open` loads it again:

```rust
let store = Arc::new(SqliteStore::open("rdo.db")?); // many objects, one file
Owner::create_object(key, vec![genesis], store.clone())?; // once per object
let owner = Owner::open_object(key_again, store)?;        // after every restart
```

These are for binding v2 and refuse a revision about any object but the one the
key derives. A legacy v1 owner uses `Owner::create` and `Owner::open`, and
`Owner::for_object` is the in-memory form for v2.

**Object private keys are not stored.** The database holds signed revisions and
replay records only. With one key per object, storing, encrypting and backing
up those keys stays with the application. An object whose key is lost cannot be
opened or changed again, even with its database.

- **One transaction.** The store compares the head, appends the revision and
  adds the replay record together. The result leaves the owner only after that
  transaction is durable. `SqliteStore` uses WAL with `synchronous=FULL`: SQLite
  syncs the log once per commit. (`NORMAL` could lose the last commits on power
  loss.) WAL needs a local disk.
- **Every admitted request is recorded**, READ included, so a READ also costs
  one commit: the binding stores request and result through expiry and makes no
  exception for READ. It also means that every result is checked against the stored
  head: a second `Owner` on the same database cannot commit on an old head or
  answer READ from one. It loads the chain again and answers STALE.
- **A failed commit answers ERROR** and is logged. Nothing changes in memory
  and the result is not retained, because it could not be. REJECTED would say
  that the owner decided. An identical retry either commits, or finds in the
  store that the first attempt reached the disk.
- **Replay records are bounded** (`ReplayLimits`): 8 MiB per initiator and 64 MiB
  per store of unexpired records, counted as request bytes plus 256. At the bound
  new work gets ERROR until records expire, at most 300 s later. Retained
  results still answer.
- **Requests outside their lifetime** (expired, or more than 300 s ahead) and
  requests that name another object get REJECTED without a record.
- **Loading verifies** every signature and link, and that the chain ends at the
  recorded head. A missing or altered row is an error.
- `OwnerService` runs each request on a blocking thread, one at a time per
  object and up to 32 at once. SQLite has one writer, so commits of different
  objects in one database queue for it.

`cargo run --release -p rdo-core --features sqlite --example owner_commits [DIR]`
measures commits per second on a disk and database bytes per revision and object.

## Evidence

- `tests/object_vectors.rs` and `tests/object_lookup_vectors.rs`: the binding v2
  vectors. Seven Destinations and announces, the ignored announce payload, six
  negative lookups, four revisions re-signed byte for byte, the invalid
  revision and all seven operation cases. An Identity that signs a revision about a second object is
  refused on both the owner and the receiving side.
- `tests/batch_vectors.rs`: the six record cases, both batch cases and both
  dropped requests, byte for byte. Also a changed revision, a changed key, a
  swapped position, a key that signs for another object, the size limits and
  the successor rule.
- `tests/relationship_vectors.rs`: the relationship sections of the binding v2
  vectors. 20 revisions verified, read as typed bodies and signed again byte for
  byte, ten malformed ones with good signatures, the arrival orders of a
  withdrawal, seven owner statements, four records, the same-owner cases, two
  batches and all ten operation cases, those with a withdrawal against both
  stores. A `Policy` without `may_withdraw` denies it.
- `tests/rns_records.rs`: an owner and a replica node over loopback TCP. The
  replica case uses the 500-byte RNS MTU and answers that stop at the size
  limit, refuses a record of another object, and continues on a new Link.
- `tests/owner_vectors.rs`: the v1 vectors. Every binding Destination and
  announce payload; revisions verified and re-signed byte for byte; the invalid revision; all six
  operation cases (read, apply, foreign mutation, stale, identical and
  conflicting retry) reproduce the exact result bytes and commit counts. A
  grant for one object gives nothing on another, and naming that other object
  does not reveal the grant. The operation cases of both bindings run against
  both stores, with the owner reopened before each retry.
- `tests/owner_sqlite.rs` (`--features sqlite`): lost response and restart,
  commits that fail before or after the disk has them, a transaction aborted at
  its last write, an owner process killed while committing, two owners on one
  database, missing and altered rows, replay expiry and bounds, and a database
  of the first schema. Loss of power is
  not tested.
- `tests/rns_owner_store.rs` (`--features rns`): while one object's commit waits
  for its disk, another object answers and the runtime keeps running.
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
  as a Resource. With binding v2 each side also reads a batch from the other,
  900 objects in the Python client's case. Passed against Python RNS 1.6.2, which drops unstamped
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
- The lost-response retry after a restart is tested on the owner, not yet over
  a network with two processes.
- Each owner keeps its whole history in memory as well as in the store.
- Text items are capped at 1 KiB (the RPP limit); RDO itself only caps the
  whole revision at 48 KiB.
