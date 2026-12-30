//! RDO owner binding v1 vectors: Destinations, revisions and owner operations.

mod common;

use std::sync::Arc;

use common::*;
use rdo_core::lookup::{announce_app_data, object_destination};
use rdo_core::{
    Destination, OpResult, Owner, OwnerStore, Policy, PublicIdentity, RdoError, Request, Revision,
    Status,
};

#[test]
fn every_binding_reconstructs_its_destination_and_app_data() {
    let fixtures = fixtures();
    let owner = owner(&fixtures).public();
    assert_eq!(owner, public(&fixtures, "owner_public_hex"));
    let bindings = fixtures["bindings"].as_array().expect("bindings");
    assert!(bindings.len() >= 7, "Object, Property, Relationship and M2 examples");
    for binding in bindings {
        let token = fixed(hex(&binding["token_hex"]));
        let destination: [u8; 16] = fixed(hex(&binding["destination_hex"]));
        assert_eq!(object_destination(&owner, &token), destination, "{}", binding["label"]);
        let packet = hex(&binding["announce_packet_hex"]);
        assert!(packet.ends_with(&announce_app_data(&token)), "{}", binding["label"]);
    }
}

#[test]
fn revisions_verify_and_resign_byte_for_byte() {
    let fixtures = fixtures();
    let owner = owner(&fixtures);
    let mut previous: Option<Revision> = None;
    for name in ["property_genesis", "property_successor"] {
        let case = &fixtures["revisions"][name];
        let bytes = hex(&case["cbor_hex"]);
        let revision = Revision::verify(&bytes, &owner.public()).expect(name);
        assert_eq!(revision.id.to_vec(), hex(&case["revision_hash_hex"]), "{name}");
        let resigned = Revision::sign(
            &owner,
            revision.object,
            revision.parent,
            &revision.type_iri,
            revision.body.clone().expect("body"),
        )
        .expect(name);
        assert_eq!(resigned.bytes, bytes, "{name}: deterministic signature");
        if let Some(previous) = &previous {
            previous.check_successor(&revision).expect("successor names the head");
        }
        previous = Some(revision);
    }
    let relationship = hex(&fixtures["revisions"]["relationship_genesis"]["cbor_hex"]);
    Revision::verify(&relationship, &owner.public()).expect("relationship genesis");
}

#[test]
fn invalid_revision_is_refused() {
    let fixtures = fixtures();
    let case = &fixtures["invalid_revision"];
    let owner = PublicIdentity(fixed(hex(&case["expected_owner_public_hex"])));
    let error = Revision::verify(&hex(&case["cbor_hex"]), &owner).expect_err("invalid revision");
    assert_eq!(case["expected"].as_str(), Some("reject_signature"), "fixture class");
    assert_eq!(error, RdoError::InvalidSignature);
}

#[test]
fn owner_operations_match_every_case() {
    operations_match_every_case(in_memory);
}

#[cfg(feature = "sqlite")]
#[test]
fn owner_operations_match_every_case_in_sqlite() {
    let dir = tempfile::tempdir().expect("tempdir");
    operations_match_every_case(in_sqlite(dir.path()));
}

fn operations_match_every_case(new_store: impl Fn(&str) -> Arc<dyn OwnerStore>) {
    let fixtures = fixtures();
    let create = |history, store| Owner::create(owner(&fixtures), history, store).expect("create");
    let link: Destination = fixed(hex(&binding(&fixtures, "Property")["destination_hex"]));
    let open = |store| Owner::open(owner(&fixtures), &link, store).expect("open");
    let key = owner(&fixtures).public();
    assert_eq!(check_operations(&fixtures, &key, new_store, create, open), 6);
}

#[test]
fn unidentified_undecodable_and_expired_requests() {
    let fixtures = fixtures();
    let now = fixtures["fixture_time"].as_u64().expect("fixture time");
    let editor = public(&fixtures, "editor_public_hex");
    let policy = FixturePolicy { reader: editor, editor };
    let genesis = hex(&fixtures["revisions"]["property_genesis"]["revision_hash_hex"]);
    let mut owner =
        Owner::new(owner(&fixtures), history(&fixtures, &owner(&fixtures).public(), &genesis))
            .expect("owner");
    let link = owner.object();
    let read = Request::read([7; 16], link, now + 60).encode();
    assert!(owner.handle(None, &link, &read, now, &policy).is_none(), "unidentified is dropped");
    assert!(owner.handle(Some(&editor), &link, b"\xff", now, &policy).is_none());
    let late = owner.handle(Some(&editor), &link, &read, now + 60, &policy).expect("result");
    assert_eq!(OpResult::decode(&late).expect("result").status, Status::Rejected);
    let too_long = Request::read([8; 16], link, now + 301).encode();
    let result = owner.handle(Some(&editor), &link, &too_long, now, &policy).expect("result");
    assert_eq!(OpResult::decode(&result).expect("result").status, Status::Rejected);
    let wrong_link = owner.handle(
        Some(&editor),
        &[9; 16],
        &Request::read([9; 16], link, now + 60).encode(),
        now,
        &policy,
    );
    assert_eq!(
        OpResult::decode(&wrong_link.expect("result")).expect("result").status,
        Status::Rejected
    );
}

/// Per-object grants: each principal may read and change only the listed
/// objects.
struct Grants(Vec<(PublicIdentity, Destination)>);

impl Policy for Grants {
    fn may_read(&self, who: &PublicIdentity, object: &Destination) -> bool {
        self.0.contains(&(*who, *object))
    }
    fn may_propose(&self, who: &PublicIdentity, object: &Destination) -> bool {
        self.may_read(who, object)
    }
}

#[test]
fn policy_decides_for_the_object_the_link_reaches() {
    let fixtures = fixtures();
    let now = fixtures["fixture_time"].as_u64().expect("fixture time");
    let editor = public(&fixtures, "editor_public_hex");
    let reader = public(&fixtures, "reader_public_hex");
    let genesis = hex(&fixtures["revisions"]["property_genesis"]["revision_hash_hex"]);
    let mut owner =
        Owner::new(owner(&fixtures), history(&fixtures, &owner(&fixtures).public(), &genesis))
            .expect("owner");
    let (object, other) = (owner.object(), [9; 16]);
    let policy = Grants(vec![(editor, object), (reader, other)]);
    let body = owner.head().body.clone().expect("body");
    let mut status = |who: &PublicIdentity, request: Request| {
        let result = owner.handle(Some(who), &object, &request.encode(), now, &policy);
        let result = OpResult::decode(&result.expect("result")).expect("decodes");
        assert_eq!(result.status == Status::Applied, result.value.is_some());
        result.status
    };
    let expected = fixed(genesis);
    assert_eq!(status(&editor, Request::read([1; 16], object, now + 60)), Status::Applied);
    // The reader holds a grant, but for another object.
    let read = Request::read([2; 16], object, now + 60);
    assert_eq!(status(&reader, read), Status::NotAuthorized);
    let propose = Request::propose([3; 16], object, expected, body, now + 60);
    assert_eq!(status(&reader, propose), Status::NotAuthorized);
    // Naming that other object on this Link neither works nor reveals the grant.
    let named = Request::read([4; 16], other, now + 60);
    assert_eq!(status(&reader, named), Status::NotAuthorized);
    assert_eq!(status(&editor, Request::read([5; 16], other, now + 60)), Status::Rejected);
}
