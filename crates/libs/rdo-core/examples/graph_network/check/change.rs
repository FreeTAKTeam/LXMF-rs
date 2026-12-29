//! Checks 5 to 7: who may change a relationship, races, and an endpoint that
//! gets a new RDO ID.

use std::sync::Arc;
use std::time::Duration;

use rdo_core::{Relation, Relationship, Revision, Status};

use super::Run;
use crate::call::{propose, timed, Body};
use crate::control::Command;
use crate::manifest::{Item, Kind, Persona, Role};
use crate::report::Report;
use crate::Res;

const CHANGES: usize = 10;
const RACES: usize = 5;
const CONTROL: Duration = Duration::from_secs(90);

/// The relationship that `head` states.
pub fn relationship(head: &Revision) -> Res<Relationship> {
    match head.relation() {
        Some(Relation::Relationship(relationship)) => Ok(relationship),
        _ => Err("not a relationship".into()),
    }
}

/// The same relationship, with another type.
pub fn retyped(head: &Revision, kind: &str) -> Res<Body> {
    Ok(Relationship { kind: kind.to_owned(), ..relationship(head)? }.into_body())
}

/// Commits `body` over the head this client knows and remembers the result.
pub async fn commit(
    run: &Run,
    item: &Item,
    body: impl FnOnce(&Revision) -> Res<Body>,
) -> Res<Duration> {
    let editor = run.caller(Persona::Editor);
    let head = run.head(item.id).await?;
    let session = editor.connect(item.id).await?;
    let request = propose(item.id, head.id, body(&head)?);
    let (result, time) = timed(session.call(&request)).await;
    session.close().await;
    let result = result?;
    if result.status != Status::Applied {
        return Err(format!("{:?}", result.status).into());
    }
    let read = run.caller(Persona::Reader).read(item.id).await?;
    if Some(read.id) != result.version || read.parent != Some(head.id) {
        return Err("READ does not give the one revision after the old head".into());
    }
    run.saw(item.id, read);
    Ok(time)
}

pub async fn permissions(run: &Arc<Run>, report: &mut Report) {
    let targets = run.take(CHANGES, None);
    let (mut times, mut errors) = (Vec::new(), Vec::new());
    for item in &targets {
        match commit(run, item, |head| retyped(head, "urn:example:changed")).await {
            Ok(time) => times.push(time),
            Err(error) => errors.push(format!("{}: {error}", item.id)),
        }
    }
    let what = "relationship changed by a permitted caller at its owner";
    report.equal("5", what, targets.len(), times.len());
    report.times("PROPOSE, with a durable commit", times);
    report.details("change", &errors);

    let Some(item) = targets.first() else { return };
    // The Twin that owns one of the ends asks under its own identity.
    let end = item.source.and_then(|id| run.manifest.owner(id)).unwrap_or_default();
    let answer = match run.manifest.member(end) {
        Ok(member) => run.control(member, Command::ProposeTo(item.id), CONTROL).await,
        Err(error) => Err(error),
    };
    let observed = answer.map_or_else(|error| error.to_string(), |status| text(&status));
    let what = format!("{end}, owner of an end, proposes to {}", item.owner);
    report.equal("5", what, "NotAuthorized", observed);

    let head = run.known(item.id);
    let stale = async {
        let head = head.as_ref().ok_or("never read")?;
        let editor = run.caller(Persona::Editor);
        let session = editor.connect(item.id).await?;
        let old = head.parent.ok_or("no older revision")?;
        let request = propose(item.id, old, retyped(head, "urn:example:late")?);
        let result = session.call(&request).await;
        session.close().await;
        let result = result?;
        let current = result.version == Some(head.id);
        Ok(format!("{:?}{}", result.status, if current { " + current head" } else { "" }))
    };
    let observed = stale.await.unwrap_or_else(|error: crate::Error| error.to_string());
    report.equal("5", "proposal against an old version", "Stale + current head", observed);

    let now = run.caller(Persona::Reader).read(item.id).await.map(|read| read.id);
    let kept = now.is_ok_and(|now| Some(now) == head.map(|head| head.id));
    report.equal("5", "head unchanged after both refusals", true, kept);
}

fn text(value: &serde_json::Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

/// Two callers propose over the same head at the same moment.
pub async fn race(run: &Arc<Run>, report: &mut Report) {
    let targets = run.take(RACES, None);
    let (mut right, mut errors) = (0, Vec::new());
    for item in &targets {
        match one_race(run, item).await {
            Ok(()) => right += 1,
            Err(error) => errors.push(format!("{}: {error}", item.id)),
        }
    }
    let what = "two proposals race: one Applied, one Stale, one revision";
    report.equal("6", what, targets.len(), right);
    report.details("race", &errors);
}

async fn one_race(run: &Run, item: &Item) -> Res<()> {
    let head = run.head(item.id).await?;
    let (editor, rival) = (run.caller(Persona::Editor), run.caller(Persona::Rival));
    let (first, second) = (editor.connect(item.id).await?, rival.connect(item.id).await?);
    let one = propose(item.id, head.id, retyped(&head, "urn:example:first")?);
    let other = propose(item.id, head.id, retyped(&head, "urn:example:second")?);
    let (one, other) = tokio::join!(first.call(&one), second.call(&other));
    first.close().await;
    second.close().await;
    let (one, other) = (one?, other?);
    let won = match (one.status, other.status) {
        (Status::Applied, Status::Stale) => one.version,
        (Status::Stale, Status::Applied) => other.version,
        both => return Err(format!("{both:?}").into()),
    };
    let read = run.caller(Persona::Reader).read(item.id).await?;
    if Some(read.id) != won || read.parent != Some(head.id) {
        return Err("the head is not the winner's revision".into());
    }
    run.saw(item.id, read);
    Ok(())
}

/// The destination of a relationship is replaced by another object, as after
/// that object received a new key.
pub async fn endpoint(run: &Arc<Run>, report: &mut Report) {
    let what = "destination gets a new ID, the relationship keeps its own";
    let moved = async {
        let item = run.take(1, None).pop().ok_or("no relationship left")?;
        let old = item.destination().ok_or("no destination")?;
        let new = run
            .manifest
            .of_kind(Kind::Object)
            .find(|object| object.id != old && run.manifest.owner(old) == Some(&object.owner))
            .ok_or("no other object")?
            .id;
        commit(run, &item, |head| {
            Ok(Relationship { destination: new.0, ..relationship(head)? }.into_body())
        })
        .await?;
        let read = run.caller(Persona::Reader).read(item.id).await?;
        Ok(read.object == item.id.0 && relationship(&read)?.destination == new.0)
    };
    let observed =
        moved.await.map_or_else(|e: crate::Error| e.to_string(), |same| same.to_string());
    report.equal("7", what, true, observed);
}

/// A Twin of the network by name, for the outage checks.
pub fn twin(run: &Run, index: usize) -> Res<crate::manifest::Member> {
    let twin = run.manifest.with_role(Role::Twin).nth(index).ok_or("not enough Twins")?;
    Ok(twin.clone())
}
