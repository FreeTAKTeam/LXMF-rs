//! Record and batch-read vectors of owner binding v2, and the refusals the
//! vectors do not cover.

mod common;

use std::collections::BTreeMap;

use common::*;
use rdo_core::batch::{
    answer, check_result, decode_request, encode_request, Outcome, MAX_BATCH_OBJECTS,
};
use rdo_core::cbor::{self, Value};
use rdo_core::owner::MAX_MESSAGE;
use rdo_core::record::MAX_RECORD;
use rdo_core::revision::MAX_REVISION;
use rdo_core::{
    Destination, ObjectIdentity, Offered, Owner, OwnerStatement, Policy, PublicIdentity, RdoError,
    Record, Revision, SigningIdentity,
};
use serde_json::Value as Json;

fn destination(fixtures: &Json, label: &str) -> Destination {
    fixed(hex(&binding(fixtures, label)["destination_hex"]))
}

fn revision(fixtures: &Json, name: &str) -> Revision {
    let case = &fixtures["revisions"][name];
    let key = object_signer(fixtures, case["signer"].as_str().expect("signer")).public();
    ObjectIdentity::new(key).verify_revision(&hex(&case["cbor_hex"])).expect("fixture revision")
}

/// The owner of the labelled object with `head` as its newest revision.
fn owner_at(fixtures: &Json, label: &str, head: &str) -> Owner {
    let head = revision(fixtures, head);
    let mut chain = vec![head];
    if chain[0].parent.is_some() {
        chain.insert(0, revision(fixtures, "property_genesis"));
    }
    Owner::for_object(object_signer(fixtures, label), chain).expect("owner")
}

fn record_bytes(key: &PublicIdentity, revision: &[u8]) -> Vec<u8> {
    let items = vec![Value::Uint(1), Value::Bytes(key.0.to_vec()), Value::Bytes(revision.to_vec())];
    cbor::encode(&Value::Array(items))
}

#[test]
fn every_record_case() {
    let fixtures = fixtures_v2();
    let cases = fixtures["records"].as_array().expect("records");
    assert_eq!(cases.len(), 6);
    for case in cases {
        let bytes = hex(&case["cbor_hex"]);
        let accepted = Record::accept(&bytes, &fixed(hex(&case["requested_hex"])));
        match case["expected"].as_str() {
            Some("accept") => {
                assert_eq!(accepted.expect("valid record").encode(), bytes, "{}", case["case"])
            }
            _ => assert!(accepted.is_err(), "{} must be refused", case["case"]),
        }
    }
    let head = owner_at(&fixtures, "Property", "property_successor").record().expect("record");
    assert_eq!(head.encode(), hex(&cases[0]["cbor_hex"]), "an owner builds the same bytes");
}

#[test]
fn a_changed_record_is_refused() {
    let fixtures = fixtures_v2();
    let property = destination(&fixtures, "Property");
    let key = object_signer(&fixtures, "Property").public();
    let head = revision(&fixtures, "property_successor").bytes;
    Record::accept(&record_bytes(&key, &head), &property).expect("unchanged");

    let mut tampered = head.clone();
    let value = tampered.windows(4).position(|window| window == b"beta").expect("value");
    tampered[value] = b'B';
    let refused = Record::accept(&record_bytes(&key, &tampered), &property);
    assert_eq!(refused, Err(RdoError::InvalidSignature));

    // The verifying key alone does not name the object: its X25519 half is
    // part of the Identity too.
    let mut forged = key;
    forged.0[0] ^= 1;
    let refused = Record::accept(&record_bytes(&forged, &head), &property);
    assert!(matches!(refused, Err(RdoError::InvalidRevision(_))));

    // A correct record, but of another object than the one asked for.
    let object = destination(&fixtures, "Object");
    let refused = Record::accept(&record_bytes(&key, &head), &object);
    assert!(matches!(refused, Err(RdoError::InvalidRevision(_))));

    // The key derives the requested object and signed the revision, but the
    // revision names another object.
    let signer = object_signer(&fixtures, "Property");
    let other = Revision::sign(&signer, object, None, "urn:example:type", BTreeMap::new());
    let refused = Record::accept(&record_bytes(&key, &other.expect("signs").bytes), &property);
    assert!(matches!(refused, Err(RdoError::InvalidRevision(_))));
}

