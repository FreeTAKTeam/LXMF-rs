//! Reticulum Distributed Objects (RDO): shared objects, and the relationships
//! between them, each with its own Reticulum Identity, address and single owner.
//!
//! **The [RDO specification] is a draft.** Its wire format and this API can
//! change in any 0.x release, so update all nodes of an RDO network together.
//!
//! Without features the crate is independent of a transport: it derives object
//! Destinations, binds signed announces to the requested object, signs and
//! verifies immutable revisions, and answers owner operations with
//! single-owner commits and replay. RDO does not depend on RPP or LXMF.
//!
//! # Features
//!
//! None is on by default.
//!
//! - `rns`: RDO over Reticulum. Adds the `rns` module, which finds an object from
//!   its address and serves or calls it over Links of `reticulum-rs-transport`,
//!   and `verify_announce` in [`object`] for raw announce packets.
//!   The services need a Tokio runtime.
//! - `sqlite`: adds `SqliteStore`, which keeps revisions, replay records and
//!   replicas across restarts. It compiles a bundled SQLite, which needs a C
//!   compiler. Object private keys are never stored.
//! - `binding-v1`: the legacy owner binding, for the Reticulum Package Protocol
//!   (RPP). Adds the `lookup` module, `Owner::new`, `create` and `open`, and with
//!   `rns` also `rns::register_object` and `rns::resolve_object`.
//!
//! # Where to start
//!
//! [`object`] is the owner binding, v2: one Identity per object. The legacy
//! binding v1, a shared Identity with tokens, uses the same [`revision`] and
//! [`owner`] operations, but gives an object a different RDO ID.
//!
//! A [`record`] (binding v2 only) lets a receiver check a revision whoever
//! sent it, and an owner [`statement`] in it shows which twin owns the object.
//! [`relation`] reads Relationships and Properties, [`references`] looks up those
//! that name an object, [`offers`] tells a node about them, and [`batch`] reads the records of many objects over one Link.
//!
//! The [guide] has the module overview, limits and measurements.
//!
//! [RDO specification]: https://github.com/FreeTAKTeam/ReticulumDistributedObject
//! [guide]: https://github.com/FreeTAKTeam/LXMF-rs/blob/main/docs/rpp/rdo-core.md

#![cfg_attr(docsrs, feature(doc_cfg))]

pub mod batch;
pub mod cbor;
pub mod error;
pub mod identity;
#[cfg(feature = "binding-v1")]
pub mod lookup;
pub mod object;
pub mod offers;
pub mod owner;
pub mod record;
pub mod references;
pub mod relation;
pub mod revision;
#[cfg(feature = "rns")]
pub mod rns;
pub mod statement;
pub mod store;

pub use error::{RdoError, Result};
pub use identity::{Destination, Digest, PublicIdentity, SigningIdentity};
#[cfg(feature = "binding-v1")]
pub use lookup::{object_destination, ObjectBinding, Token};
pub use object::ObjectIdentity;
pub use owner::{OpResult, Owner, Policy, Request, Status, DEFAULT_HISTORY_WINDOW};
pub use record::{Offered, Record};
pub use relation::{Property, PropertyValue, Relation, Relationship};
pub use revision::Revision;
pub use statement::OwnerStatement;
#[cfg(feature = "sqlite")]
pub use store::SqliteStore;
pub use store::{
    BoundedOwnerStore, HistoryWindow, MemoryStore, OwnerStore, RecordStore, StoreError,
};

/// Compiles and runs the example in the README.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
