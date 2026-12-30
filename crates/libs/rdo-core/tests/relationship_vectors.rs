//! Relationships and Properties across twins: bodies with roles, withdrawal and
//! owner statements. Lookup and offers are in `reference_vectors.rs`.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use common::*;
use rdo_core::relation::RELATIONSHIP;
use rdo_core::revision::MAX_NAMED;
use rdo_core::{
    batch, Destination, ObjectIdentity, Offered, OpResult, Owner, OwnerStatement, OwnerStore,
    Policy, PublicIdentity, RdoError, Record, Relation, Relationship, Request, Revision, Status,
};
use serde_json::Value as Json;

fn destination(fixtures: &Json, label: &str) -> Destination {
    fixed(hex(&binding(fixtures, label)["destination_hex"]))
}

fn identity(fixtures: &Json, label: &str) -> ObjectIdentity {
    ObjectIdentity::new(object_signer(fixtures, label).public())
}

/// The relationship section of the owner vectors has the same layout.
fn sections() -> [Json; 2] {
    [fixtures_v2()["relationships"].clone(), relationship_fixtures()]
}

#[test]
fn every_revision_verifies_and_resigns_byte_for_byte() {
    for (fixtures, count) in sections().iter().zip([7, 22]) {
        for binding in list(&fixtures["bindings"]) {
            let key = object_signer(fixtures, text(&binding["label"])).public();
            assert_eq!(key.0.to_vec(), hex(&binding["public_hex"]));
            let derived = ObjectIdentity::new(key).destination();
            assert_eq!(derived.to_vec(), hex(&binding["destination_hex"]));
        }
        let revisions = fixtures["revisions"].as_object().expect("revisions");
        assert_eq!(revisions.len(), count);
        for (name, case) in revisions {
            let revision = named_revision(fixtures, name);
            assert_eq!(revision.id.to_vec(), hex(&case["revision_hash_hex"]), "{name}");
            assert_eq!(revision.is_withdrawal(), name.contains("_withdrawn"), "{name}");
            // The typed view holds everything that the body does.
            let body = match revision.relation() {
                Some(Relation::Relationship(relationship)) => Some(relationship.into_body()),
                Some(Relation::Property(property)) => Some(property.into_body()),
                None => revision.body.clone(),
            };
            let signer = object_signer(fixtures, text(&case["signer"]));
            let (object, parent, kind) = (revision.object, revision.parent, &revision.type_iri);
            let resigned = match body {
                Some(body) => Revision::sign(&signer, object, parent, kind, body),
                None => {
                    let parent = parent.expect("a withdrawal has a parent");
                    let named = revision.withdrawn_from.clone();
                    Revision::sign_withdrawal(&signer, object, parent, kind, named)
                }
            };
            assert_eq!(resigned.expect("signs").bytes, revision.bytes, "{name}");
        }
    }
}

/// Each has a good signature, so only the structural check refuses it.
#[test]
fn malformed_bodies_are_refused() {
    let [owners, relationships] = sections();
    let cases = [
        (&owners, list(&owners["invalid_structure"]), 4),
        (&relationships, list(&relationships["invalid_revisions"]), 14),
    ];
    for (fixtures, cases, count) in cases {
        assert_eq!(cases.len(), count);
        for case in cases {
            let object = identity(fixtures, text(&case["signer"]));
            let refused = object.verify_revision(&hex(&case["cbor_hex"])).expect_err("refused");
            assert_ne!(refused, RdoError::InvalidSignature, "{}", case["case"]);
        }
    }
}

#[test]
fn roles_are_limited_in_bytes_and_a_withdrawal_ends_the_chain() {
    let fixtures = relationship_fixtures();
    let signer = object_signer(&fixtures, "RolesByC");
    let object = destination(&fixtures, "RolesByC");
    let sign = |role: &str| {
        let relationship = Relationship {
            source: [1; 16],
            kind: "urn:example:reportsTo".into(),
            destination: [2; 16],
            source_role: None,
            destination_role: Some(role.into()),
        };
        Revision::sign(&signer, object, None, RELATIONSHIP, relationship.into_body())
    };
    let genesis = sign(&"é".repeat(64)).expect("128 bytes");
    assert!(sign(&"é".repeat(65)).is_err(), "65 characters, but 130 bytes");
    assert!(sign("").is_err());

    let withdraw = |history: &[Revision]| Revision::withdrawal(&signer, history);
    let withdrawn = withdraw(std::slice::from_ref(&genesis)).expect("withdraws");
    assert!(withdrawn.is_withdrawal() && withdrawn.relation().is_none());
    assert!(withdrawn.successor(&signer, genesis.body.clone().expect("body")).is_err());
    assert!(withdraw(&[genesis.clone(), withdrawn.clone()]).is_err());
    assert!(withdraw(&[]).is_err());
    // Not even a well-signed revision that names it.
    let after = Revision::sign(
        &signer,
        object,
        Some(withdrawn.id),
        RELATIONSHIP,
        genesis.body.clone().expect("body"),
    )
    .expect("the revision alone looks fine");
    assert!(withdrawn.check_successor(&after).is_err());
    let chain = vec![genesis, withdrawn, after];
    assert!(Owner::for_object(signer, chain).is_err());
}

