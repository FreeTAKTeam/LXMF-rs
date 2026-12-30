# RDO owner binding (`rdo-core`)

This page covers [RDO #1](https://github.com/FreeTAKTeam/ReticulumDistributedObject/issues/1)
(Mission Library 2/9): the Rust side of the RDO owner binding. RDO does not
depend on RPP or LXMF.

| | Binding v2 (use this) | Binding v1 (legacy) |
|---|---|---|
| Profile | `profiles/owner-v2.md`, RDO Draft 0.4 with [RDO-0004](https://github.com/FreeTAKTeam/ReticulumDistributedObject/blob/main/proposals/RDO-0004-withdrawal-names-objects.md) | [`profiles/owner-v1.md`](https://github.com/FreeTAKTeam/ReticulumDistributedObject/blob/main/profiles/owner-v1.md) |
| Key | One Reticulum Identity per object | One shared Identity for many objects |
| Destination | `rdo.object` | `rdo.object.<hex token>` |
| Announce payload | Empty; ignored on receipt | `CBOR([1, token])` |
| Records and batch reads | `/rdo/1/batch` | None |
| Rust | `object`, `rns::object`, `Owner::for_object`, `record`, `batch`, `rns::records` | With feature `binding-v1`: `lookup`, `rns::register_object`, `rns::resolve_object`, `Owner::new`, `create` and `open` |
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
| `lookup` (feature `binding-v1`) | Legacy binding v1. `rdo.object.<hex token>` derivation, the 19-byte `CBOR([1, token])` announce payload, and `bind`: the signed token and public Identity must rebuild both the advertised and the requested Destination. With feature `rns`, `verify_announce` validates a raw RNS announce packet first. |
| `revision` | `[1, object, parent, type, body, signature]`: sign, verify, revision ID over the signed bytes, successor rule, withdrawal. |
| `relation` | Typed Relationship and Property bodies, checked whenever a revision is signed or verified. See [Relationships](#relationships). |
| `owner` | `/rdo/1/op` READ, PROPOSE and, for binding v2, WITHDRAW. NOT_AUTHORIZED before anything is disclosed, replay keyed by (initiator, object, request ID) with exact-byte retries, conflicting reuse REJECTED, 1–300 s freshness, STALE with the current head, only the owner signs successors. The caller supplies a `Policy`, which decides by (initiator, object, operation). `may_withdraw` answers no unless a policy defines it. The object is the one the Link reaches, never the one named in the request. |
| `store` | What an owner keeps, behind the `OwnerStore` trait, and the replicas and index behind `RecordStore`. `MemoryStore` is the default; `SqliteStore` (feature `sqlite`) survives a restart. Both implement both traits. See [Owner state](#owner-state) and [Lookup and offers](#lookup-and-offers). |
| `record` | Binding v2. `Record` is `[1, public_key, revision]`, with an owner statement as an optional fourth field. `Record::accept` requires the key to derive the requested object, the revision to name it, that key to have signed it, and the statement, if any, to be valid for the same object. `Revision::compare_offer` applies the successor rule for a receiver that already holds a head; a withdrawal replaces any head. |
| `statement` | Binding v2. `OwnerStatement`: which twin owns an object, signed by the object's key and by the Twin Identity. |
| `batch` | Binding v2. The `/rdo/1/batch` request and result, the node's `answer` (read policy per object, stop at 64 KiB) and the requester's `check_result`. |
| `references`, `offers` | Binding v2. The `/rdo/1/references` and `/rdo/1/offer` messages, the node's `answer` and the requester's `check_result` for each. |
| `rns::references`, `rns::offers` (feature `rns`) | `ReferenceService` answers both paths, `ReferenceLookup` follows the pages of a lookup, and `Outbox` offers owned records. |
| `rns::object` (feature `rns`) | Binding v2 on the network: `register`, `resolve` (starting from only the Destination) and `open_link` (identified Link to a resolved or cached object). |
| `rns` (feature) | The parts both bindings use and, with feature `binding-v1`, v1: `register_object` (also sets the path-response app data), `resolve_object` (starting from only the Destination: path request, signed announce, binding), `open_object_link` (identified Link), `call`, and `OwnerService` serving every registered object. |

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
- **Withdrawal** (`Request::withdraw`) commits a signed revision without a state.
  Nothing follows it. READ, batch reads and offers keep carrying it, so that
  others learn of it, and lookups leave it out. A receiver accepts it even if it
  lacks the revisions in between.
- **What a withdrawal names.** That of a Relationship or Property lists every
  object its revisions named (`Revision::withdrawn_from`), so a node can tell
  that it matters there even if it never saw the Relationship.
  `Revision::withdrawal` builds the list from the owner's history. The caller of
  WITHDRAW has no say in it. If more than `MAX_NAMED` (2,880) objects were named,
  it lists the latest. Any other object is withdrawn with null, as before.
- **Owner statements** show which twin owns an object. A record alone only shows
  that the holder of the object's key wrote it. `Owner::set_statement` attaches
  one per object, for every reader, and the store keeps it. Without a call there
  is none. `OwnerStatement::same_owner` answers yes, no, or `None` for unknown,
  which must not be shown as no.
- Legacy v1 has none of this: op 2 is unassigned there and gets REJECTED.
  `Revision::verify` does not know the binding, so it accepts roles and a
  withdrawal under a v1 key too.

### Lookup and offers

An object does not know what names it. A node keeps an index of the records it
holds, and answers for one object which Relationships and Properties name it.
Everything starts from the object's address: its node is the one to ask, and the
one to tell.

```rust
// The node: create the owners in the store that the service searches.
let store = Arc::new(SqliteStore::open("rdo.db")?);
owners.add(Owner::open_object(key, store.clone())?);
let service = ReferenceService::for_owner(owners.clone(), store);
tokio::spawn(async move { service.run().await });

// Another node: what is X the manager in?
let query = Query { role: Some("manager".into()), ..Query::new(x) };
let mut lookup = ReferenceLookup::new(query);
while let Some(page) = lookup.next(&transport, &link_to_x, timeout).await? { /* records */ }

// The owner of Relationships: tell the nodes at both ends.
let mut outbox = Outbox::new(owners.clone(), my_identity);
outbox.add(&relationship);
outbox.deliver(timeout).await; // again after owners.changed(), and to retry
```

- **What a lookup covers.** The accepted heads in one store: owned v2 objects,
  whose index entries change in the transaction of the commit, and replicas.
  Owners in another store, such as the private one of `Owner::for_object`, are
  not found. A result is never complete: the node says neither what it does not
  know nor what it withholds.
- **Who may see what.** `Policy::may_read_reference` decides per record and
  receives the object that was asked for. Its default is `may_read` on the
  record, which an application with per-object grants will answer with no for a
  foreign record. Override it to show an offered record to those who may read
  the object it names.
- **Whose offers count.** Nobody's, until `Policy::may_offer` accepts the sender.
  Others get the answer "not kept" for every record. An owner node keeps new
  records that name an object it owns, a records node those that name an object
  it holds, and both keep whatever follows a held record.
- **Limits** (`ReplicaLimits`): 16 MiB per sender and 256 MiB per store, counted
  as record bytes plus 512. At a bound new records are not kept. The withdrawal
  of a held record always is. `RecordStore::forget` frees space. Forgetting a
  withdrawal lets an older copy bring the object back.
- **Older or not.** A replica has no history. Only the direct predecessor of its
  head, and anything once it is withdrawn, is surely older and answered with 0.
  Other old revisions get 1, like a fork. If the head gets 1, `Outbox` offers all
  retained revisions in order, in case the node lacks some.
- **A withdrawal of something never seen** is kept like any other new record: if it
  lists an object in scope, and within the limits. An older copy that arrives later
  changes nothing.
- **Whom the outbox tells.** After a change, the nodes of the objects that the head
  and its predecessor name. After a withdrawal, those of the objects it lists. Objects of the same `OwnerService` are skipped. The queue is in
  memory: `add` the records again after a restart. A record that was never added
  stays private, whatever happens to it.
- **Statements.** A replica keeps the latest valid owner statement it received. Two
  of the same time that name different twins make the owner unknown, and the
  record goes out without either until a later one arrives.
- A storage failure is logged and the request dropped, because an empty answer
  would say that nothing matches.

Measured on 2026-12-24 with the `reference_lookup` example, node and client in one
process over loopback TCP on a 4-core VM that was also doing other work.
Relationships with two roles, 290 bytes per record, the client verifying each:

| Relationships of the object | Pages | First page | All pages | Node's part of a page | Offers kept per second |
|---|---|---|---|---|---|
| 1, `MemoryStore` | 1 | 0.5 ms | 0.5 ms | 0.01 ms | |
| 1, `SqliteStore` | 1 | 0.6 ms | 0.6 ms | 0.07 ms | |
| 100, `MemoryStore` | 1 | 6 ms | 6 ms | 0.1 ms | 15,000 |
| 100, `SqliteStore` | 1 | 7 ms | 7 ms | 1.4 ms | 13,000 |
| 10,000, `MemoryStore` | 45 | 13 ms | 0.57 s | 0.3 ms | 17,000 |
| 10,000, `SqliteStore` | 45 | 16 ms | 0.74 s | 4 ms | 11,000 |

With one record in each request, one request at a time, a node keeps 2,800 per
second in memory and 1,000 in SQLite, where each is a synced commit. A stored
Relationship takes 970 bytes of memory, 460 of them for its two index entries, or
530 bytes in the database, 160 of them for the index. Most of a lookup is the
client's signature checks.

```sh
cargo run --release -p rdo-core --features rns,sqlite --example reference_lookup
```

### Nodes and databases of earlier releases

Releases since 0.21 without RDO-0004 withdraw a Relationship or Property with
null, which is now invalid. Everything else is unchanged on the wire.

- **Mixed nodes.** Each side refuses the withdrawals of the other. A node that has
  not been updated keeps showing the Relationship. After its update, add the record to
  the owner's `Outbox` again, as after a restart: a refused offer is not repeated.
- **An owned object with an earlier withdrawal** does not open: `Owner::open_object`
  returns `InvalidRevision`. The other objects in the database do.
- **A replica with an earlier withdrawal** stays, and still keeps older copies away.
  Nodes that read it refuse it.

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

`Owner::for_object` keeps history and replay records in memory.
`Owner::create_object` publishes a chain to an `OwnerStore`, and
`Owner::open_object` loads it again:

```rust
let store = Arc::new(SqliteStore::open("rdo.db")?); // many objects, one file
Owner::create_object(key, vec![genesis], store.clone())?; // once per object
let owner = Owner::open_object(key_again, store)?;        // after every restart
```

These are for binding v2 and refuse a revision about any object but the one the
key derives. A legacy v1 owner uses `Owner::new`, `create` and `open`.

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

### Many objects on one node

By default a node opens every owner and registers every Destination at startup,
and keeps every revision in memory. That is the right choice for a small store.
With many objects, let the node look them up when a peer asks:

```rust
let store = Arc::new(SqliteStore::open("rdo.db")?);
let keys: Arc<dyn KeyProvider> = Arc::new(my_keys); // the application's key storage
transport.set_destination_resolver(
    Arc::new(RdoDestinationResolver::new(store.clone(), keys.clone())),
    LazyDestinationConfig::default(),
);
let config = LazyOwnerConfig::new(store, keys);
let owners = Arc::new(OwnerService::with_lazy(transport, policy, system_clock, config));
```

- **Bounds.** At most `max_active_destinations` Destinations and
  `max_active_owners` owners are in memory (1,024 each), and each owner keeps its
  last `history_window` revisions (2). The least recently used one goes first,
  never one with an open Link or a running request. `lazy_destination_stats` and
  `memory_stats` report the current numbers.
- **What starts a lookup.** Only a path request or a Link request, off the packet
  loop. An address that is not in the store is remembered as absent for 5 s, so
  an object created just after such a miss can take that long to answer.
- **At capacity or after 2 s** a path or Link request is treated as one for an
  unknown address: a transit node still forwards it. An operation that arrives
  while all owners are busy gets ERROR.
- **Authorization comes first.** The policy decides before the key or the history
  is read. Batch reads, lookups and `Outbox` never ask for the private key.
- **Older revisions stay in the store.** An identical retry and a withdrawal read
  them there, with the same results as a full history.
- `OwnerService::add` and `rns::object::register` still work beside it, for
  objects that should always be in memory. Binding v1 objects need them.
- An object from a database of before 0.21 has no key in the store. It is left out of
  batch reads and offers until its first operation.
- The first open after an upgrade adds an index of revision IDs to the database
  (schema 4). It continues after an interruption. Earlier releases cannot open the
  database afterwards.

Measured on 2026-12-30 with `examples/owner_scale_bench`: a laptop (Core Ultra 7
165H, ext4), one owner and one client over loopback TCP. 256-byte payloads, one
revision per object and 5,000 for one of them. "All" opens everything at startup; the
other rows give both caps. Each run reads up to 200 objects cold, then the same
ones warm, then 200 others.

| Objects | In memory | Ready | Peak RSS | Destinations / owners | Revisions | Cold p50 / p99 | Warm p50 / p99 |
|---:|---|---:|---:|---:|---:|---:|---:|
| 100,000 | All | 9.95 s | 379 MiB | 100,000 / 100,000 | 105,002 | 3.4 / 10.5 ms | 2.0 / 8.8 ms |
| 100,000 | 1,024 | 0.27 s | 26 MiB | 401 / 401 | 402 | 3.5 / 5.0 ms | 1.6 / 2.8 ms |
| 100,000 | 64 | 0.27 s | 22 MiB | 64 / 64 | 65 | 4.3 / 9.9 ms | 2.1 / 4.1 ms |
| 800,000 | All | 77.3 s | 2,863 MiB | 800,000 / 800,000 | 805,002 | 3.4 / 5.0 ms | 1.8 / 2.9 ms |
| 800,000 | 1,024 | 0.27 s | 26 MiB | 401 / 401 | 402 | 3.7 / 5.9 ms | 1.8 / 2.8 ms |
| 800,000 | 64 | 0.27 s | 23 MiB | 64 / 64 | 65 | 3.6 / 16.5 ms | 1.4 / 2.8 ms |

"Ready" includes a fixed 0.25 s wait for the connection and the first read. A
closed Link holds its Destination for up to 1 s, until the transport removes it.
With a cap of 64, three or four of about 265 Links opened in a row found no free
slot, and their lookups succeeded on the 2 s retry. Set the cap well above the
number of Links that open in one second.

```sh
cargo build --release -p rdo-core --features rns,sqlite --example owner_scale_bench
target/release/examples/owner_scale_bench --mode seed --dir DIR --objects 800000
target/release/examples/owner_scale_bench --mode lazy --dir DIR --active-cap 64
```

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
  vectors. 29 revisions verified, read as typed bodies and signed again byte for
  byte, 18 malformed ones with good signatures, six withdrawals built from their
  history, the arrival orders of a withdrawal, seven owner statements, four records, the same-owner cases, two
  batches and all ten operation cases, those with a withdrawal against both
  stores. A `Policy` without `may_withdraw` denies it.
- `tests/reference_vectors.rs`: the 14 lookup cases with their pages, three dropped
  requests, nine offer cases and both index states, byte for byte and against
  both stores, the database reopened between steps. Also gaps in a chain, bounds,
  competing owner statements, owned heads in the index, an upgraded database, one
  with withdrawals of the earlier form, and what a requester ignores.
- `tests/rns_references.rs` (`--features rns,sqlite`): three twins and a client
  over a relay. Four Relationships of three owners between the same two objects
  are offered to both ends and found from either address alone, with roles and
  owners. One is changed, then withdrawn while a node is down, which learns of it
  after its restart. Another is published and withdrawn in that time, and an old
  copy does not bring it back. A forged record, a false owner statement and an unknown
  sender are refused.
- `examples/graph_network`: three twins, a replica and a client as separate
  processes over two relays, on one machine or several, with 1,200 objects,
  nodes that are killed, and a stock Python relay. Commands and results are in the
  [runbook](../runbooks/rdo-graph-network-test.md).
- `tests/rns_records.rs`: an owner and a replica node over loopback TCP. The
  replica case uses the 500-byte RNS MTU and answers that stop at the size
  limit, refuses a record of another object, and continues on a new Link.
- `tests/owner_vectors.rs` (`--features binding-v1`): the v1 vectors. Every binding Destination and
  announce payload; revisions verified and re-signed byte for byte; the invalid revision; all six
  operation cases (read, apply, foreign mutation, stale, identical and
  conflicting retry) reproduce the exact result bytes and commit counts. A
  grant for one object gives nothing on another, and naming that other object
  does not reveal the grant. The operation cases of both bindings run against
  both stores, with the owner reopened before each retry.
- `tests/owner_sqlite.rs` (`--features sqlite,binding-v1`): lost response and restart,
  commits that fail before or after the disk has them, a transaction aborted at
  its last write, an owner process killed while committing, two owners on one
  database, missing and altered rows, replay expiry and bounds, and a database
  of the first schema. Loss of power is
  not tested.
- `tests/owner_window.rs` and `tests/lazy_owner_scalability.rs` (`--features rns,sqlite`):
  an owner with a short history answers retries and withdraws like one with all
  of it, on both stores; concurrent first requests load an object once and commit
  once; eviction, restart, refused callers, keyless reads, a full change queue,
  and the schema upgrade with an interruption.
- `rns-transport/tests/lazy_destination_resolver.rs`: a blocked lookup stops no
  other traffic; the bound with open Links; registration, removal and timeout
  during a lookup; unknown addresses evict nothing; transit goes on.
- `tests/rns_owner_store.rs` (`--features rns,binding-v1`): while one object's commit waits
  for its disk, another object answers and the runtime keeps running.
- `tests/lookup_vectors.rs` (`--features rns,binding-v1`): the seven raw v1 announce packets
  bind to their owner; the five negative lookups are refused.
- `tests/rns_multi_hop_lookup.rs`: four unannounced objects looked up together
  across two relays over loopback TCP, with the default 2% announce cap.
  `examples/two_relay_lookup` measures the same path with 1,000 objects; the
  [results](../performance/rdo-two-relay-lookup.md) show that the default limits
  carry that many once relays queue lookups (#884), and what happens without.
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
- Withdrawal, lookup and offers are tested between Rust nodes only, not yet with
  a Python Reticulum peer.
- Text items are capped at 1 KiB (the RPP limit); RDO itself only caps the
  whole revision at 48 KiB.
