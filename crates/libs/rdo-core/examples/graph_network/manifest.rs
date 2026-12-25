//! The public description of one test network: who takes part, and every
//! object with its RDO ID, owner and first content. It holds no private keys.
//! The checks compare the network with it.

use std::fmt;
use std::path::Path;

use rdo_core::identity::destination_hash;
use rdo_core::{Destination, PublicIdentity};
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

use crate::Res;

/// An RDO ID or node address, hex in JSON.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub Destination);

/// A 64-byte public key, hex in JSON.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key(pub PublicIdentity);

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex::encode(self.0))
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        fixed_hex(deserializer).map(Id)
    }
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex::encode(self.0 .0))
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        fixed_hex(deserializer).map(|key| Key(PublicIdentity(key)))
    }
}

fn fixed_hex<'de, D: Deserializer<'de>, const N: usize>(from: D) -> Result<[u8; N], D::Error> {
    let bytes = hex::decode(String::deserialize(from)?).map_err(de::Error::custom)?;
    bytes.try_into().map_err(|_| de::Error::custom("wrong length"))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Fabric transport node.
    Relay,
    /// Owns objects.
    Twin,
    /// Holds copies under `rdo.records`.
    Replica,
    /// Runs the checks.
    Client,
}

/// The identities the client acts as, each with its own connection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Persona {
    /// May read everything that is not private.
    Reader,
    /// May also read private objects, propose and withdraw.
    Editor,
    /// May read and propose, but not withdraw.
    Rival,
    /// Known to nobody.
    Stranger,
}

impl Persona {
    pub const ALL: [Self; 4] = [Self::Reader, Self::Editor, Self::Rival, Self::Stranger];
}

/// What one node publishes about itself (`public.json`).
#[derive(Clone, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    pub role: Role,
    pub keys: Vec<Key>,
    pub items: Vec<Id>,
}

impl Member {
    /// The node's `rdo.records` address: where a replica answers batches, and
    /// where every node takes the client's test commands.
    pub fn address(&self) -> Destination {
        destination_hash(&self.keys[0].0 .0, "rdo.records")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Object,
    Relationship,
    Property,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Object(Id),
    Text(String),
}

/// One object, relationship or property as its owner first publishes it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Item {
    pub id: Id,
    pub kind: Kind,
    /// Name of the owning Twin.
    pub owner: String,
    /// The special type, such as `urn:example:reportsTo`.
    #[serde(rename = "type")]
    pub type_iri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Id>,
    /// Relationship destination, or property value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// Roles of source and destination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<(String, String)>,
    /// Only the client's editor, the Twins and the replica may read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// Its records carry an owner statement.
    pub stated: bool,
}

impl Item {
    pub fn destination(&self) -> Option<Id> {
        match self.target {
            Some(Target::Object(id)) => Some(id),
            _ => None,
        }
    }

    /// Whether this names `object` at either end.
    pub fn names(&self, object: Id) -> bool {
        self.source == Some(object) || self.destination() == Some(object)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub members: Vec<Member>,
    /// An object that many relationships and properties name.
    pub hub: Id,
    /// Two objects of different Twins, joined by several relationships.
    pub pair: (Id, Id),
    pub items: Vec<Item>,
}

impl Manifest {
    pub fn read(path: &Path) -> Res<Self> {
        let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn member(&self, name: &str) -> Res<&Member> {
        let found = self.members.iter().find(|member| member.name == name);
        found.ok_or_else(|| format!("{name} is not in the manifest").into())
    }

    pub fn with_role(&self, role: Role) -> impl Iterator<Item = &Member> {
        self.members.iter().filter(move |member| member.role == role)
    }

    pub fn only(&self, role: Role) -> Res<&Member> {
        self.with_role(role).next().ok_or_else(|| format!("no {role:?} in the manifest").into())
    }

    pub fn item(&self, id: Id) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn of_kind(&self, kind: Kind) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(move |item| item.kind == kind)
    }

    /// The owner of an object, by name.
    pub fn owner(&self, id: Id) -> Option<&str> {
        self.item(id).map(|item| item.owner.as_str())
    }
}
