//! Checks 11, 12 and 14: relationships reach the nodes of both ends, leave them
//! when they are withdrawn, and strangers cannot plant any.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rand_core::OsRng;
use rdo_core::cbor::{self, Value};
use rdo_core::offers::{check_result, OFFER_PATH};
use rdo_core::references::Query;
use rdo_core::relation::RELATIONSHIP;
use rdo_core::{
    ObjectIdentity, Owner, OwnerStatement, Record, Relationship, Request, Revision,
    SigningIdentity, Status,
};
use rns_transport::identity::PrivateIdentity;

use super::change::{commit, relationship, retyped, twin};
use super::Run;
use crate::call::{exchange, expires, propose, random_id, Session};
use crate::control::Command;
use crate::keys::signer;
use crate::manifest::{Id, Item, Persona, Role};
use crate::report::Report;
use crate::Res;

const CHANGES: usize = 5;
const SPREAD: Duration = Duration::from_secs(30);

/// Both ends of a relationship.
pub fn ends(item: &Item) -> Res<[Id; 2]> {
    Ok([item.source.ok_or("no source")?, item.destination().ok_or("no destination")?])
}

/// Waits until the node of `object` returns `record` with the head that this
/// client knows or, once that is a withdrawal, no longer returns it.
pub async fn spread(run: &Run, object: Id, record: Id, limit: Duration) -> Res<Duration> {
    let started = Instant::now();
    let head = run.head(record).await?;
    let caller = run.patient(Persona::Editor);
    loop {
        let shown = async {
            let session = caller.connect(object).await?;
            let found = session.lookup(Query::new(object.0)).await;
            session.close().await;
            let found = found?;
            let shown = found.iter().find(|found| found.object().destination() == record.0);
            Ok::<_, crate::Error>(shown.map(|record| record.revision().id))
        };
        let shown = shown.await;
        let expected = (!head.is_withdrawal()).then_some(head.id);
        match shown {
            Ok(shown) if shown == expected => return Ok(started.elapsed()),
            _ if started.elapsed() < limit => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Ok(Some(_)) => return Err("still another revision".into()),
            Ok(None) => return Err("still missing".into()),
            Err(error) => return Err(error),
        }
    }
}

pub async fn published(run: &Arc<Run>, report: &mut Report) {
    // Every record goes to each object it names, except those of its owner.
    let foreign = |item: &Item| {
        let mut named: Vec<Id> = item.source.into_iter().chain(item.destination()).collect();
        named.dedup();
        named.retain(|id| run.manifest.owner(*id) != Some(&item.owner));
        named.len() as u64
    };
    let expected: u64 = run.manifest.items.iter().map(foreign).sum();
    let (mut kept, mut open, mut errors) = (0, 0, Vec::new());
    for twin in run.manifest.with_role(Role::Twin) {
        match run.control(twin, Command::Status, Duration::from_secs(20)).await {
            Ok(answer) => {
                let count = |key: &str| answer["status"][key].as_u64().unwrap_or(0);
                kept += count("offers_kept");
                open += count("offers_waiting") + count("offers_refused");
            }
            Err(error) => errors.push(format!("{}: {error}", twin.name)),
        }
    }
    let what = "offers to the nodes of both ends: kept, refused or waiting";
    report.equal("11", what, format!("{expected}, 0"), format!("{kept}, {open}"));
    report.details("offers", &errors);
}

/// A changed relationship is offered again to both.
pub async fn changed(run: &Arc<Run>, report: &mut Report) {
    let targets = run.take(CHANGES, None);
    let (mut times, mut errors) = (Vec::new(), Vec::new());
    for item in &targets {
        let changed = async {
            commit(run, item, |head| retyped(head, "urn:example:offered")).await?;
            let [source, destination] = ends(item)?;
            let (one, other) = tokio::join!(
                spread(run, source, item.id, SPREAD),
                spread(run, destination, item.id, SPREAD)
            );
            Ok::<_, crate::Error>(one?.max(other?))
        };
        match changed.await {
            Ok(time) => times.push(time),
            Err(error) => errors.push(format!("{}: {error}", item.id)),
        }
    }
    let what = "changed relationship shown by the nodes of both ends";
    report.equal("11", what, targets.len(), times.len());
    report.times("change to shown at both ends", times);
    report.details("offers", &errors);
}

/// Withdraws `item` as the editor. Returns its last record before that, from
/// the node of `end`, one of its ends.
pub async fn withdraw(run: &Run, item: &Item, end: Id) -> Res<Record> {
    let caller = run.caller(Persona::Editor);
    let session = caller.connect(end).await?;
    let old = held(&session, end, item.id).await;
    session.close().await;
    let old = old?;
    let head = run.head(item.id).await?;
    let session = caller.connect(item.id).await?;
    let request = Request::withdraw(random_id(), item.id.0, head.id, expires());
    let result = session.call(&request).await;
    session.close().await;
    let result = result?;
    if result.status != Status::Applied {
        return Err(format!("WITHDRAW answered {:?}", result.status).into());
    }
    let read = caller.read(item.id).await?;
    if !read.is_withdrawal() || read.parent != Some(head.id) {
        return Err("READ does not give the withdrawal of the old head".into());
    }
    run.saw(item.id, read);
    Ok(old)
}