#[test]
fn only_the_direct_successor_replaces_a_head() {
    let fixtures = fixtures_v2();
    let signer = object_signer(&fixtures, "Property");
    let genesis = revision(&fixtures, "property_genesis");
    let successor = revision(&fixtures, "property_successor");
    let next = |parent: &Revision, value: &str| {
        let mut body = genesis.body.clone().expect("body");
        body.insert(1, Value::Text(value.into()));
        Revision::sign(&signer, genesis.object, Some(parent.id), &genesis.type_iri, body)
            .expect("signs")
    };
    assert_eq!(genesis.compare_offer(&genesis), Offered::Head);
    assert_eq!(genesis.compare_offer(&successor), Offered::Successor);
    assert_eq!(successor.compare_offer(&genesis), Offered::Unconfirmed, "older");
    assert_eq!(successor.compare_offer(&next(&genesis, "fork")), Offered::Unconfirmed);
    assert_eq!(genesis.compare_offer(&next(&successor, "ahead")), Offered::Unconfirmed);
    let other = revision(&fixtures, "object_genesis");
    assert_eq!(genesis.compare_offer(&other), Offered::Unconfirmed);
}

/// The reader may read everything except the listed objects.
struct Except(PublicIdentity, Vec<Destination>);

impl Policy for Except {
    fn may_read(&self, who: &PublicIdentity, object: &Destination) -> bool {
        *who == self.0 && !self.1.contains(object)
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
}

struct Node {
    owners: BTreeMap<Destination, Owner>,
    policy: Except,
    reader: PublicIdentity,
}

impl Node {
    fn from_vectors(fixtures: &Json) -> Self {
        let batch = &fixtures["batch"];
        assert_eq!(batch["principal"], "reader");
        let reader = public(fixtures, "reader_public_hex");
        let holdings = batch["holdings"].as_object().expect("holdings");
        let owners = holdings
            .iter()
            .map(|(label, head)| {
                let owner = owner_at(fixtures, label, head.as_str().expect("head"));
                (owner.object(), owner)
            })
            .collect();
        let denied = batch["denied_to_reader"].as_array().expect("denied");
        let denied =
            denied.iter().map(|label| destination(fixtures, label.as_str().expect("label")));
        Self { owners, policy: Except(reader, denied.collect()), reader }
    }