/// The owner builds the list from what it has retained, byte for byte.
#[test]
fn a_withdrawal_names_every_object_that_its_revisions_named() {
    let fixtures = relationship_fixtures();
    let cases = [
        vec!["other_roles_by_a", "other_roles_by_a_changed", "other_roles_by_a_withdrawn"],
        vec!["moved_by_c", "moved_by_c_changed", "moved_by_c_withdrawn"],
        vec!["self_by_a", "self_by_a_withdrawn"],
        vec!["name_property", "name_property_withdrawn"],
        vec!["reference_property", "reference_property_withdrawn"],
        vec!["third_object", "third_object_withdrawn"],
    ];
    for names in cases {
        let mut history = chain(&fixtures, &names);
        let expected = history.pop().expect("withdrawal");
        let signer = object_signer(&fixtures, text(&fixtures["revisions"][names[0]]["signer"]));
        assert_eq!(Revision::withdrawal(&signer, &history), Ok(expected), "{}", names[0]);
    }
}

#[test]
fn a_withdrawal_leaves_out_the_objects_named_first_if_not_all_fit() {
    let key = rdo_core::SigningIdentity::from_private_bytes(&[1; 64]);
    let object = ObjectIdentity::new(key.public()).destination();
    let end = |number: usize| -> Destination {
        let mut end = [0; 16];
        end[8..].copy_from_slice(&(number as u64).to_be_bytes());
        end
    };
    let body = |number| {
        let relationship = Relationship {
            source: end(0),
            kind: "urn:example:dependsOn".into(),
            destination: end(number),
            source_role: None,
            destination_role: None,
        };
        relationship.into_body()
    };
    let mut history =
        vec![Revision::sign(&key, object, None, RELATIONSHIP, body(1)).expect("genesis")];
    for number in 2..=MAX_NAMED {
        let head = &history[history.len() - 1];
        history.push(head.successor(&key, body(number)).expect("successor"));
    }
    let withdrawn = Revision::withdrawal(&key, &history).expect("fits the size limit");
    let named: BTreeSet<Destination> =
        (0..=MAX_NAMED).filter(|number| *number != 1).map(end).collect();
    assert_eq!(withdrawn.withdrawn_from, named);
    assert_eq!(Revision::verify(&withdrawn.bytes, &key.public()), Ok(withdrawn));
}

#[test]
fn a_withdrawal_replaces_any_head_for_good() {
    let fixtures = relationship_fixtures();
    let cases = list(&fixtures["receive_order"]);
    assert_eq!(cases.len(), 4);
    for case in cases {
        let mut head: Option<Revision> = None;
        for (arrival, expected) in
            list(&case["arrivals"]).iter().zip(list(&case["head_after_each"]))
        {
            let arrival = named_revision(&fixtures, text(arrival));
            let replaces =
                head.as_ref().is_none_or(|head| head.compare_offer(&arrival) == Offered::Successor);
            if replaces {
                head = Some(arrival);
            }
            let expected = named_revision(&fixtures, text(expected));
            assert_eq!(head.as_ref(), Some(&expected), "{}", case["case"]);
        }
    }
    let changed = named_revision(&fixtures, "other_roles_by_a_changed");
    let signer = object_signer(&fixtures, "OtherRolesByA");
    let (object, kind) = (changed.object, "urn:example:type");
    let other_type = Revision::sign_withdrawal(&signer, object, [0; 32], kind, BTreeSet::new());
    let compared = changed.compare_offer(&other_type.expect("signs"));
    assert_eq!(compared, Offered::Unconfirmed, "a successor keeps the type");
    let foreign = named_revision(&fixtures, "roles_by_c");
    let withdrawn = named_revision(&fixtures, "other_roles_by_a_withdrawn");
    assert_eq!(foreign.compare_offer(&withdrawn), Offered::Unconfirmed, "another object");
}