/// The record of `wanted` as the node of `object` returns it.
async fn held(session: &Session<'_>, object: Id, wanted: Id) -> Res<Record> {
    let mut found = session.lookup(Query::new(object.0)).await?;
    found.retain(|record| record.object().destination() == wanted.0);
    found.pop().ok_or_else(|| "the node does not return the record".into())
}

/// Offers an old revision of a withdrawn relationship to the node of `object`.
/// True if the relationship stays gone.
pub async fn stays_gone(run: &Run, object: Id, old: &Record) -> Res<bool> {
    let caller = run.caller(Persona::Editor);
    let session = caller.connect(object).await?;
    session.offer(std::slice::from_ref(old)).await?;
    let found = session.lookup(Query::new(object.0)).await;
    session.close().await;
    let id = old.object().destination();
    Ok(found?.iter().all(|record| record.object().destination() != id))
}

pub async fn withdrawal(run: &Arc<Run>, report: &mut Report) {
    if let Err(error) = withdrawn(run, report).await {
        report.line("12", "withdrawal of a relationship", "yes", error, false);
    }
}

async fn withdrawn(run: &Run, report: &mut Report) -> Res<()> {
    // One that names an object of the Twin that a later check restarts.
    let item = run.take(1, Some(&twin(run, 0)?.name)).pop();
    let item = item.ok_or("no relationship left")?;
    let head = run.head(item.id).await?;
    let rival = run.caller(Persona::Rival);
    let session = rival.connect(item.id).await?;
    let request = Request::withdraw(random_id(), item.id.0, head.id, expires());
    let refused = session.call(&request).await;
    session.close().await;
    let what = "WITHDRAW by a caller that may only propose";
    report.equal("12", what, "NotAuthorized", format!("{:?}", refused?.status));

    let old = withdraw(run, &item, ends(&item)?[0]).await?;
    let what = "WITHDRAW by the editor; READ gives the signed withdrawal";
    report.equal("12", what, true, true);
    let [source, destination] = ends(&item)?;
    let (one, other) = tokio::join!(
        spread(run, source, item.id, SPREAD),
        spread(run, destination, item.id, SPREAD)
    );
    let gone = usize::from(one.is_ok()) + usize::from(other.is_ok());
    report.equal("12", "gone from the lookups at the nodes of both ends", 2, gone);
    let mut still = 0;
    for object in [source, destination] {
        still += usize::from(stays_gone(run, object, &old).await?);
    }
    report.equal("12", "still gone after the old revision was offered again", 2, still);

    let head = run.head(item.id).await?;
    let editor = run.caller(Persona::Editor);
    let session = editor.connect(item.id).await?;
    let request = propose(item.id, head.id, retyped(old.revision(), "urn:example:back")?);
    let result = session.call(&request).await;
    session.close().await;
    let what = "proposal on top of the withdrawal";
    report.equal("12", what, "Rejected", format!("{:?}", result?.status));
    run.remember_withdrawn(item, old);
    missed(run, report).await
}

/// A node that never heard of a relationship gets its withdrawal, then an old
/// copy. Only the objects that the withdrawal names tell it to keep that.
async fn missed(run: &Run, report: &mut Report) -> Res<()> {
    let key = PrivateIdentity::new_from_rand(OsRng);
    let mut chain = vec![planted(run, &signer(&key))?];
    let old = Owner::for_object(signer(&key), chain.clone())?.record()?;
    chain.push(Revision::withdrawal(&signer(&key), &chain)?);
    let withdrawn = Owner::for_object(signer(&key), chain)?.record()?;
    let hub = run.manifest.hub;
    let editor = run.caller(Persona::Editor);
    let session = editor.connect(hub).await?;
    let kept = session.offer(&[withdrawn]).await;
    session.close().await;
    let what = "withdrawal of a relationship that the node never had";
    report.equal("12", what, "kept", if kept? == [true] { "kept" } else { "NOT KEPT" });
    let what = "an old copy of it does not bring it back";
    report.equal("12", what, true, stays_gone(run, hub, &old).await?);
    Ok(())
}

/// `[1, key, revision]`, with a statement if given, whatever is wrong in it.
fn raw_record(key: &ObjectIdentity, revision: &Revision, statement: Option<Vec<u8>>) -> Vec<u8> {
    let mut items = vec![
        Value::Uint(1),
        Value::Bytes(key.key().0.to_vec()),
        Value::Bytes(revision.bytes.clone()),
    ];
    items.extend(statement.map(Value::Bytes));
    cbor::encode(&Value::Array(items))
}

