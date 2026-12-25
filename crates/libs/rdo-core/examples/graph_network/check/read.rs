//! Checks 1 to 3: resolve by hash alone, READ, and walk the graph.

use std::sync::Arc;
use std::time::Duration;

use rdo_core::{Destination, Revision};
use rns_transport::hash::AddressHash;
use tokio::sync::Mutex;

use super::{failures, Run};
use crate::call::{timed, Caller};
use crate::graph::content;
use crate::manifest::{Id, Item, Kind, Persona};
use crate::report::Report;
use crate::Res;

const WALKS: usize = 12;

/// Every object, relationship and property, from its RDO ID alone.
pub async fn resolve(run: &Arc<Run>, report: &mut Report) {
    let reader = run.caller(Persona::Reader);
    let gap = Duration::from_millis(run.load.pace.max(1));
    let mut pace = tokio::time::interval(gap);
    // Never catch up in a burst after slow answers.
    pace.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let pace = (run.load.pace > 0).then(|| Arc::new(Mutex::new(pace)));
    let results = run
        .each(&run.manifest.items, |item| {
            let (reader, pace) = (reader.clone(), pace.clone());
            async move {
                if let Some(pace) = pace {
                    pace.lock().await.tick().await;
                }
                let hash = AddressHash::new(item.id.0);
                let heard = reader.transport.cached_announce(&hash).await.is_some();
                let (found, time) = timed(reader.resolve(item.id)).await;
                found?;
                Ok((heard, time, reader.transport.hops_to(&hash).await))
            }
        })
        .await;
    let all = results.len();
    for kind in [Kind::Object, Kind::Relationship, Kind::Property] {
        let of_kind = || results.iter().filter(|(item, _)| item.kind == kind);
        let found = of_kind().filter(|(_, result)| result.is_ok()).count();
        report.equal("1", format!("{kind:?} resolved by hash alone"), of_kind().count(), found);
    }
    let found: Vec<_> = results.iter().filter_map(|(_, result)| result.as_ref().ok()).collect();
    let heard = found.iter().filter(|(heard, ..)| *heard).count();
    report.equal("1", "announced before it was asked for", 0, heard);
    let slow = found.iter().filter(|(_, time, _)| *time >= Duration::from_secs(2)).count();
    let hops = |pick: fn(std::vec::IntoIter<u8>) -> Option<u8>| {
        pick(found.iter().map(|(.., hops)| *hops).collect::<Vec<_>>().into_iter()).unwrap_or(0)
    };
    report.note(format!(
        "lookups: {all}, {slow} needed a second request, {} to {} hops",
        hops(Iterator::min),
        hops(Iterator::max)
    ));
    report.times("resolve", found.iter().map(|(_, time, _)| *time).collect());
    report.details("not resolved", &failures(&results));
}

/// Each on a Link of its own, against the manifest.
pub async fn read(run: &Arc<Run>, report: &mut Report) {
    let editor = run.caller(Persona::Editor);
    let reader = run.caller(Persona::Reader);
    let results = run
        .each(&run.manifest.items, |item| {
            let (reader, editor) = (reader.clone(), editor.clone());
            async move {
                // A Link needs a path on the same transport, not only the key.
                let who = if item.private { editor } else { reader };
                let object = who.resolve(item.id).await?;
                let (session, link) = timed(who.open(object)).await;
                let session = session?;
                let (revision, read) = timed(session.read()).await;
                session.close().await;
                let revision = revision?;
                matches_manifest(&item, &revision)?;
                Ok((revision, link, read))
            }
        })
        .await;
    let read: Vec<_> = results.iter().filter_map(|(_, result)| result.as_ref().ok()).collect();
    let what = "READ on its own Link: signature, type and content";
    report.equal("2", what, results.len(), read.len());
    report.times("open a Link and identify", read.iter().map(|(_, link, _)| *link).collect());
    report.times("READ", read.iter().map(|(.., read)| *read).collect());
    report.details("READ", &failures(&results));
    for (item, result) in results {
        if let Ok((revision, ..)) = result {
            run.saw(item.id, revision);
        }
    }
}

fn matches_manifest(item: &Item, revision: &Revision) -> Res<()> {
    let (type_iri, body) = content(item);
    if revision.parent.is_some()
        || revision.type_iri != type_iri
        || revision.body.as_ref() != Some(&body)
    {
        return Err("not the content in the manifest; was the network reset?".into());
    }
    Ok(())
}

/// From the RDO ID of a relationship to both ends, held by two other Twins,
/// and to the properties of the relationship.
pub async fn walk(run: &Arc<Run>, report: &mut Report) {
    let properties: Vec<&Item> = run.manifest.of_kind(Kind::Property).collect();
    let of = |id: Id| properties.iter().filter(move |p| p.source == Some(id) && !p.private);
    let starts: Vec<Item> = run
        .manifest
        .of_kind(Kind::Relationship)
        .filter(|item| {
            let owners = [item.source, item.destination()].map(|end| {
                let end = end.and_then(|id| run.manifest.item(id)).filter(|end| !end.private);
                end.map(|end| end.owner.as_str())
            });
            let foreign = |owner: Option<&str>| owner.is_some_and(|owner| owner != item.owner);
            !item.private && owners.into_iter().all(foreign) && of(item.id).next().is_some()
        })
        .take(WALKS)
        .cloned()
        .collect();
    let reader = run.caller(Persona::Reader);
    let (mut ends, mut attributes, mut times, mut errors) = (0, 0, Vec::new(), Vec::new());
    for start in &starts {
        let (walked, time) = timed(ends_of(&reader, start.id)).await;
        match walked {
            Ok(()) => {
                ends += 2;
                times.push(time);
            }
            Err(error) => errors.push(format!("{}: {error}", start.id)),
        }
        for property in of(start.id) {
            match reader.read(property.id).await {
                Ok(revision) if source(&revision) == Some(start.id.0) => attributes += 1,
                Ok(_) => errors.push(format!("{} is not about {}", property.id, start.id)),
                Err(error) => errors.push(format!("{}: {error}", property.id)),
            }
        }
    }
    let known: usize = starts.iter().map(|start| of(start.id).count()).sum();
    let what = "from a relationship to its ends, owned by other Twins";
    report.equal("3", what, starts.len() * 2, ends);
    report.equal("3", "properties of those relationships", known, attributes);
    report.times("walk: relationship and both ends", times);
    report.details("walk", &errors);
}

fn source(revision: &Revision) -> Option<Destination> {
    Some(revision.relation()?.ends().0)
}

async fn ends_of(reader: &Caller, relationship: Id) -> Res<()> {
    let revision = reader.read(relationship).await?;
    let (source, destination) = revision.relation().ok_or("names no objects")?.ends();
    reader.read(Id(source)).await?;
    reader.read(Id(destination.ok_or("has no destination")?)).await?;
    Ok(())
}