fn twin(fixtures: &Json, name: &Json) -> PublicIdentity {
    PublicIdentity(fixed(hex(&fixtures["twins"][text(name)]["public_hex"])))
}

#[test]
fn owner_statements_need_both_signatures() {
    let fixtures = relationship_fixtures();
    let cases = list(&fixtures["owner_statements"]);
    assert_eq!(cases.len(), 7);
    for case in cases {
        let label = text(&case["object"]);
        let bytes = hex(&case["cbor_hex"]);
        let accepted = OwnerStatement::accept(&bytes, &identity(&fixtures, label));
        if case["expected"] == "reject" {
            assert_eq!(accepted, Err(RdoError::InvalidSignature), "{}", case["case"]);
            continue;
        }
        let accepted = accepted.expect("valid statement");
        assert_eq!(accepted.twin(), twin(&fixtures, &case["twin"]));
        let private = hex(&fixtures["twins"][text(&case["twin"])]["identity_private_hex"]);
        let twin = rdo_core::SigningIdentity::from_private_bytes(&fixed(private));
        let issued =
            OwnerStatement::issue(&object_signer(&fixtures, label), &twin, accepted.issued());
        assert_eq!((issued.as_bytes(), &issued), (bytes.as_slice(), &accepted));
        let other = identity(&fixtures, "NoRolesByA");
        assert!(OwnerStatement::accept(&bytes, &other).is_err(), "about another object");
    }
}

fn statement(fixtures: &Json, object: &str) -> Option<OwnerStatement> {
    let cases = list(&fixtures["owner_statements"]);
    let case = cases.iter().find(|c| c["object"] == object && c["expected"] == "accept")?;
    let object = identity(fixtures, object);
    Some(OwnerStatement::accept(&hex(&case["cbor_hex"]), &object).expect("valid"))
}

#[test]
fn a_missing_statement_is_no_evidence() {
    let fixtures = relationship_fixtures();
    let cases = list(&fixtures["same_owner"]);
    assert_eq!(cases.len(), 3);
    for case in cases {
        let of = |field: &str| statement(&fixtures, text(&case[field]));
        let (relationship, object) = (of("relationship"), of("object"));
        let same = OwnerStatement::same_owner(relationship.as_ref(), object.as_ref());
        assert_eq!(same, case["result"].as_bool(), "{}", case["relationship"]);
    }
}

#[test]
fn the_latest_statement_counts_unless_twins_disagree() {
    let key = |seed: u8| rdo_core::SigningIdentity::from_private_bytes(&[seed; 64]);
    let issue = |twin: u8, issued| OwnerStatement::issue(&key(1), &key(twin), issued);
    assert_eq!(OwnerStatement::current(&[]), None);
    let moved = [issue(2, 5), issue(3, 6), issue(2, 4)];
    assert_eq!(OwnerStatement::current(&moved), Some(&moved[1]));
    assert_eq!(OwnerStatement::current(&[issue(2, 6), issue(3, 6)]), None);
    let settled = [issue(2, 6), issue(3, 6), issue(3, 7)];
    assert_eq!(OwnerStatement::current(&settled), Some(&settled[2]));
}

#[test]
fn records_carry_an_optional_statement() {
    let fixtures = relationship_fixtures();
    let cases = list(&fixtures["records"]);
    assert_eq!(cases.len(), 4);
    for case in cases {
        let bytes = hex(&case["cbor_hex"]);
        let record = Record::accept_any(&bytes);
        if case["expected"] == "reject" {
            assert!(matches!(record, Err(RdoError::InvalidStatement(_))), "{record:?}");
            continue;
        }
        let record = record.expect("valid record");
        assert_eq!(record.encode(), bytes, "{}", case["case"]);
        let revision = named_revision(&fixtures, text(&case["revision"]));
        assert_eq!(record.revision(), &revision);
        assert_eq!(Record::accept(&bytes, &revision.object).as_ref(), Ok(&record));
        assert!(Record::accept(&bytes, &[0; 16]).is_err());
        let expected = (!case["twin"].is_null()).then(|| twin(&fixtures, &case["twin"]));
        assert_eq!(record.statement().map(OwnerStatement::twin), expected);
    }
}

