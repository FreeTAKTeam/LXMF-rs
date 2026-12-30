//! What Relationship and Property bodies say, without their integer keys.

use std::collections::BTreeMap;

use crate::cbor::{self, Value};
use crate::error::{RdoError, Result};
use crate::identity::Destination;
use crate::revision::Revision;

/// Revision type of every Relationship. The specialized type is in the body.
pub const RELATIONSHIP: &str = "https://freetakteam.github.io/rdo/ontology#Relationship";
/// Revision type of every Property. The specialized type is in the body.
pub const PROPERTY: &str = "https://freetakteam.github.io/rdo/ontology#Property";
/// Longest role, in UTF-8 bytes. An empty role is invalid too.
pub const MAX_ROLE: usize = 128;

/// One object's connection to another. Any number of them may join the same two
/// objects, with different owners: only the RDO ID tells them apart.
///
/// Nothing here is checked before [`Revision::sign`], which refuses a role that
/// is empty or longer than [`MAX_ROLE`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relationship {
    pub source: Destination,
    /// The specialized type, such as `rpp:Contains`.
    pub kind: String,
    pub destination: Destination,
    /// What the source is in this Relationship. `None` if it does not say.
    pub source_role: Option<String>,
    /// What the destination is in this Relationship.
    pub destination_role: Option<String>,
}

impl Relationship {
    /// The body for a revision of type [`RELATIONSHIP`].
    pub fn into_body(self) -> BTreeMap<u64, Value> {
        let role = |role: Option<String>| role.map(Value::Text);
        fields([
            (0, Some(Value::Bytes(self.source.to_vec()))),
            (1, Some(Value::Text(self.kind))),
            (2, Some(Value::Bytes(self.destination.to_vec()))),
            (3, role(self.source_role)),
            (4, role(self.destination_role)),
        ])
    }

    fn from_body(body: &BTreeMap<u64, Value>) -> Result<Self> {
        let mut fields = cbor::Fields::new(body.clone());
        let relationship = Self {
            source: fields.fixed(0)?,
            kind: fields.required(1)?.into_text()?,
            destination: fields.fixed(2)?,
            source_role: role(&mut fields, 3)?,
            destination_role: role(&mut fields, 4)?,
        };
        fields.finish()?;
        Ok(relationship)
    }
}

fn role(fields: &mut cbor::Fields, key: u64) -> Result<Option<String>> {
    let role = fields.opt_text(key)?;
    match &role {
        Some(role) if !valid_role(role) => {
            Err(RdoError::InvalidRevision("role must have 1 to 128 bytes"))
        }
        _ => Ok(role),
    }
}

pub(crate) fn valid_role(role: &str) -> bool {
    (1..=MAX_ROLE).contains(&role.len())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropertyValue {
    Reference(Destination),
    Literal { datatype: String, text: String },
}

/// One attribute of the source object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    pub source: Destination,
    /// The specialized type, such as `urn:example:name`.
    pub kind: String,
    pub value: PropertyValue,
}

impl Property {
    /// The body for a revision of type [`PROPERTY`].
    pub fn into_body(self) -> BTreeMap<u64, Value> {
        let value = match self.value {
            PropertyValue::Reference(object) => {
                vec![Value::Uint(0), Value::Bytes(object.to_vec())]
            }
            PropertyValue::Literal { datatype, text } => {
                vec![Value::Uint(1), Value::Text(datatype), Value::Text(text)]
            }
        };
        fields([
            (0, Some(Value::Bytes(self.source.to_vec()))),
            (1, Some(Value::Text(self.kind))),
            (2, Some(Value::Array(value))),
        ])
    }

    fn from_body(body: &BTreeMap<u64, Value>) -> Result<Self> {
        let mut fields = cbor::Fields::new(body.clone());
        let source = fields.fixed(0)?;
        let kind = fields.required(1)?.into_text()?;
        let value = fields.required(2)?.into_array()?;
        fields.finish()?;
        let value = match <[Value; 2]>::try_from(value) {
            Ok([Value::Uint(0), object]) => PropertyValue::Reference(object.into_fixed()?),
            Err(value) => match <[Value; 3]>::try_from(value) {
                Ok([Value::Uint(1), Value::Text(datatype), Value::Text(text)]) => {
                    PropertyValue::Literal { datatype, text }
                }
                _ => return Err(BAD_VALUE),
            },
            _ => return Err(BAD_VALUE),
        };
        Ok(Self { source, kind, value })
    }
}

const BAD_VALUE: RdoError =
    RdoError::InvalidRevision("Property value must be a reference or typed literal");

fn fields<const N: usize>(entries: [(u64, Option<Value>); N]) -> BTreeMap<u64, Value> {
    entries.into_iter().filter_map(|(key, value)| Some((key, value?))).collect()
}

pub(crate) fn is_relation(type_iri: &str) -> bool {
    matches!(type_iri, RELATIONSHIP | PROPERTY)
}

/// A revision that says something about other objects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relation {
    Relationship(Relationship),
    Property(Property),
}

impl Relation {
    /// `None` if `type_iri` is not one of the two base types. Their bodies are
    /// for the profile of that type to check.
    pub(crate) fn decode(type_iri: &str, body: &BTreeMap<u64, Value>) -> Result<Option<Self>> {
        Ok(match type_iri {
            RELATIONSHIP => Some(Self::Relationship(Relationship::from_body(body)?)),
            PROPERTY => Some(Self::Property(Property::from_body(body)?)),
            _ => None,
        })
    }

    /// The object at the source and, unless the value is a literal, the one at
    /// the other end. They can be the same object.
    pub fn ends(&self) -> (Destination, Option<Destination>) {
        match self {
            Self::Relationship(relationship) => {
                (relationship.source, Some(relationship.destination))
            }
            Self::Property(Property {
                source, value: PropertyValue::Reference(object), ..
            }) => (*source, Some(*object)),
            Self::Property(property) => (property.source, None),
        }
    }
}

impl Revision {
    /// What a Relationship or Property says. `None` for any other type and for
    /// a withdrawal, which says nothing.
    pub fn relation(&self) -> Option<Relation> {
        // Signing and verifying have both checked the body.
        Relation::decode(&self.type_iri, self.body.as_ref()?).ok().flatten()
    }
}
