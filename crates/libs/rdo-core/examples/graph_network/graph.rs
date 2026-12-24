//! Lays the graph over the IDs that the Twins created, and turns each item
//! into its first signed revision.

use std::collections::BTreeMap;

use rdo_core::cbor::Value;
use rdo_core::relation::{PROPERTY, RELATIONSHIP};
use rdo_core::{Property, PropertyValue, Relationship, Revision, SigningIdentity};

use crate::manifest::{Id, Item, Kind, Manifest, Member, Role, Target};
use crate::Res;

const TEXT: &str = "http://www.w3.org/2001/XMLSchema#string";
/// Relationship types and the roles of their ends.
const RELATIONS: [(&str, Option<(&str, &str)>); 4] = [
    ("urn:example:reportsTo", Some(("report", "manager"))),
    ("urn:example:partOf", Some(("part", "whole"))),
    ("urn:example:locatedAt", None),
    ("urn:example:worksWith", Some(("peer", "peer"))),
];
/// Fewer leave too little for the special cases and for the checks, each of
/// which changes relationships of its own.
pub const MIN_SIZES: Sizes = Sizes { objects: 30, relationships: 90, properties: 45 };

/// Totals over the three Twins.
#[derive(Clone, Copy, clap::Args)]
pub struct Sizes {
    #[arg(long, default_value_t = 300)]
    pub objects: usize,
    #[arg(long, default_value_t = 600)]
    pub relationships: usize,
    #[arg(long, default_value_t = 300)]
    pub properties: usize,
}

impl Sizes {
    pub fn check(&self) -> Res<()> {
        let all = [self.objects, self.relationships, self.properties];
        let least = [MIN_SIZES.objects, MIN_SIZES.relationships, MIN_SIZES.properties];
        if all.iter().zip(least).any(|(size, least)| *size < least || size % 3 != 0) {
            return Err(format!("sizes must be multiples of 3 and at least {least:?}").into());
        }
        Ok(())
    }

    pub fn per_twin(&self) -> usize {
        (self.objects + self.relationships + self.properties) / 3
    }
}

/// The IDs of one Twin, by kind.
struct Owned<'a> {
    name: &'a str,
    objects: &'a [Id],
    relationships: &'a [Id],
    properties: &'a [Id],
}

/// Merges what the nodes published about themselves into one manifest.
pub fn plan(members: Vec<Member>, sizes: &Sizes) -> Res<Manifest> {
    sizes.check()?;
    let twins: Vec<Owned> = members
        .iter()
        .filter(|member| member.role == Role::Twin)
        .map(|member| {
            if member.items.len() != sizes.per_twin() {
                return Err(format!("{} was made with other sizes", member.name).into());
            }
            let (objects, rest) = member.items.split_at(sizes.objects / 3);
            let (relationships, properties) = rest.split_at(sizes.relationships / 3);
            Ok(Owned { name: &member.name, objects, relationships, properties })
        })
        .collect::<Res<_>>()?;
    let [a, b, _] = twins.as_slice() else { return Err("three Twins are needed".into()) };
    let (hub, pair) = (a.objects[1], (a.objects[0], b.objects[0]));
    let mut items = Vec::new();
    for (index, twin) in twins.iter().enumerate() {
        items.extend(objects(twin));
        items.extend(relationships(&twins, index, hub, pair));
        items.extend(properties(&twins, index, hub));
    }
    // Some owners do not say who they are.
    items.iter_mut().skip(3).step_by(7).for_each(|item| item.stated = false);
    Ok(Manifest { members, hub, pair, items })
}

fn objects<'a>(twin: &'a Owned) -> impl Iterator<Item = Item> + 'a {
    twin.objects.iter().enumerate().map(|(number, id)| Item {
        id: *id,
        kind: Kind::Object,
        owner: twin.name.to_owned(),
        type_iri: "urn:example:Asset".into(),
        source: None,
        target: None,
        roles: None,
        private: number + 1 == twin.objects.len(),
        stated: true,
    })
}

