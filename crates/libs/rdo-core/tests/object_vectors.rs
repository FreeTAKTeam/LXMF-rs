//! RDO owner binding v2 vectors: one Identity per object.

mod common;

use std::sync::Arc;

use common::*;
use rdo_core::{
    Destination, ObjectIdentity, Owner, OwnerStore, PublicIdentity, RdoError, Revision,
};

#[test]
fn every_binding_reconstructs_its_destination() {
    let fixtures = fixtures_v2();
    let bindings = fixtures["bindings"].as_array().expect("bindings");
    assert_eq!(bindings.len(), 7);
    for binding in bindings {
        let label = binding["label"].as_str().expect("label");
        let key = object_signer(&fixtures, label).public();
        assert_eq!(key.0.to_vec(), hex(&binding["public_hex"]), "{label}");
        let destination = ObjectIdentity::new(key).destination();
        assert_eq!(destination.to_vec(), hex(&binding["destination_hex"]), "{label}");
    }
}

#[test]
fn revisions_verify_and_resign_byte_for_byte() {
    let fixtures = fixtures_v2();
    let revisions = fixtures["revisions"].as_object().expect("revisions");
    assert_eq!(revisions.len(), 4);
    for (name, case) in revisions {
        let signer = object_signer(&fixtures, case["signer"].as_str().expect("signer"));
        let bytes = hex(&case["cbor_hex"]);
        let revision =
            ObjectIdentity::new(signer.public()).verify_revision(&bytes).expect("valid revision");
        assert_eq!(revision.id.to_vec(), hex(&case["revision_hash_hex"]), "{name}");
        let body = revision.body.clone().expect("body");
        let resigned =
            Revision::sign(&signer, revision.object, revision.parent, &revision.type_iri, body);
        assert_eq!(resigned.expect("signs").bytes, bytes, "{name}: deterministic signature");
    }
    let key = object_signer(&fixtures, "Property").public();
    let head = hex(&fixtures["revisions"]["property_successor"]["revision_hash_hex"]);
    let chain = history(&fixtures, &key, &head);
    chain[0].check_successor(&chain[1]).expect("successor names the head");
}

#[test]
fn invalid_revision_is_refused() {
    let fixtures = fixtures_v2();
    let case = &fixtures["invalid_revision"];
    assert_eq!(case["expected"], "reject_signature");
    let object = ObjectIdentity::new(PublicIdentity(fixed(hex(&case["expected_public_hex"]))));
    let refused = object.verify_revision(&hex(&case["cbor_hex"]));
    assert_eq!(refused, Err(RdoError::InvalidSignature));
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
    let fixtures = fixtures_v2();
    let signer = || object_signer(&fixtures, "Property");
    let create = |history, store| Owner::create_object(signer(), history, store).expect("create");
    let open = |store| Owner::open_object(signer(), store).expect("open");
    assert_eq!(check_operations(&fixtures, &signer().public(), new_store, create, open), 7);
}

/// Binding v1 let one Identity sign for many objects. Under v2 a revision
/// about any other object is refused, although its signature is good.
#[test]
fn one_identity_cannot_own_a_second_object() {
    let fixtures = fixtures_v2();
    let signer = object_signer(&fixtures, "Property");
    let genesis = hex(&fixtures["revisions"]["property_genesis"]["cbor_hex"]);
    let genesis = Revision::verify(&genesis, &signer.public()).expect("genesis");
    let other: Destination = fixed(hex(&binding(&fixtures, "Object")["destination_hex"]));
    let second = Revision::sign(
        &signer,
        other,
        None,
        &genesis.type_iri,
        genesis.body.clone().expect("body"),
    )
    .expect("a well-formed revision about another object");
    Revision::verify(&second.bytes, &signer.public()).expect("the signature is good");

    let object = ObjectIdentity::new(signer.public());
    assert!(matches!(object.verify_revision(&second.bytes), Err(RdoError::InvalidRevision(_))));
    let store = in_memory("shared");
    let refused = Owner::create_object(signer, vec![second.clone()], store.clone()).err();
    assert!(matches!(refused, Some(RdoError::InvalidRevision(_))));

    // Nor is it opened from a store that a v1 owner filled.
    #[cfg(feature = "binding-v1")]
    {
        let signer = || object_signer(&fixtures, "Property");
        Owner::create(signer(), vec![second], store.clone()).expect("v1 owner");
        let unknown = Some(RdoError::Store(rdo_core::StoreError::UnknownObject));
        assert_eq!(Owner::open_object(signer(), store).err(), unknown);
    }
}