/// Offers encoded records as they are.
async fn offer_raw(session: &Session<'_>, records: Vec<Vec<u8>>) -> Res<Vec<bool>> {
    let count = records.len();
    let records = Value::Array(records.into_iter().map(Value::Bytes).collect());
    let request = cbor::encode(&Value::Array(vec![Value::Uint(1), records]));
    let answer = exchange(session.caller(), session.link(), OFFER_PATH, request).await?;
    Ok(check_result(count, &answer)?)
}

/// A relationship that nobody asked for, between two objects of others.
fn planted(run: &Run, by: &SigningIdentity) -> Res<Revision> {
    let body = Relationship {
        source: run.manifest.hub.0,
        kind: "urn:example:claims".into(),
        destination: run.manifest.pair.1 .0,
        source_role: Some("claimed".into()),
        destination_role: None,
    };
    let id = ObjectIdentity::new(by.public()).destination();
    Ok(Revision::sign(by, id, None, RELATIONSHIP, body.into_body())?)
}

pub async fn strangers(run: &Arc<Run>, report: &mut Report) {
    if let Err(error) = plant(run, report).await {
        report.line("14", "offers by strangers", "yes", error, false);
    }
}

async fn plant(run: &Run, report: &mut Report) -> Res<()> {
    let hub = run.manifest.hub;
    let editor = run.caller(Persona::Editor);
    let session = editor.connect(hub).await?;
    let before = session.lookup(Query::new(hub.0)).await?;
    let relationship = |record: &&Record| relationship(record.revision()).is_ok();
    let target = before.iter().filter(relationship).find(|record| record.statement().is_none());
    let other = before.iter().find_map(Record::statement);
    let (target, other) =
        target.zip(other).ok_or("the hub needs records with and without a statement")?;

    let stranger = signer(&PrivateIdentity::new_from_rand(OsRng));
    let own = ObjectIdentity::new(stranger.public());
    let valid = planted(run, &stranger)?;
    // A next revision of someone else's relationship, signed with another key.
    let head = target.revision();
    let id = target.object().destination();
    let body = retyped(head, "urn:example:forged")?;
    let forged = Revision::sign(&stranger, id, Some(head.id), RELATIONSHIP, body)?;
    // Statements that prove nothing: of another object, and with the key of a
    // Twin that did not sign.
    let borrowed = Some(other.as_bytes().to_vec());
    let claimed = {
        let twin = twin(run, 0)?.keys[0].0;
        let statement = OwnerStatement::issue(&stranger, &stranger, 1);
        replace(statement.as_bytes(), &stranger.public().0, &twin.0)?
    };
    let forgeries = [
        ("next revision signed by another key", raw_record(target.object(), &forged, None)),
        ("the same under the other key", raw_record(&own, &forged, None)),
        ("statement of another object", raw_record(target.object(), head, borrowed)),
        ("statement in the name of a Twin", raw_record(&own, &valid, Some(claimed))),
    ];
    for (what, record) in forgeries {
        let refused_here = Record::accept_any(&record).is_err();
        let kept = offer_raw(&session, vec![record]).await?;
        let what = format!("forged: {what}");
        report.equal(
            "14",
            what,
            "refused",
            if refused_here && kept == [false] { "refused" } else { "KEPT" },
        );
    }
    let after = session.lookup(Query::new(hub.0)).await?;
    report.equal("14", "the lookup is the same as before", true, after == before);

    let genuine = Owner::for_object(stranger, vec![valid])?.record()?;
    let nobody = run.caller(Persona::Stranger);
    let as_nobody = nobody.connect(hub).await?;
    let kept = as_nobody.offer(std::slice::from_ref(&genuine)).await;
    as_nobody.close().await;
    let what = "valid relationship from a sender the policy does not take";
    report.equal("14", what, "not kept", if kept? == [false] { "not kept" } else { "KEPT" });
    let kept = session.offer(std::slice::from_ref(&genuine)).await?;
    let found = held(&session, hub, Id(genuine.object().destination())).await?;
    let unknown = found.statement().is_none();
    let what = "the same from a sender it takes: shown, owner unknown";
    report.equal("14", what, true, kept == [true] && unknown);
    run.saw(Id(genuine.object().destination()), genuine.into_revision());
    session.close().await;
    Ok(())
}

fn replace(bytes: &[u8], old: &[u8], new: &[u8]) -> Res<Vec<u8>> {
    let at = bytes.windows(old.len()).position(|part| part == old).ok_or("key not found")?;
    let mut bytes = bytes.to_vec();
    bytes[at..at + new.len()].copy_from_slice(new);
    Ok(bytes)
}
