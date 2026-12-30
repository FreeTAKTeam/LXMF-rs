# rdo-core

Reticulum Distributed Objects (RDO) in Rust: applications share objects, and the
relationships between them, over a [Reticulum](https://reticulum.network) network
without a central server.

- **Every object has its own identity.** Each one has its own Reticulum Identity.
  Its address follows from its key and is all another node needs to find it.
- **One owner.** Only the holder of an object's key can commit a change. Others can
  propose one, and the owner's policy decides.
- **Copies you can check.** Every revision is signed. A record can come from any
  node and is checked against the object's address. That proves who signed it, not
  that it is the latest.
- **Relationships are objects too.** Each has a type, optional roles for its two
  ends, and an owner, who need not own either end. Two objects can have several. A
  node can be asked which relationships name an object.

**Status: draft.** The [RDO specification](https://github.com/FreeTAKTeam/ReticulumDistributedObject)
is a draft. Its wire format and this API can change in any 0.x release, so update
all nodes of an RDO network together.

## Features

```sh
cargo add rdo-core --features rns,sqlite
```

| Feature | What it adds |
| --- | --- |
| none (default) | Addresses, signed revisions, records, relationships, owner operations and a store in memory. No network. |
| `rns` | RDO over Reticulum: find an object from its address, then serve or call it over Links. Uses Tokio and [`reticulum-rs-transport`](https://crates.io/crates/reticulum-rs-transport), whose types are part of this API: depend on the same version. |
| `sqlite` | `SqliteStore`, which keeps revisions, replay records and replicas across restarts. Compiles a bundled SQLite, which needs a C compiler. |

Rust 1.89 or newer.

## Example

A relationship between two objects, published by its owner and checked by a
receiver that knows only its address:

```rust
use rdo_core::relation::RELATIONSHIP;
use rdo_core::{ObjectIdentity, Owner, Record, Relationship, Revision, SigningIdentity};

fn main() -> rdo_core::Result<()> {
    // One key per object. Real keys are 64 random bytes, not a repeated one.
    let key = |byte| SigningIdentity::from_private_bytes(&[byte; 64]);
    let address = |key: &SigningIdentity| ObjectIdentity::new(key.public()).destination();
    let (sensor, vehicle) = (address(&key(1)), address(&key(2)));

    // The relationship is an object: it has a key and an address of its own.
    let mounting_key = key(3);
    let mounting = address(&mounting_key);
    let body = Relationship {
        source: sensor,
        kind: "urn:example:mountedOn".into(),
        destination: vehicle,
        source_role: Some("sensor".into()),
        destination_role: Some("carrier".into()),
    }
    .into_body();
    let first = Revision::sign(&mounting_key, mounting, None, RELATIONSHIP, body)?;
    let owner = Owner::for_object(mounting_key, vec![first])?;

    // These bytes can reach the receiver through any node.
    let bytes = owner.record()?.encode();
    let record = Record::accept(&bytes, &mounting)?;
    assert!(record.revision().relation().is_some());
    Ok(())
}
```

With `rns`, `OwnerService` serves such owners on the network and
`rns::object::resolve` finds them. `examples/reference_lookup.rs` shows both, with
a lookup of the relationships that name an object.

## What the application does

- **Keys.** This crate never stores an object's private key. Create, encrypt and
  back up one key per object. An object whose key is lost cannot be changed or
  served again.
- **Announcing.** Register an object with `rns::object::register`, so that path
  requests for it are answered. Announce it if others should learn of it unasked.
- **Policy.** Implement `Policy` to say who may read, propose, withdraw or offer.

Use binding v2, one Identity per object: the modules `object` and `rns::object`, and
`Owner::for_object`, `create_object` and `open_object`. Binding v1, with one Identity
for many objects (the modules `lookup`, and `Owner::new`, `create` and `open`), is
legacy and kept for the Reticulum Package Protocol.

## More

- [Guide](https://github.com/FreeTAKTeam/LXMF-rs/blob/main/docs/rpp/rdo-core.md):
  modules, limits, measurements, tests and what is not done yet
- [API documentation](https://docs.rs/rdo-core)
- [RDO specification](https://github.com/FreeTAKTeam/ReticulumDistributedObject) and
  its test vectors

`rdo-core` is part of [Fabric](https://github.com/FreeTAKTeam/LXMF-rs) and has the same
version number. Licensed under EPL-2.0 or GPL-2.0-or-later.
