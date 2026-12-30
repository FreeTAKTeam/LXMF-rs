//! Lookup and offers against the binding v2 vectors, and the stores behind
//! them.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::*;
use rdo_core::cbor::{self, Value};
use rdo_core::offers::{self, recipients};
use rdo_core::references::{self, answer, check_result, Query, MAX_REFERENCES};
use rdo_core::relation::{PROPERTY, RELATIONSHIP};
use rdo_core::store::{Provenance, ReplicaLimits, Scope, Terms};
use rdo_core::{
    Destination, MemoryStore, ObjectIdentity, OpResult, Owner, OwnerStatement, OwnerStore, Policy,
    Property, PropertyValue, PublicIdentity, Record, RecordStore, Relationship, Request, Revision,
    SigningIdentity, Status,
};
use serde_json::Value as Json;

trait Store: OwnerStore + RecordStore {}
impl<S: OwnerStore + RecordStore> Store for S {}

/// Runs a test with a memory store and with a database. Each call of the
/// argument opens the store: a restart for the database, nothing for memory.
fn with_every_store(test: impl Fn(&dyn Fn() -> Arc<dyn Store>)) {
    let memory: Arc<dyn Store> = Arc::new(MemoryStore::default());
    test(&|| memory.clone());
    #[cfg(feature = "sqlite")]
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("rdo.db");
        test(&|| Arc::new(rdo_core::SqliteStore::open(&path).expect("store")));
    }
}

fn terms(sender: u8, scope: Scope) -> Terms {
    Terms { sender: [sender; 16], now: 5, scope, limits: ReplicaLimits::default() }
}

fn destination(fixtures: &Json, label: &str) -> Destination {
    fixed(hex(&binding(fixtures, label)["destination_hex"]))
}

fn label_of<'a>(fixtures: &'a Json, object: &Destination) -> &'a str {
    let bindings = list(&fixtures["bindings"]);
    let found = bindings.iter().find(|b| hex(&b["destination_hex"]) == object);
    text(&found.expect("known object")["label"])
}

/// The record of a named fixture revision, without an owner statement.
fn record(fixtures: &Json, name: &str) -> Record {
    let signer = object_signer(fixtures, text(&fixtures["revisions"][name]["signer"]));
    record_of(&signer, &named_revision(fixtures, name), None)
}

fn record_of(
    key: &SigningIdentity,
    revision: &Revision,
    statement: Option<&OwnerStatement>,
) -> Record {
    let mut items = vec![
        Value::Uint(1),
        Value::Bytes(key.public().0.to_vec()),
        Value::Bytes(revision.bytes.clone()),
    ];
    items.extend(statement.map(|statement| Value::Bytes(statement.as_bytes().to_vec())));
    Record::accept_any(&cbor::encode(&Value::Array(items))).expect("valid record")
}

struct Reader {
    editor: PublicIdentity,
    denied: Vec<Destination>,
}