fn chain(fixtures: &Json, names: &[&str]) -> Vec<Revision> {
    names.iter().map(|name| named_revision(fixtures, name)).collect()
}

fn operations_match_every_case(new_store: impl Fn(&str) -> Arc<dyn OwnerStore>) {
    let fixtures = relationship_fixtures();
    let operations = &fixtures["operations"];
    let (label, cases) = (text(&operations["object"]), list(&operations["cases"]));
    assert_eq!(cases.len(), 8);
    let policy = FixturePolicy {
        reader: public(&fixtures, "reader_public_hex"),
        editor: public(&fixtures, "editor_public_hex"),
    };
    let now = fixtures["fixture_time"].as_u64().expect("fixture time");
    let link = destination(&fixtures, label);
    let names = ["other_roles_by_a", "other_roles_by_a_changed", "other_roles_by_a_withdrawn"];
    for case in cases {
        let name = text(&case["case"]);
        let who = public(&fixtures, &format!("{}_public_hex", text(&case["principal"])));
        let prior = cases.iter().find(|prior| prior["case"] == case["prior_request"]);
        let start = text(&prior.unwrap_or(case)["initial_head"]);
        let length = names.iter().position(|name| *name == start).expect("in the chain") + 1;
        let store = new_store(name);
        let signer = || object_signer(&fixtures, label);
        let history = chain(&fixtures, &names[..length]);
        let mut owner = Owner::create_object(signer(), history, store.clone()).expect(name);
        if let Some(prior) = prior {
            let request = hex(&prior["request"]["cbor_hex"]);
            owner.handle(Some(&who), &link, &request, now, &policy).expect("prior result");
            owner = Owner::open_object(signer(), store).expect("open");
        }
        let before = owner.history().len();
        let request = hex(&case["request"]["cbor_hex"]);
        assert_eq!(Request::decode(&request).expect(name).encode(), request, "{name}");
        let result = owner.handle(Some(&who), &link, &request, now, &policy).expect(name);
        assert_eq!(result, hex(&case["result"]["cbor_hex"]), "{name}: result bytes");
        let commits = case["new_commits"].as_u64().expect("commits") as usize;
        assert_eq!(owner.history().len() - before, commits, "{name}: commits");
    }
    let withdraw = hex(&cases[0]["request"]["cbor_hex"]);
    let request = Request::decode(&withdraw).expect("request");
    let expected = request.expected.expect("expected");
    let built = Request::withdraw(request.id, request.object, expected, request.expires);
    assert_eq!(built.encode(), withdraw);
}

#[test]
fn withdrawal_operations_match_every_case() {
    operations_match_every_case(in_memory);
}

#[cfg(feature = "sqlite")]
#[test]
fn withdrawal_operations_match_every_case_in_sqlite() {
    let dir = tempfile::tempdir().expect("tempdir");
    operations_match_every_case(in_sqlite(dir.path()));
}

/// A policy written before withdrawal existed.
struct Editors(PublicIdentity);

impl Policy for Editors {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        *who == self.0
    }
}

#[test]
fn a_policy_without_a_withdrawal_rule_denies_it() {
    let fixtures = relationship_fixtures();
    let editor = public(&fixtures, "editor_public_hex");
    let genesis = named_revision(&fixtures, "other_roles_by_a");
    let signer = object_signer(&fixtures, "OtherRolesByA");
    let mut owner = Owner::for_object(signer, vec![genesis.clone()]).expect("owner");
    let link = owner.object();
    let withdraw = Request::withdraw([1; 16], link, genesis.id, 60).encode();
    let result = owner.handle(Some(&editor), &link, &withdraw, 0, &Editors(editor));
    let result = OpResult::decode(&result.expect("answered")).expect("result");
    assert_eq!((result.status, result.version), (Status::NotAuthorized, None));
}

/// Binding v1 has no withdrawal: the operation stays unassigned there.
#[cfg(feature = "binding-v1")]
#[test]
fn a_legacy_v1_owner_refuses_a_withdrawal() {
    let editor = public(&fixtures_v2(), "editor_public_hex");
    let fixtures = common::fixtures();
    let genesis = hex(&fixtures["revisions"]["property_genesis"]["revision_hash_hex"]);
    let v1 = history(&fixtures, &common::owner(&fixtures).public(), &genesis);
    let mut owner = Owner::new(common::owner(&fixtures), v1).expect("v1 owner");
    let link = owner.object();
    for expected in [owner.head().id, [0; 32]] {
        let withdraw = Request::withdraw([expected[0]; 16], link, expected, 60).encode();
        let policy = FixturePolicy { reader: editor, editor };
        let result = owner.handle(Some(&editor), &link, &withdraw, 0, &policy);
        let result = OpResult::decode(&result.expect("answered")).expect("result");
        assert_eq!((result.status, result.version), (Status::Rejected, None));
    }
}

