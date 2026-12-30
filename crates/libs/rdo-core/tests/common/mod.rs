#![allow(dead_code)]

#[cfg(all(feature = "rns", feature = "binding-v1"))]
pub mod net;

use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;

use rdo_core::{
    Destination, MemoryStore, ObjectIdentity, OpResult, Owner, OwnerStore, Policy, PublicIdentity,
    Request, Revision, SigningIdentity, Status,
};
use serde_json::Value as Json;

pub fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("reserve port");
    listener.local_addr().expect("local addr").port()
}

pub fn fixtures() -> Json {
    serde_json::from_str(include_str!("../fixtures/owner-v1.json")).expect("fixture JSON")
}

pub fn hex(value: &Json) -> Vec<u8> {
    hex::decode(value.as_str().expect("hex string")).expect("valid hex")
}

pub fn fixed<const N: usize>(bytes: Vec<u8>) -> [u8; N] {
    bytes.try_into().expect("fixed-length fixture bytes")
}

pub fn owner(fixtures: &Json) -> SigningIdentity {
    SigningIdentity::from_private_bytes(&fixed(hex(&fixtures["fixture_identity_private_hex"])))
}

pub fn public(fixtures: &Json, key: &str) -> PublicIdentity {
    PublicIdentity(fixed(hex(&fixtures[key])))
}

/// Binding v2 vectors: one Identity per object.
pub fn fixtures_v2() -> Json {
    serde_json::from_str(include_str!("../fixtures/owner-v2.json")).expect("fixture JSON")
}

/// Roles, withdrawal, owner statements, lookup and offers.
pub fn relationship_fixtures() -> Json {
    let fixtures = include_str!("../fixtures/relationships-v2.json");
    serde_json::from_str(fixtures).expect("fixture JSON")
}

pub fn text(value: &Json) -> &str {
    value.as_str().expect("text")
}

pub fn list(value: &Json) -> &Vec<Json> {
    value.as_array().expect("array")
}

/// A named revision of any object in the fixtures.
pub fn named_revision(fixtures: &Json, name: &str) -> Revision {
    let case = &fixtures["revisions"][name];
    let key = object_signer(fixtures, text(&case["signer"])).public();
    ObjectIdentity::new(key).verify_revision(&hex(&case["cbor_hex"])).expect(name)
}

pub fn binding<'a>(fixtures: &'a Json, label: &str) -> &'a Json {
    let bindings = fixtures["bindings"].as_array().expect("bindings");
    bindings.iter().find(|binding| binding["label"] == label).expect("labelled binding")
}

/// The signing Identity of one v2 object.
pub fn object_signer(fixtures: &Json, label: &str) -> SigningIdentity {
    let private = hex(&binding(fixtures, label)["identity_private_hex"]);
    SigningIdentity::from_private_bytes(&fixed(private))
}

/// "Both principals may read. Only editor may propose or withdraw."
pub struct FixturePolicy {
    pub reader: PublicIdentity,
    pub editor: PublicIdentity,
}

impl Policy for FixturePolicy {
    fn may_read(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        *who == self.reader || *who == self.editor
    }
    fn may_propose(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        *who == self.editor
    }
    fn may_withdraw(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        *who == self.editor
    }
}

pub fn in_memory(_name: &str) -> Arc<dyn OwnerStore> {
    Arc::new(MemoryStore::default())
}

/// One database per name.
#[cfg(feature = "sqlite")]
pub fn in_sqlite(dir: &std::path::Path) -> impl Fn(&str) -> Arc<dyn OwnerStore> + '_ {
    |name| Arc::new(rdo_core::SqliteStore::open(dir.join(name)).expect("store"))
}

/// The Property chain up to and including `head`.
pub fn history(fixtures: &Json, owner: &PublicIdentity, head: &[u8]) -> Vec<Revision> {
    let mut chain = Vec::new();
    for name in ["property_genesis", "property_successor"] {
        let bytes = hex(&fixtures["revisions"][name]["cbor_hex"]);
        chain.push(Revision::verify(&bytes, owner).expect(name));
        if chain.last().expect("pushed").id.as_slice() == head {
            return chain;
        }
    }
    panic!("initial head is not in the fixture chain");
}

/// Runs every operation vector against the Property owner that `create` builds
/// from the named starting history in a store of its own. `open` loads that
/// owner again before a retry. Returns the number of cases.
pub fn check_operations(
    fixtures: &Json,
    key: &PublicIdentity,
    new_store: impl Fn(&str) -> Arc<dyn OwnerStore>,
    create: impl Fn(Vec<Revision>, Arc<dyn OwnerStore>) -> Owner,
    open: impl Fn(Arc<dyn OwnerStore>) -> Owner,
) -> usize {
    let now = fixtures["fixture_time"].as_u64().expect("fixture time");
    let policy = FixturePolicy {
        reader: public(fixtures, "reader_public_hex"),
        editor: public(fixtures, "editor_public_hex"),
    };
    let operations = fixtures["operations"].as_array().expect("operations");
    let find = |name: &str| operations.iter().find(|op| op["case"] == name).expect("case");
    let link: Destination = fixed(hex(&binding(fixtures, "Property")["destination_hex"]));
    for case in operations {
        let name = case["case"].as_str().expect("case name");
        let principal = public(
            fixtures,
            &format!("{}_public_hex", case["principal"].as_str().expect("principal")),
        );
        let mut start = hex(&case["initial_head_hex"]);
        if let Some(prior) = case["prior_request"].as_str() {
            start = hex(&find(prior)["initial_head_hex"]);
        }
        let store = new_store(name);
        let mut owner = create(history(fixtures, key, &start), store.clone());
        assert_eq!(owner.object(), link, "{name}: operations target the Property object");
        if let Some(prior) = case["prior_request"].as_str() {
            let request = hex(&find(prior)["request"]["cbor_hex"]);
            owner.handle(Some(&principal), &link, &request, now, &policy).expect("prior result");
            // Retries are answered from the store, not from this Owner.
            owner = open(store);
        }
        let commits_before = owner.history().len();
        let request = hex(&case["request"]["cbor_hex"]);
        assert_eq!(Request::decode(&request).expect(name).encode(), request, "{name}: request");
        let result = owner.handle(Some(&principal), &link, &request, now, &policy).expect(name);
        assert_eq!(result, hex(&case["result"]["cbor_hex"]), "{name}: result bytes");
        let expected_commits = case["new_commits"].as_u64().unwrap_or(0) as usize;
        assert_eq!(owner.history().len() - commits_before, expected_commits, "{name}: commits");
        assert_eq!(owner.head().id.to_vec(), head_after(case), "{name}: head");
    }
    operations.len()
}

/// The head after this case: the new revision, or the named initial head.
fn head_after(case: &Json) -> Vec<u8> {
    let result = OpResult::decode(&hex(&case["result"]["cbor_hex"])).expect("result");
    match (result.status, case["new_commits"].as_u64()) {
        (Status::Applied, Some(1)) => result.version.expect("new head").to_vec(),
        _ => hex(&case["initial_head_hex"]),
    }
}
