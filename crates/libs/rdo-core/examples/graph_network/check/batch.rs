//! Check 4: many records over one Link, from the replica and from an owner.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use rdo_core::batch::Outcome;
use rdo_core::rns::records::{open_node_link, FetchLimits, RecordFetch};
use rns_transport::destination::link::Link;
use tokio::sync::Mutex;

use super::Run;
use crate::call::{timed, Caller};
use crate::manifest::{Id, Persona, Role};
use crate::report::Report;
use crate::Res;

/// What a batch read of many objects gave for each.
pub async fn fetch(
    caller: &Caller,
    link: &Arc<Mutex<Link>>,
    ids: impl Iterator<Item = Id>,
) -> Res<HashMap<Id, Outcome>> {
    let limits = FetchLimits { timeout: caller.timeout, ..FetchLimits::default() };
    let (mut fetch, mut all) = (RecordFetch::new(ids.map(|id| id.0)), HashMap::new());
    while let Some(batch) = fetch.next(&caller.transport, link, &limits).await? {
        all.extend(batch.into_iter().map(|(object, outcome)| (Id(object), outcome)));
    }
    Ok(all)
}

/// Reads `ids` from the replica as `persona`.
pub async fn from_replica(
    run: &Run,
    persona: Persona,
    ids: impl Iterator<Item = Id>,
) -> Res<(HashMap<Id, Outcome>, Duration)> {
    let caller = run.caller(persona);
    let replica = run.manifest.only(Role::Replica)?.address();
    let link = open_node_link(&caller.transport, &caller.me, &replica, caller.timeout).await?;
    let (all, time) = timed(fetch(&caller, &link, ids)).await;
    if let Err(error) = caller.transport.teardown_link(&link).await {
        log::debug!("closing the replica link: {error:?}");
    }
    Ok((all?, time))
}

/// How many are the current head, and how many are null.
pub fn count(run: &Run, all: &HashMap<Id, Outcome>) -> (HashSet<Id>, HashSet<Id>) {
    let (mut current, mut null) = (HashSet::new(), HashSet::new());
    for (id, outcome) in all {
        match outcome {
            Outcome::Record(record) => {
                if run.known(*id).is_none_or(|head| head.id == record.revision().id) {
                    current.insert(*id);
                }
            }
            Outcome::NotSupplied => {
                null.insert(*id);
            }
            Outcome::Invalid(error) => log::error!("record of {id}: {error}"),
        }
    }
    (current, null)
}

pub async fn replica(run: &Arc<Run>, report: &mut Report) {
    let items = &run.manifest.items;
    let private: HashSet<Id> = items.iter().filter(|item| item.private).map(|i| i.id).collect();
    for (persona, hidden) in [(Persona::Editor, HashSet::new()), (Persona::Reader, private)] {
        let what = format!("replica to {persona:?}: records, nulls (all kinds and owners)");
        let expected = format!("{}, {}", items.len() - hidden.len(), hidden.len());
        match from_replica(run, persona, items.iter().map(|item| item.id)).await {
            Ok((all, time)) => {
                let (current, null) = count(run, &all);
                let right = null == hidden && current.len() + null.len() == items.len();
                let observed = format!("{}, {}", current.len(), null.len());
                report.line("4", what, expected, observed, right);
                if persona == Persona::Editor {
                    report.times("all records from the replica", vec![time]);
                }
            }
            Err(error) => report.line("4", what, expected, error, false),
        }
    }
}

/// A Twin answers for its own objects and says null for everyone else's.
pub async fn owner(run: &Arc<Run>, report: &mut Report) {
    let caller = run.caller(Persona::Editor);
    let items = &run.manifest.items;
    for twin in run.manifest.with_role(Role::Twin).take(1) {
        let own: HashSet<Id> = twin.items.iter().copied().collect();
        let what = format!("{} asked for everything: own records, nulls", twin.name);
        let expected = format!("{}, {}", own.len(), items.len() - own.len());
        let asked = async {
            let session = caller.connect(twin.items[0]).await?;
            let all = fetch(&caller, session.link(), items.iter().map(|item| item.id)).await;
            session.close().await;
            all
        };
        match asked.await {
            Ok(all) => {
                let (current, null) = count(run, &all);
                let right = current == own && null.len() + own.len() == items.len();
                let observed = format!("{}, {}", current.len(), null.len());
                report.line("4", what, expected, observed, right);
            }
            Err(error) => report.line("4", what, expected, error, false),
        }
    }
}