fn relationships(twins: &[Owned], own: usize, hub: Id, (x, y): (Id, Id)) -> Vec<Item> {
    let relation = |index: usize| RELATIONS[index % RELATIONS.len()];
    let (reports, works) = (relation(0), relation(3));
    let special = match own {
        0 => vec![(x, y, ("urn:example:advises", Some(("advisor", "client")))), (x, y, works)],
        // The other direction, the same type without roles, and one object at both ends.
        1 => vec![(y, x, reports), (x, y, (reports.0, None)), (hub, hub, relation(1))],
        // The last two differ in nothing but their RDO ID.
        _ => vec![(x, y, reports), (x, y, works), (x, y, works)],
    };
    let object = |twin: usize, number: usize| {
        let objects = twins[twin % twins.len()].objects;
        objects[number % objects.len()]
    };
    let mut special = special.into_iter();
    let ids = twins[own].relationships.iter().enumerate();
    ids.map(|(number, id)| {
        // Ends that belong to the two other Twins, in both directions.
        let turn = 1 + number % 2;
        let (first, second) = (number * 7 + 2, number * 11 + 5);
        let usual = match number % 10 {
            0..=5 => (object(own + turn, first), object(own + 3 - turn, second)),
            6 | 7 => (object(own, first), object(own, first + 1 + number % 3)),
            8 => (object(own, first), object(own + turn, second)),
            _ if number % 20 == 9 => (hub, object(own + turn, second)),
            _ => (object(own + turn, first), hub),
        };
        let (source, destination, (type_iri, roles)) =
            special.next().unwrap_or((usual.0, usual.1, relation(number / 10 + number)));
        Item {
            id: *id,
            kind: Kind::Relationship,
            owner: twins[own].name.to_owned(),
            type_iri: type_iri.to_owned(),
            source: Some(source),
            target: Some(Target::Object(destination)),
            roles: roles.map(|(source, target)| (source.to_owned(), target.to_owned())),
            // One of those that name the hub.
            private: number == 29,
            stated: true,
        }
    })
    .collect()
}

fn properties(twins: &[Owned], own: usize, hub: Id) -> Vec<Item> {
    let pick = |ids: &[Id], number: usize| ids[number % ids.len()];
    let ids = twins[own].properties.iter().enumerate();
    ids.map(|(number, id)| {
        let other = &twins[(own + 1) % twins.len()];
        let source = match number % 3 {
            0 => pick(twins[own].objects, number),
            1 => pick(other.relationships, number / 3),
            _ => pick(other.objects, number),
        };
        let (type_iri, target) = match number % 5 {
            4 if number % 10 == 4 => ("urn:example:contact", Target::Object(hub)),
            4 => ("urn:example:contact", Target::Object(pick(other.objects, number * 3))),
            _ => ("urn:example:note", Target::Text(format!("{} {number}", twins[own].name))),
        };
        Item {
            id: *id,
            kind: Kind::Property,
            owner: twins[own].name.to_owned(),
            type_iri: type_iri.into(),
            source: Some(source),
            target: Some(target),
            roles: None,
            private: number + 1 == twins[own].properties.len(),
            stated: true,
        }
    })
    .collect()
}

/// The type field and body that `item` has in its first revision.
pub fn content(item: &Item) -> (String, BTreeMap<u64, Value>) {
    let source = item.source.map(|id| id.0).unwrap_or_default();
    let kind = item.type_iri.clone();
    match (item.kind, &item.target) {
        (Kind::Relationship, Some(Target::Object(destination))) => {
            let (source_role, destination_role) = item.roles.clone().unzip();
            let destination = destination.0;
            let body = Relationship { source, kind, destination, source_role, destination_role }
                .into_body();
            (RELATIONSHIP.into(), body)
        }
        (Kind::Property, Some(target)) => {
            let value = match target {
                Target::Object(id) => PropertyValue::Reference(id.0),
                Target::Text(text) => {
                    PropertyValue::Literal { datatype: TEXT.into(), text: text.clone() }
                }
            };
            (PROPERTY.into(), Property { source, kind, value }.into_body())
        }
        _ => (kind, BTreeMap::new()),
    }
}

/// The first revision, signed with the item's own key. Signing the same item
/// again gives the same bytes.
pub fn genesis(item: &Item, signer: &SigningIdentity) -> Res<Revision> {
    let (type_iri, body) = content(item);
    Ok(Revision::sign(signer, item.id.0, None, &type_iri, body)?)
}