    fn answer(&self, who: Option<&PublicIdentity>, request: &[u8]) -> Option<Vec<u8>> {
        answer(who, request, &self.policy, |object| {
            Some(self.owners.get(object)?.record().expect("v2 owner").encode())
        })
    }
}

#[test]
fn every_batch_case() {
    let fixtures = fixtures_v2();
    let node = Node::from_vectors(&fixtures);
    let cases = fixtures["batch"]["cases"].as_array().expect("batch cases");
    assert_eq!(cases.len(), 2);
    for case in cases {
        let request = hex(&case["request"]["cbor_hex"]);
        let asked = decode_request(&request).expect("valid request");
        assert_eq!(encode_request(&asked).expect("encodes"), request, "{}", case["case"]);
        let result = node.answer(Some(&node.reader), &request).expect("answered");
        assert_eq!(result, hex(&case["result"]["cbor_hex"]), "{}: result bytes", case["case"]);
        let outcomes = check_result(&asked, &result).expect("valid result");
        assert_eq!(outcomes.len(), asked.len());
        assert!(outcomes.iter().all(|outcome| !matches!(outcome, Outcome::Invalid(_))));
    }
}

#[test]
fn requests_that_are_dropped() {
    let fixtures = fixtures_v2();
    let node = Node::from_vectors(&fixtures);
    let cases = fixtures["batch"]["dropped_requests"].as_array().expect("dropped requests");
    assert_eq!(cases.len(), 2);
    for case in cases {
        let request = hex(&case["cbor_hex"]);
        assert_eq!(node.answer(Some(&node.reader), &request), None, "{}", case["case"]);
    }
    let valid = encode_request(&[destination(&fixtures, "Object")]).expect("request");
    assert!(node.answer(Some(&node.reader), &valid).is_some());
    assert_eq!(node.answer(None, &valid), None, "unidentified");
    assert_eq!(node.answer(Some(&node.reader), b"\xff"), None, "undecodable");
    let request = |version: u64, objects: Vec<Value>| {
        let items = vec![Value::Uint(version), Value::Array(objects)];
        node.answer(Some(&node.reader), &cbor::encode(&Value::Array(items)))
    };
    let numbered = |count: usize| {
        (0..count as u128).map(|n| Value::Bytes(n.to_be_bytes().to_vec())).collect::<Vec<_>>()
    };
    assert_eq!(request(2, numbered(1)), None, "unsupported version");
    assert_eq!(request(1, vec![Value::Bytes(vec![0; 15])]), None, "short Destination");
    assert!(request(1, numbered(MAX_BATCH_OBJECTS)).is_some());
    assert_eq!(request(1, numbered(MAX_BATCH_OBJECTS + 1)), None, "too many objects");
}

#[test]
fn a_bad_entry_is_reported_for_its_object_only() {
    let fixtures = fixtures_v2();
    let (property, relationship) =
        (destination(&fixtures, "Property"), destination(&fixtures, "Relationship"));
    let record = |label: &str, head: &str| {
        Value::Bytes(owner_at(&fixtures, label, head).record().expect("record").encode())
    };
    let property_record = record("Property", "property_successor");
    let relationship_record = record("Relationship", "relationship_genesis");
    let result = |entries: Vec<Value>| {
        cbor::encode(&Value::Array(vec![Value::Uint(1), Value::Array(entries)]))
    };
    let asked = [property, relationship];

    let swapped = result(vec![relationship_record.clone(), property_record.clone()]);
    let outcomes = check_result(&asked, &swapped).expect("result");
    assert!(outcomes.iter().all(|outcome| matches!(outcome, Outcome::Invalid(_))));

    let one_bad = result(vec![Value::Uint(7), relationship_record.clone()]);
    let outcomes = check_result(&asked, &one_bad).expect("result");
    assert!(matches!(outcomes[0], Outcome::Invalid(_)));
    assert!(matches!(&outcomes[1], Outcome::Record(record)
        if record.object().destination() == relationship));

    let short = check_result(&asked, &result(vec![property_record.clone()])).expect("result");
    assert_eq!(short.len(), 1, "the second entry was not considered");
    assert!(check_result(&asked, &result(Vec::new())).is_err(), "a node answers one entry");
    let long = result(vec![property_record, relationship_record, Value::Null]);
    assert!(check_result(&asked, &long).is_err(), "more entries than objects");
}

/// A node stops at 64 KiB, but a record of the largest revision always fits.
#[test]
fn results_stop_at_the_size_limit() {
    let signer = |seed: u8| SigningIdentity::from_private_bytes(&[seed; 64]);
    let owner = |seed: u8, filler: usize| {
        let signer = signer(seed);
        let object = ObjectIdentity::new(signer.public()).destination();
        let body = BTreeMap::from([(0, Value::Bytes(vec![0; filler]))]);
        let genesis = Revision::sign(&signer, object, None, "urn:example:type", body)?;
        Owner::for_object(signer, vec![genesis])
    };
    let mut largest = (0..MAX_REVISION).rev().find_map(|size| owner(1, size).ok()).expect("fits");
    assert_eq!(largest.head().bytes.len(), MAX_REVISION);
    let statement = OwnerStatement::issue(&signer(1), &signer(10), u64::MAX);
    largest.set_statement(Some(statement)).expect("statement");
    assert_eq!(largest.record().expect("record").encode().len(), MAX_RECORD);

    let reader = signer(9).public();
    let policy = Except(reader, Vec::new());
    let mut owners = vec![largest];
    owners.extend((2..8).map(|seed| owner(seed, 5_000).expect("owner")));
    let objects: Vec<Destination> = owners.iter().map(Owner::object).collect();
    let request = encode_request(&objects).expect("request");
    let result = answer(Some(&reader), &request, &policy, |object| {
        let owner = owners.iter().find(|owner| owner.object() == *object)?;
        Some(owner.record().expect("record").encode())
    })
    .expect("answered");
    assert!(result.len() <= MAX_MESSAGE);
    let outcomes = check_result(&objects, &result).expect("result");
    assert_eq!(outcomes.len(), 4, "49 KiB plus three records of 5 KiB");
    assert!(outcomes.iter().all(|outcome| matches!(outcome, Outcome::Record(_))));
}

#[cfg(feature = "binding-v1")]
#[test]
fn a_legacy_v1_owner_has_no_record() {
    let fixtures = fixtures();
    let genesis = hex(&fixtures["revisions"]["property_genesis"]["cbor_hex"]);
    let genesis = Revision::verify(&genesis, &owner(&fixtures).public()).expect("genesis");
    let owner = Owner::new(owner(&fixtures), vec![genesis]).expect("v1 owner");
    assert!(owner.record().is_err());
}