impl Policy for Reader {
    fn may_read(&self, who: &PublicIdentity, object: &Destination) -> bool {
        *who == self.editor || !self.denied.contains(object)
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
    fn may_offer(&self, sender: &PublicIdentity) -> bool {
        *sender == self.editor
    }
}

fn reader_policy(fixtures: &Json) -> Reader {
    let denied = list(&fixtures["lookup"]["denied_to_reader"]).iter();
    Reader {
        editor: public(fixtures, "editor_public_hex"),
        denied: denied.map(|label| destination(fixtures, text(label))).collect(),
    }
}

#[test]
fn every_lookup_case() {
    let fixtures = relationship_fixtures();
    let lookup = &fixtures["lookup"];
    let policy = reader_policy(&fixtures);
    let cases = list(&lookup["cases"]);
    assert_eq!(cases.len(), 14);
    with_every_store(|open: &dyn Fn() -> Arc<dyn Store>| {
        let holdings = list(&lookup["holdings"]);
        let records: Vec<Record> =
            holdings.iter().map(|name| record(&fixtures, text(name))).collect();
        let kept = open().keep(&records, &terms(1, Scope::Any)).expect("kept");
        assert_eq!(kept, vec![true; records.len()]);
        let store = open();
        for case in cases {
            let name = text(&case["case"]);
            let who = public(&fixtures, &format!("{}_public_hex", text(&case["principal"])));
            let request = hex(&case["request"]["cbor_hex"]);
            let query = Query::decode(&request).expect(name);
            assert_eq!(query.encode().expect(name), request, "{name}");
            let most = case["node_stops_after"].as_u64().expect("limit") as usize;
            let result = answer(Some(&who), &request, &policy, &*store, most).expect("store");
            let result = result.expect("answered");
            assert_eq!(result, hex(&case["result"]["cbor_hex"]), "{name}: result bytes");
            let page = check_result(&query, &result).expect(name);
            let matches: Vec<Record> =
                list(&case["matches"]).iter().map(|m| record(&fixtures, text(m))).collect();
            assert_eq!((page.records, page.ignored), (matches, 0), "{name}");
        }
        for case in list(&lookup["dropped_requests"]) {
            let request = hex(&case["cbor_hex"]);
            let result = answer(Some(&policy.editor), &request, &policy, &*store, 9);
            assert_eq!(result, Ok(None), "{}", case["case"]);
        }
        let valid = Query::new([1; 16]).encode().expect("request");
        assert_eq!(answer(None, &valid, &policy, &*store, 9), Ok(None), "unidentified");
        let role = Query { role: Some("r".repeat(129)), ..Query::new([1; 16]) };
        assert!(role.encode().is_err());
    });
}

/// The index follows each accepted head.
#[test]
fn the_local_index_follows_a_changed_endpoint() {
    let fixtures = fixtures_v2()["relationships"].clone();
    let cases = list(&fixtures["local_index"]);
    assert_eq!(cases.len(), 2);
    with_every_store(|open: &dyn Fn() -> Arc<dyn Store>| {
        // The second case starts from what the first one left.
        for case in cases {
            let heads = list(&case["accepted_heads"]);
            let records: Vec<Record> =
                heads.iter().map(|name| record(&fixtures, text(name))).collect();
            let kept = open().keep(&records, &terms(1, Scope::Any)).expect("kept");
            assert_eq!(kept, vec![true; heads.len()]);
            let store = open();
            for (label, expected) in case["references"].as_object().expect("references") {
                let ends = [("source", 1 | 4), ("destination", 2)];
                let mut found = Vec::new();
                for (name, ends) in ends {
                    let query = Query { ends, ..Query::new(destination(&fixtures, label)) };
                    for object in store.referring(&query, 99).expect("found") {
                        found.push((label_of(&fixtures, &object).to_owned(), name.to_owned()));
                    }
                }
                let mut expected: Vec<(String, String)> = list(expected)
                    .iter()
                    .map(|entry| (text(&entry[0]).to_owned(), text(&entry[1]).to_owned()))
                    .collect();
                found.sort();
                expected.sort();
                assert_eq!(found, expected, "{}: {label}", case["case"]);
            }
        }
    });
}

#[test]
fn every_offer_case() {
    let fixtures = relationship_fixtures();
    let offer = &fixtures["offer"];
    let cases = list(&offer["cases"]);
    assert_eq!(cases.len(), 9);
    let sender = public(&fixtures, "editor_public_hex");
    let policy = reader_policy(&fixtures);
    for case in cases {
        with_every_store(|open: &dyn Fn() -> Arc<dyn Store>| {
            let name = text(&case["case"]);
            // The node owns the object it serves, which is held first.
            let serves = case.get("serves").unwrap_or(&offer["serves"]);
            let (served, others) = list(&case["held_before"]).split_first().expect("held");
            let object = vec![named_revision(&fixtures, text(served))];
            let signer = object_signer(&fixtures, text(&serves[0]));
            Owner::create_object(signer, object, open()).expect("owner");
            for held in others {
                let held = [record(&fixtures, text(held))];
                assert_eq!(open().keep(&held, &terms(1, Scope::Any)), Ok(vec![true]));
            }
            let request = hex(&case["request"]["cbor_hex"]);
            let offered = |sender| Terms { sender, ..terms(2, Scope::NamesOwned) };
            let result = offers::answer(Some(&sender), &request, &policy, &*open(), offered);
            let result = result.expect("store").expect("answered");
            assert_eq!(result, hex(&case["result"]["cbor_hex"]), "{name}: result bytes");
            let store = open();
            let mut expected = BTreeMap::new();
            for held in list(&case["held_after"]) {
                let record = record(&fixtures, text(held));
                expected.insert(record.object().destination(), record.encode());
            }
            for binding in list(&fixtures["bindings"]) {
                let object: Destination = fixed(hex(&binding["destination_hex"]));
                let held = store.record(&object).expect("record");
                assert_eq!(held.as_ref(), expected.get(&object), "{name}: {}", binding["label"]);
            }
            let Some(lookup) = case.get("lookup_after") else { return };
            let request = hex(&lookup["request"]["cbor_hex"]);
            let result = answer(Some(&sender), &request, &policy, &*store, 9).expect("store");
            assert_eq!(result, Some(hex(&lookup["result"]["cbor_hex"])), "{name}: lookup");
        });
    }
}

fn key(seed: u8) -> SigningIdentity {
    SigningIdentity::from_private_bytes(&[seed; 64])
}

fn id(key: &SigningIdentity) -> Destination {
    ObjectIdentity::new(key.public()).destination()
}

fn relationship(source: Destination, destination: Destination) -> BTreeMap<u64, Value> {
    let kind = "urn:example:dependsOn".into();
    Relationship { source, kind, destination, source_role: None, destination_role: None }
        .into_body()
}

const X: Destination = [0xaa; 16];
const Y: Destination = [0xbb; 16];

/// A chain that moves its destination from `X` to `Y` and ends withdrawn.
fn chain(key: &SigningIdentity) -> [Revision; 4] {
    let first = Revision::sign(key, id(key), None, RELATIONSHIP, relationship([1; 16], X));
    let first = first.expect("genesis");
    let next = |head: &Revision, body| head.successor(key, body).expect("successor");
    let second = next(&first, relationship([2; 16], Y));
    let third = next(&second, relationship([3; 16], Y));
    let chain = [first, second, third];
    let withdrawn = Revision::withdrawal(key, &chain).expect("withdrawal");
    let [first, second, third] = chain;
    [first, second, third, withdrawn]
}

fn records(key: &SigningIdentity, chain: &[Revision]) -> Vec<Record> {
    chain.iter().map(|revision| record_of(key, revision, None)).collect()
}

#[test]
fn a_replica_follows_the_chain_and_a_withdrawal_ends_it() {
    let key = key(1);
    let chain = chain(&key);
    let [first, second, third, withdrawn] =
        <[Record; 4]>::try_from(records(&key, &chain)).expect("four");
    with_every_store(|open: &dyn Fn() -> Arc<dyn Store>| {
        let terms = terms(1, Scope::NamesHeld);
        let keep = |records: &[&Record]| {
            let records: Vec<Record> = records.iter().copied().cloned().collect();
            open().keep(&records, &terms).expect("store")
        };
        let naming = |object| open().referring(&Query::new(object), 9).expect("found");
        assert_eq!(keep(&[&first, &withdrawn]), [false, false], "they name nothing held here");
        let any = Terms { scope: Scope::Any, ..terms };
        assert_eq!(open().keep(std::slice::from_ref(&first), &any), Ok(vec![true]));
        assert_eq!(naming(X), [id(&key)]);
        assert_eq!(keep(&[&third]), [false], "a revision is missing in between");
        assert_eq!(keep(&[&first, &second, &third]), [true; 3], "in order it is not");
        assert_eq!((naming(X), naming(Y)), (vec![], vec![id(&key)]));
        assert_eq!(keep(&[&second]), [true], "the direct predecessor is surely older");
        assert_eq!(keep(&[&first]), [false], "nothing shows here that this one is");
        assert_eq!(open().record(&id(&key)), Ok(Some(third.encode())));

        assert_eq!(keep(&[&withdrawn, &first, &third]), [true; 3], "nothing comes back");
        assert_eq!(open().record(&id(&key)), Ok(Some(withdrawn.encode())));
        assert!(naming(Y).is_empty());
        let from = Provenance { sender: [1; 16], received: 5 };
        assert_eq!(open().provenance(&id(&key)), Ok(Some(from)));
        assert_eq!(open().forget(&id(&key)), Ok(true));
        assert_eq!(open().forget(&id(&key)), Ok(false));
        assert_eq!(open().record(&id(&key)), Ok(None));
    });
}

#[test]
fn replicas_are_bounded_and_a_withdrawal_still_fits() {
    let keys: Vec<SigningIdentity> = (1..=4).map(key).collect();
    let genesis: Vec<Record> =
        keys.iter().map(|key| record_of(key, &chain(key)[0], None)).collect();
    let cost = 512 + 64 + genesis[0].revision().bytes.len();
    with_every_store(|open: &dyn Fn() -> Arc<dyn Store>| {
        let limits = ReplicaLimits { per_sender: 2 * cost, total: 3 * cost };
        let by = |sender| Terms { limits, ..terms(sender, Scope::Any) };
        assert_eq!(open().keep(&genesis[..3], &by(1)), Ok(vec![true, true, false]));
        assert_eq!(open().keep(&genesis[2..], &by(2)), Ok(vec![true, false]), "the store is full");
        assert_eq!(open().keep(&genesis[..1], &by(1)), Ok(vec![true]), "a repeat needs no room");

        // The successor is larger, because it has a parent.
        let [_, second, _, withdrawn] = chain(&keys[0]);
        let next = [record_of(&keys[0], &second, None), record_of(&keys[0], &withdrawn, None)];
        assert_eq!(open().keep(&next[..1], &by(1)), Ok(vec![false]));
        let nothing = ReplicaLimits { per_sender: 0, total: 0 };
        let strict = Terms { limits: nothing, ..terms(3, Scope::Any) };
        assert_eq!(open().keep(&next[1..], &strict), Ok(vec![true]), "a withdrawal is heard");
        // The bytes of a replaced record are free again.
        assert_eq!(open().forget(&id(&keys[0])), Ok(true));
        assert_eq!(open().keep(&genesis[3..], &by(1)), Ok(vec![true]));
        for key in &keys[1..] {
            assert_eq!(open().forget(&id(key)), Ok(true));
        }
        assert_eq!(open().keep(&genesis[..3], &by(1)), Ok(vec![true, true, false]));
    });
}

#[test]
fn a_replica_keeps_the_latest_owner_statement() {
    let key_ = key(1);
    let [first, second, ..] = chain(&key_);
    let issue = |twin, issued| OwnerStatement::issue(&key_, &key(twin), issued);
    with_every_store(|open: &dyn Fn() -> Arc<dyn Store>| {
        let offer = |revision: &Revision, statement: Option<&OwnerStatement>| {
            let record = record_of(&key_, revision, statement);
            assert_eq!(open().keep(&[record], &terms(1, Scope::Any)), Ok(vec![true]));
            let held = open().record(&id(&key_)).expect("store").expect("held");
            Record::accept_any(&held).expect("valid").statement().cloned()
        };
        let (old, new) = (issue(8, 10), issue(8, 20));
        assert_eq!(offer(&first, None), None);
        assert_eq!(offer(&first, Some(&new)).as_ref(), Some(&new));
        assert_eq!(offer(&first, Some(&old)).as_ref(), Some(&new));
        assert_eq!(offer(&first, None).as_ref(), Some(&new));
        assert_eq!(offer(&second, None).as_ref(), Some(&new), "it is about the object");
        assert_eq!(offer(&second, Some(&issue(9, 20))), None, "two twins: unknown");
        assert_eq!(offer(&second, Some(&new)), None, "still");
        let settled = issue(9, 21);
        assert_eq!(offer(&second, Some(&settled)).as_ref(), Some(&settled));
    });
}

struct Everyone;

impl Policy for Everyone {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_withdraw(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
}

const PEER: PublicIdentity = PublicIdentity([7; 64]);

fn commit(owner: &mut Owner, body: Option<BTreeMap<u64, Value>>) {
    let (object, head, count) = (owner.object(), owner.head().id, owner.history().len() as u8);
    let request = match body {
        Some(body) => Request::propose([count; 16], object, head, body, 60),
        None => Request::withdraw([count; 16], object, head, 60),
    };
    let result = owner.handle(Some(&PEER), &object, &request.encode(), 0, &Everyone);
    let result = OpResult::decode(&result.expect("answered")).expect("result");
    assert_eq!(result.status, Status::Applied);
}

/// The node's own Relationships are found with those of others, and an offer
/// never changes them.
#[test]
fn owned_heads_are_in_the_index_and_offers_leave_them_alone() {
    let key_ = key(1);
    let chain = chain(&key_);
    with_every_store(|open: &dyn Fn() -> Arc<dyn Store>| {
        let naming = |object| open().referring(&Query::new(object), 9).expect("found");
        // A replica that arrived before the owner gives way to it.
        let any = terms(1, Scope::Any);
        let ahead = records(&key_, &chain[..2]);
        assert_eq!(open().keep(&ahead, &any), Ok(vec![true; 2]));
        assert_eq!(naming(Y), [id(&key_)]);
        let mut owner =
            Owner::create_object(key(1), vec![chain[0].clone()], open()).expect("owner");
        assert_eq!((naming(X), naming(Y)), (vec![id(&key_)], vec![]));
        assert_eq!(open().provenance(&id(&key_)), Ok(None));

        let offered = records(&key_, &chain);
        assert_eq!(open().keep(&offered, &any), Ok(vec![true, false, false, false]));
        assert_eq!(open().record(&id(&key_)), Ok(Some(owner.record().expect("record").encode())));
        assert_eq!(open().forget(&id(&key_)), Ok(false));

        commit(&mut owner, Some(relationship([2; 16], Y)));
        assert_eq!((naming(X), naming(Y)), (vec![], vec![id(&key_)]));
        assert_eq!(open().keep(&offered[..2], &any), Ok(vec![true; 2]), "both in its history");
        let statement = OwnerStatement::issue(&key_, &key(8), 1);
        owner.set_statement(Some(statement.clone())).expect("attached");
        let query = Query::new(Y).encode().expect("query");
        let result = answer(Some(&PEER), &query, &Everyone, &*open(), 9).expect("store");
        let page = check_result(&Query::new(Y), &result.expect("answered")).expect("page");
        assert_eq!(page.records[0].statement(), Some(&statement));

        let mut owner = Owner::open_object(key(1), open()).expect("open");
        commit(&mut owner, None);
        assert!(naming(Y).is_empty());
        let record = open().record(&id(&key_)).expect("store").expect("held");
        assert!(Record::accept_any(&record).expect("valid").revision().is_withdrawal());
    });
}

/// Earlier releases withdrew a Relationship with null. A database may still hold
/// such a withdrawal, of an owned object and of a replica.
#[cfg(feature = "sqlite")]
#[test]
fn a_stored_withdrawal_of_the_earlier_form() {
    let fixtures = relationship_fixtures();
    let invalid = list(&fixtures["invalid_revisions"]).iter();
    let earlier = |name| hex(&invalid.clone().find(|c| c["case"] == name).expect(name)["cbor_hex"]);
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("rdo.db");
    let open = || Arc::new(rdo_core::SqliteStore::open(&path).expect("store"));
    let owned = |label, name| {
        let genesis = vec![named_revision(&fixtures, name)];
        Owner::create_object(object_signer(&fixtures, label), genesis, open()).expect(name)
    };
    let withdrawn = owned("RolesByC", "roles_by_c").object();
    owned("Object", "object");
    let replica = record(&fixtures, "name_property");
    let any = terms(1, Scope::Any);
    assert_eq!(open().keep(std::slice::from_ref(&replica), &any), Ok(vec![true]));
    let bytes = earlier("withdrawal_of_relationship_with_null");
    let property = earlier("withdrawal_of_property_with_null");
    let database = rusqlite::Connection::open(&path).expect("database");
    let execute = |sql, values: &[&dyn rusqlite::ToSql]| {
        assert_eq!(database.execute(sql, values), Ok(1), "{sql}");
    };
    let head = rdo_core::identity::sha256(&bytes);
    execute(
        "INSERT INTO rdo_revisions(object, seq, bytes, revision_id) VALUES (?1, 1, ?2, ?3)",
        &[&withdrawn, &bytes, &head],
    );
    execute("UPDATE rdo_objects SET head = ?2 WHERE object = ?1", &[&withdrawn, &head]);
    execute("UPDATE rdo_replicas SET revision = ?1", &[&property]);
    database.execute("DELETE FROM rdo_references", []).expect("index");
    drop(database);

    // Its owner cannot open it. The other objects are not affected.
    let refused = Owner::open_object(object_signer(&fixtures, "RolesByC"), open());
    assert!(matches!(refused.err(), Some(rdo_core::RdoError::InvalidRevision(_))));
    Owner::open_object(object_signer(&fixtures, "Object"), open()).expect("another object");
    // The replica still keeps an older copy away.
    let object = replica.object().destination();
    assert_eq!(open().keep(&[replica], &any), Ok(vec![true]));
    let held = open().record(&object).expect("store").expect("held");
    assert!(held.windows(property.len()).any(|bytes| bytes == property));
    let served = destination(&fixtures, "Object");
    assert_eq!(open().referring(&Query::new(served), 9), Ok(vec![]));
}

/// A v1 object shares its key with others, so nobody could check its record.
#[cfg(feature = "binding-v1")]
#[test]
fn a_legacy_v1_object_is_not_listed() {
    let store = Arc::new(MemoryStore::default());
    let object = rdo_core::object_destination(&key(1).public(), &[1; 16]);
    let genesis = Revision::sign(&key(1), object, None, RELATIONSHIP, relationship(X, Y));
    Owner::create(key(1), vec![genesis.expect("genesis")], store.clone()).expect("owner");
    assert_eq!(store.referring(&Query::new(X), 9), Ok(vec![]));
    assert_eq!(store.record(&object), Ok(None));
}

#[cfg(feature = "sqlite")]
#[test]
fn an_upgraded_database_lists_an_object_once_its_owner_opens_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("rdo.db");
    let open = || Arc::new(rdo_core::SqliteStore::open(&path).expect("store"));
    let genesis = vec![chain(&key(1))[0].clone()];
    Owner::create_object(key(1), genesis, open()).expect("owner");
    rusqlite::Connection::open(&path)
        .expect("raw")
        .execute_batch(
            "DROP TABLE rdo_replicas; DROP TABLE rdo_references; DROP TABLE rdo_replica_usage;
             ALTER TABLE rdo_objects DROP COLUMN key; PRAGMA user_version = 2;",
        )
        .expect("downgrade");
    assert_eq!(open().referring(&Query::new(X), 9), Ok(vec![]));
    Owner::open_object(key(1), open()).expect("open");
    assert_eq!(open().referring(&Query::new(X), 9), Ok(vec![id(&key(1))]));
    Owner::open_object(key(1), open()).expect("open again");
}

const WITHHELD_BELOW: u8 = 8;

/// Reads only what was offered about an object it may read.
struct OfNamed(Destination);

impl Policy for OfNamed {
    fn may_read(&self, _who: &PublicIdentity, object: &Destination) -> bool {
        *object == self.0
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
    fn may_read_reference(
        &self,
        who: &PublicIdentity,
        record: &Destination,
        named: &Destination,
    ) -> bool {
        // Some of them are withheld all the same.
        self.may_read(who, named) && record[0] >= WITHHELD_BELOW
    }
}

fn numbered(number: u32) -> SigningIdentity {
    let mut private = [3; 64];
    private[32..36].copy_from_slice(&number.to_be_bytes());
    SigningIdentity::from_private_bytes(&private)
}

/// More matches than one index step or one result holds.
#[test]
fn pages_cover_every_match_once() {
    const COUNT: u32 = 400;
    let offered: Vec<Record> = (0..COUNT)
        .map(|number| {
            let key = numbered(number);
            let body = Property {
                source: X,
                kind: "urn:example:note".into(),
                value: PropertyValue::Literal { datatype: "x".into(), text: "n".repeat(500) },
            };
            let genesis = Revision::sign(&key, id(&key), None, PROPERTY, body.into_body());
            record_of(&key, &genesis.expect("genesis"), None)
        })
        .collect();
    let mut expected: Vec<Record> =
        offered.iter().filter(|r| r.object().destination()[0] >= WITHHELD_BELOW).cloned().collect();
    expected.sort_by_key(|record| record.object().destination());
    assert!(expected.len() < offered.len(), "some are withheld");
    let store = MemoryStore::default();
    store.keep(&offered, &terms(1, Scope::Any)).expect("kept");
    let ask = |policy: &dyn Policy, query: &Query, most| {
        let request = query.encode().expect("query");
        let result = answer(Some(&PEER), &request, policy, &store, most);
        let result = result.expect("store").expect("answered");
        assert!(result.len() <= rdo_core::owner::MAX_MESSAGE);
        check_result(query, &result).expect("page")
    };
    let mut query = Query { ends: references::PROPERTY_SOURCE, ..Query::new(X) };
    let (mut found, mut pages) = (Vec::new(), 0);
    loop {
        let page = ask(&OfNamed(X), &query, MAX_REFERENCES);
        assert_eq!(page.ignored, 0);
        found.extend(page.records);
        pages += 1;
        query.after = page.next;
        if query.after.is_none() {
            break;
        }
    }
    assert!(pages > 3, "each is over 700 bytes");
    assert!(found == expected, "every readable match, once and in order");
    // A page that holds the last readable match says so.
    let after = expected[expected.len() - 3].object().destination();
    let last = ask(&OfNamed(X), &Query { after: Some(after), ..Query::new(X) }, 2);
    assert_eq!((last.records.len(), last.next), (2, None));
    // The one readable match comes after more denied ones than an index step.
    let one = expected.last().expect("records").object().destination();
    let others = offered.iter().map(|record| record.object().destination());
    let denied = others.filter(|object| *object != one).collect();
    let found = ask(&Reader { editor: PublicIdentity([0; 64]), denied }, &Query::new(X), 1);
    assert_eq!((found.records.len(), found.next), (1, None));
    assert_eq!(found.records[0].object().destination(), one);
    let hidden = ask(&OfNamed(Y), &Query::new(X), 9);
    assert_eq!((hidden.records.len(), hidden.next), (0, None), "nothing tells them apart");
}

#[test]
fn a_requester_ignores_what_it_did_not_ask_for() {
    let encoded = |seed: u8, revision: usize| {
        let key = key(seed);
        record_of(&key, &chain(&key)[revision], None).encode()
    };
    let result = |records: Vec<Vec<u8>>, next: Value| {
        let records = records.into_iter().map(Value::Bytes).collect();
        cbor::encode(&Value::Array(vec![Value::Uint(1), Value::Array(records), next]))
    };
    let query = Query::new(X);
    let mut seeds = [1u8, 2, 3];
    seeds.sort_by_key(|seed| id(&key(*seed)));
    let [low, middle, high] = seeds;
    let mut forged = encoded(high, 0);
    *forged.last_mut().expect("bytes") ^= 1;
    let records =
        vec![encoded(middle, 0), encoded(low, 0), encoded(middle, 0), forged, encoded(high, 1)];
    let page = check_result(&query, &result(records, Value::Null)).expect("page");
    assert_eq!(page.records.len(), 1, "out of order, repeated, forged and naming Y only");
    assert_eq!((page.ignored, page.next), (4, None));
    let withdrawn = result(vec![encoded(low, 3)], Value::Null);
    assert_eq!(check_result(&query, &withdrawn).expect("page").ignored, 1);

    let next = |object: Destination| Value::Bytes(object.to_vec());
    let stuck = Query { after: Some(id(&key(low))), ..Query::new(X) };
    let same = result(vec![encoded(middle, 0)], next(id(&key(low))));
    assert!(check_result(&stuck, &same).is_err(), "it would never end");
    assert!(check_result(&query, &result(vec![], next([9; 16]))).is_err());
    assert!(check_result(&query, b"\xff").is_err());
}

#[test]
fn offers_from_unknown_senders_and_malformed_ones() {
    let store = MemoryStore::default();
    let policy = Reader { editor: PEER, denied: vec![] };
    let genesis = record_of(&key(1), &chain(&key(1))[0], None);
    let (count, request) = offers::encode_request(std::slice::from_ref(&genesis)).expect("offer");
    let send = |who: Option<&PublicIdentity>, request: &[u8]| {
        let terms = |sender| Terms { sender, ..terms(1, Scope::Any) };
        offers::answer(who, request, &policy, &store, terms).expect("store")
    };
    assert_eq!(send(None, &request), None);
    let refused = send(Some(&PublicIdentity([8; 64])), &request).expect("answered");
    assert_eq!(offers::check_result(count, &refused), Ok(vec![false]));
    assert_eq!(store.record(&id(&key(1))), Ok(None));
    let kept = send(Some(&PEER), &request).expect("answered");
    assert_eq!(offers::check_result(count, &kept), Ok(vec![true]));
    let from = store.provenance(&id(&key(1))).expect("store").expect("replica");
    assert_eq!(from.sender, PEER.hash());
    assert!(offers::check_result(2, &kept).is_err(), "one answer for two records");

    let of = |entries: Vec<Value>| {
        cbor::encode(&Value::Array(vec![Value::Uint(1), Value::Array(entries)]))
    };
    assert_eq!(send(Some(&PEER), &of(vec![])), None);
    assert_eq!(send(Some(&PEER), &of(vec![Value::Bytes(vec![]); 1025])), None);
    let garbage = send(Some(&PEER), &of(vec![Value::Bytes(vec![]); 1024])).expect("answered");
    assert_eq!(offers::check_result(1024, &garbage), Ok(vec![false; 1024]));
    assert!(offers::check_result(1, &of(vec![Value::Uint(2)])).is_err());
}

#[test]
fn an_offer_goes_to_the_old_and_the_new_ends() {
    let chain = chain(&key(1));
    let named = |length: usize| Vec::from_iter(recipients(&chain[..length]));
    assert_eq!(named(1), [[1; 16], X]);
    assert_eq!(named(2), [[1; 16], [2; 16], X, Y]);
    assert_eq!(named(3), [[2; 16], [3; 16], Y]);
    assert_eq!(named(4), [[1; 16], [2; 16], [3; 16], X, Y], "whoever may hold any of it");
}