/// The caller's rights come from the Relationship's owner. Twin A owns the
/// source and still may not change it.
#[test]
fn an_endpoint_owner_has_no_right_over_the_relationship() {
    let section = &fixtures_v2()["relationships"];
    let fixtures = fixtures_v2();
    let reader = public(&fixtures, "reader_public_hex");
    let editor = public(&fixtures, "editor_public_hex");
    let policy = FixturePolicy { reader, editor };
    let cases = list(&section["operations"]);
    assert_eq!(cases.len(), 2);
    for case in cases {
        let genesis = named_revision(section, "cross_relationship_genesis");
        assert_eq!(genesis.id.to_vec(), hex(&case["initial_head_hex"]));
        let who = match text(&case["principal"]) {
            "editor" => editor,
            twin => PublicIdentity(fixed(hex(&section["twins"][twin]))),
        };
        let signer = object_signer(section, "CrossRelationship");
        let mut owner = Owner::for_object(signer, vec![genesis]).expect("owner");
        let request = hex(&case["request"]["cbor_hex"]);
        let result = owner.handle(Some(&who), &owner.object(), &request, 1_700_000_000, &policy);
        assert_eq!(result, Some(hex(&case["result"]["cbor_hex"])), "{}", case["case"]);
        let commits = case["new_commits"].as_u64().expect("commits") as usize;
        assert_eq!(owner.history().len(), 1 + commits);
    }
}

#[test]
fn one_batch_reads_a_relationship_and_both_ends() {
    let fixtures = fixtures_v2();
    let section = &fixtures["relationships"];
    let reader = public(&fixtures, "reader_public_hex");
    let policy = FixturePolicy { reader, editor: reader };
    let cases = list(&section["batch"]["cases"]);
    assert_eq!(cases.len(), 2);
    for case in cases {
        let holdings: BTreeMap<Destination, Vec<u8>> = case["holdings"]
            .as_object()
            .expect("holdings")
            .iter()
            .map(|(label, head)| {
                let head = named_revision(section, text(head));
                let owner = Owner::for_object(object_signer(section, label), vec![head]);
                let record = owner.expect("owner").record().expect("record");
                (destination(section, label), record.encode())
            })
            .collect();
        let request = hex(&case["request"]["cbor_hex"]);
        let held = |object: &Destination| holdings.get(object).cloned();
        let result = batch::answer(Some(&reader), &request, &policy, held);
        assert_eq!(result, Some(hex(&case["result"]["cbor_hex"])), "{}", case["case"]);
    }
}

#[test]
fn an_owner_keeps_the_statement_it_attached() {
    statement_survives(in_memory("one"));
}

#[cfg(feature = "sqlite")]
#[test]
fn an_owner_keeps_the_statement_it_attached_in_sqlite() {
    let dir = tempfile::tempdir().expect("tempdir");
    statement_survives(in_sqlite(dir.path())("one"));
}

fn statement_survives(store: Arc<dyn OwnerStore>) {
    let fixtures = relationship_fixtures();
    let signer = || object_signer(&fixtures, "OtherRolesByA");
    let genesis = named_revision(&fixtures, "other_roles_by_a");
    let mut owner = Owner::create_object(signer(), vec![genesis], store.clone()).expect("owner");
    assert_eq!(owner.record().expect("record").statement(), None);
    let foreign = statement(&fixtures, "Object");
    assert!(matches!(owner.set_statement(foreign), Err(RdoError::InvalidStatement(_))));
    let own = statement(&fixtures, "OtherRolesByA");
    owner.set_statement(own.clone()).expect("attached");

    let mut owner = Owner::open_object(signer(), store.clone()).expect("open");
    let record = owner.record().expect("record");
    assert_eq!(record.statement(), own.as_ref());
    assert_eq!(Record::accept_any(&record.encode()), Ok(record));
    owner.set_statement(None).expect("removed");
    let owner = Owner::open_object(signer(), store).expect("open");
    assert_eq!(owner.record().expect("record").statement(), None);
}
