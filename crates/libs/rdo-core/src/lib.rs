//! Reticulum Distributed Object (RDO) owner binding.
//!
//! Transport-independent: derives object Destinations, binds signed
//! announces to the requested object, signs and verifies immutable
//! revisions, and serves owner operations with single-owner commits and
//! replay. The optional `rns` feature validates raw RNS announce packets; the
//! optional `sqlite` feature keeps owner state across restarts.
//! RDO does not depend on RPP or LXMF.
//!
//! [`object`] is the current binding, v2: one Identity per object. [`lookup`]
//! is the legacy binding v1, a shared Identity with tokens, still pinned by
//! RPP. Both use the same [`revision`] and [`owner`] operations, but an object
//! has a different RDO ID under each.
//!
//! A [`record`] (binding v2 only) lets a receiver check a revision whoever
//! sent it, and an owner [`statement`] in it shows which twin owns the object.
//! [`relation`] reads Relationships and Properties, [`references`] looks up those
//! that name an object, [`offers`] tells a node about them, and [`batch`] reads the records of many objects over one Link.

pub mod batch;
pub mod cbor;
pub mod error;
pub mod identity;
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
pub use lookup::{object_destination, ObjectBinding, Token};
pub use object::ObjectIdentity;
pub use owner::{Op, OpResult, Owner, Policy, Request, Status};
pub use record::{Offered, Record};
pub use relation::{Property, PropertyValue, Relation, Relationship};
pub use revision::Revision;
pub use statement::OwnerStatement;
#[cfg(feature = "sqlite")]
pub use store::SqliteStore;
pub use store::{MemoryStore, OwnerStore, RecordStore, StoreError};
