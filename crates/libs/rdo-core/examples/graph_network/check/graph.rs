//! Checks 10, 13 and 15: find the relationships of an object from its hash
//! alone, across owners; who made them; and what stays hidden.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use rdo_core::references::{
    Query, ANY_END, PROPERTY_SOURCE, PROPERTY_VALUE, RELATIONSHIP_DESTINATION, RELATIONSHIP_SOURCE,
};
use rdo_core::rns::records::open_node_link;
use rdo_core::{
    Destination, OwnerStatement, PropertyValue, Record, Relation, Request, Revision, Status,
};

use super::{batch, failures, Run};
use crate::call::{self, expires, random_id, timed};
use crate::manifest::{Id, Item, Kind, Persona, Role};
use crate::report::Report;
use crate::Res;

const NEIGHBOURS: usize = 20;

fn relationships(object: Id) -> Query {
    Query { ends: RELATIONSHIP_SOURCE | RELATIONSHIP_DESTINATION, ..Query::new(object.0) }
}

/// The rule of the profile, written again: one end must satisfy ends and role.
fn answers(head: &Revision, query: &Query) -> bool {
    let (kind, ends) = match head.relation() {
        None => return false,
        Some(Relation::Relationship(r)) => {
            let source = (RELATIONSHIP_SOURCE, r.source, r.source_role);
            let destination = (RELATIONSHIP_DESTINATION, r.destination, r.destination_role);
            (r.kind, vec![source, destination])
        }
        Some(Relation::Property(p)) => {
            let mut ends = vec![(PROPERTY_SOURCE, p.source, None)];
            if let PropertyValue::Reference(object) = p.value {
                ends.push((PROPERTY_VALUE, object, None));
            }
            (p.kind, ends)
        }
    };
    query.kind.as_ref().is_none_or(|wanted| *wanted == kind)
        && ends.iter().any(|(end, object, role)| {
            let role = query.role.is_none() || (query.role == *role);
            query.ends & end != 0 && *object == query.object && role
        })
}

/// What a node that holds everything has to return, by the heads this client
/// has read from the owners.
fn truth(run: &Run, query: &Query, hidden: &HashSet<Id>) -> BTreeSet<Id> {
    if hidden.contains(&Id(query.object)) {
        return BTreeSet::new();
    }
    let heads = run.all_known();
    let found = heads.iter().filter(|(id, head)| !hidden.contains(id) && answers(head, query));
    found.map(|(id, _)| *id).collect()
}

fn ids(records: &[Record]) -> BTreeSet<Id> {
    records.iter().map(|record| Id(record.object().destination())).collect()
}

fn private(run: &Run) -> HashSet<Id> {
    run.manifest.items.iter().filter(|item| item.private).map(|item| item.id).collect()
}

/// "60" if the sets are the same, else what is wrong.
fn compare(expected: &BTreeSet<Id>, found: &BTreeSet<Id>) -> String {
    let (missing, extra) = (expected - found, found - expected);
    if missing.is_empty() && extra.is_empty() {
        return found.len().to_string();
    }
    format!("{} missing, {} extra", missing.len(), extra.len())
}

/// Asks the node of `object` for all that names it: how many the truth has, and
/// how the answer compares.
pub async fn complete(run: &Run, object: Id) -> Res<(usize, String)> {
    let query = Query::new(object.0);
    let expected = truth(run, &query, &HashSet::new());
    let caller = run.caller(Persona::Editor);
    let session = caller.connect(object).await?;
    let found = session.lookup(query).await;
    session.close().await;
    Ok((expected.len(), compare(&expected, &ids(&found?))))
}

/// Of `objects`, the one that most relationships and properties name.
pub fn most_named(run: &Run, objects: &[Id]) -> Option<Id> {
    let names = |id: &&Id| truth(run, &Query::new(id.0), &HashSet::new()).len();
    objects.iter().max_by_key(names).copied()
}

pub async fn lookups(run: &Arc<Run>, report: &mut Report) {
    if let Err(error) = from_the_hub(run, report).await {
        report.line("10", "from one object to all that names it", "yes", error, false);
    }
    if let Err(error) = pair(run, report).await {
        report.line("10", "relationships between the same two objects", "yes", error, false);
    }
    everywhere(run, report).await;
    if let Err(error) = replica(run, report).await {
        report.line("10", "the same lookup at the replica", "yes", error, false);
    }
}

async fn from_the_hub(run: &Run, report: &mut Report) -> Res<()> {
    let nobody = HashSet::new();
    let hub = run.manifest.hub;
    // Nothing is cached here: the hash is all this caller has.
    let caller = run.fresh(Persona::Editor).await?;
    let all = async {
        let session = caller.connect(hub).await?;
        let found = session.lookup(Query::new(hub.0)).await;
        session.close().await;
        found
    };
    let (found, time) = timed(all).await;
    let found = found?;
    let expected = truth(run, &Query::new(hub.0), &nobody);
    let what = "all that names one object, from its hash alone";
    report.equal("10", what, expected.len(), compare(&expected, &ids(&found)));
    report.times("hash to all that names it", vec![time]);
    let owners: BTreeSet<_> =
        found.iter().filter_map(|record| Some(record.statement()?.twin().hash())).collect();
    report.equal("10", "proven owners of those records", 3, owners.len());

    let session = caller.connect(hub).await?;
    let ends = [1, 2, 4, 8, 3, 12, ANY_END];
    let kinds = [None, Some("urn:example:reportsTo"), Some("urn:example:contact")];
    let roles = [None, Some("manager"), Some("part"), Some("peer"), Some("nobody")];
    let (mut asked, mut right, mut returned) = (0, 0, 0);
    for ends in ends {
        for (kind, role) in kinds.iter().flat_map(|kind| roles.map(|role| (kind, role))) {
            let own = |text: &str| text.to_owned();
            let (kind, role) = (kind.map(own), role.map(own));
            let query = Query { ends, kind, role, ..Query::new(hub.0) };
            let (expected, found) = (truth(run, &query, &nobody), session.lookup(query).await?);
            asked += 1;
            returned += found.len();
            right += usize::from(expected == ids(&found));
        }
    }
    report.equal("10", "filters by end, type and role", asked, right);
    report.note(format!("filtered lookups returned {returned} records in all"));

    let (mut there, mut others) = (0, BTreeSet::new());
    for record in &found {
        if let Some((source, Some(destination))) = record.revision().relation().map(|r| r.ends()) {
            others.extend([Id(source), Id(destination)].into_iter().filter(|id| *id != hub));
        }
    }
    let others: Vec<Id> = others.into_iter().take(NEIGHBOURS).collect();
    for id in &others {
        there += usize::from(caller.read(*id).await.is_ok());
    }
    report.equal("10", "from there on to the objects at the other ends", others.len(), there);
    session.close().await;
    Ok(())
}

/// Several relationships join the same two objects.
async fn pair(run: &Run, report: &mut Report) -> Res<()> {
    let (x, y) = run.manifest.pair;
    let caller = run.caller(Persona::Editor);
    let mut seen = Vec::new();
    for (from, to) in [(x, y), (y, x)] {
        let session = caller.connect(from).await?;
        let found = session.lookup(relationships(from)).await;
        session.close().await;
        let mut found = found?;
        found.retain(|record| {
            let ends = record.revision().relation().map(|relation| relation.ends());
            ends.is_some_and(|(source, destination)| source == to.0 || destination == Some(to.0))
        });
        seen.push(found);
    }
    let expected: BTreeSet<Id> = {
        let made = run.manifest.of_kind(Kind::Relationship);
        made.filter(|item| item.names(x) && item.names(y)).map(|item| item.id).collect()
    };
    for (node, found) in ["the first", "the second"].iter().zip(&seen) {
        let what = format!("relationships between two objects, asked at {node}");
        report.equal("10", what, expected.len(), compare(&expected, &ids(found)));
    }
    let mut kinds = BTreeMap::<_, usize>::new();
    for record in &seen[0] {
        let Some(Relation::Relationship(r)) = record.revision().relation() else { continue };
        let owner = record.statement().map(|statement| name(run, statement));
        let ways = (r.kind.replace("urn:example:", ""), Id(r.source) == x);
        *kinds.entry((ways, r.source_role, r.destination_role, owner)).or_default() += 1;
    }
    for (((kind, forward), source, destination, owner), count) in kinds {
        let role = |role: Option<String>| role.unwrap_or_else(|| "-".into());
        report.note(format!(
            "between the pair: {count} x {kind} {} ({}, {}) owner {}",
            if forward { "first to second" } else { "second to first" },
            role(source),
            role(destination),
            owner.unwrap_or_else(|| "unknown".into()),
        ));
    }
    Ok(())
}

fn name(run: &Run, statement: &OwnerStatement) -> String {
    let mut members = run.manifest.members.iter();
    let member = members.find(|member| member.keys[0].0 == statement.twin());
    member.map_or_else(|| "nobody we know".into(), |member| member.name.clone())
}

/// Every item, each asked on its own Link at its own node.
async fn everywhere(run: &Arc<Run>, report: &mut Report) {
    let caller = run.caller(Persona::Editor);
    let results = run
        .each(&run.manifest.items, |item| {
            let (caller, run) = (caller.clone(), run.clone());
            async move {
                let query = Query::new(item.id.0);
                let expected = truth(&run, &query, &HashSet::new());
                let session = caller.connect(item.id).await?;
                let (found, time) = timed(session.lookup(query)).await;
                session.close().await;
                let found = ids(&found?);
                if found != expected {
                    return Err(compare(&expected, &found).into());
                }
                Ok((found.len(), time))
            }
        })
        .await;
    let right: Vec<_> = results.iter().filter_map(|(_, result)| result.as_ref().ok()).collect();
    let what = "the same for every item, each at its own node";
    report.equal("10", what, results.len(), right.len());
    let total: usize = right.iter().map(|(count, _)| count).sum();
    report.note(format!("those {} lookups returned {total} records", right.len()));
    report.times("lookup", right.iter().map(|(_, time)| *time).collect());
    report.details("lookup", &failures(&results));
}

async fn replica(run: &Run, report: &mut Report) -> Res<()> {
    let caller = run.caller(Persona::Editor);
    let node = run.manifest.only(Role::Replica)?.address();
    let link = open_node_link(&caller.transport, &caller.me, &node, caller.timeout).await?;
    let query = Query::new(run.manifest.hub.0);
    let expected = truth(run, &query, &HashSet::new());
    let found = call::lookup(&caller, &link, query).await?;
    let what = "the same object asked about at the replica";
    report.equal("10", what, expected.len(), compare(&expected, &ids(&found)));
    Ok(())
}

/// Who owns what the hub's node returned.
pub async fn statements(run: &Arc<Run>, report: &mut Report) {
    if let Err(error) = owners(run, report).await {
        report.line("13", "owner statements", "yes", error, false);
    }
}

async fn owners(run: &Run, report: &mut Report) -> Res<()> {
    let hub = run.manifest.hub;
    let caller = run.caller(Persona::Editor);
    let session = caller.connect(hub).await?;
    let found = session.lookup(Query::new(hub.0)).await;
    session.close().await;
    let found = found?;
    let (copies, _) = batch::from_replica(run, Persona::Editor, [hub].into_iter()).await?;
    let Some(rdo_core::batch::Outcome::Record(own)) = copies.get(&hub) else {
        return Err("no record of the hub".into());
    };
    let item = |record: &Record| run.manifest.item(Id(record.object().destination()));
    let (mut proven, mut unknown, mut same, mut wrong) = (0, 0, 0, 0);
    for record in &found {
        let Some(item) = item(record) else { continue };
        let owner = record.statement().map(|statement| name(run, statement));
        match (&owner, item.stated) {
            (Some(owner), true) if *owner == item.owner => proven += 1,
            (None, false) => unknown += 1,
            _ => wrong += 1,
        }
        let of_hub = OwnerStatement::same_owner(own.statement(), record.statement());
        let expected = item.stated.then_some(Some(&item.owner[..]) == run.manifest.owner(hub));
        same += usize::from(of_hub == expected);
    }
    let named = found.iter().filter_map(item);
    let stated = named.filter(|item| item.stated).count();
    let expected = format!("{stated}, {}, 0", found.len() - stated);
    let what = "statements: right Twin proven, unknown, wrong";
    report.equal("13", what, expected, format!("{proven}, {unknown}, {wrong}"));
    report.equal("13", "same owner as the object: yes, no or unknown", found.len(), same);
    Ok(())
}

/// What a caller without rights learns.
pub async fn hidden(run: &Arc<Run>, report: &mut Report) {
    if let Err(error) = nothing_shown(run, report).await {
        report.line("15", "private objects stay hidden", "yes", error, false);
    }
}

async fn nothing_shown(run: &Run, report: &mut Report) -> Res<()> {
    let (hub, hidden) = (run.manifest.hub, private(run));
    let everything = Query::new(hub.0);
    let expected = truth(run, &everything, &hidden);
    let left_out = truth(run, &everything, &HashSet::new()).len() - expected.len();
    let reader = run.caller(Persona::Reader);
    let session = reader.connect(hub).await?;
    let found = session.lookup(everything.clone()).await?;
    let what = format!("lookup by a reader, {left_out} private records left out");
    report.equal("15", what, expected.len(), compare(&expected, &ids(&found)));
    // An address that nobody has, asked on the same Link.
    let unknown: Destination = random_id();
    let nothing = session.lookup(Query::new(unknown)).await?.len();
    session.close().await;

    let secret = named_and_private(run).ok_or("no private object is named by anything")?;
    let session = reader.connect(secret.id).await?;
    let found = session.lookup(Query::new(secret.id.0)).await?.len();
    let read = session.call(&Request::read(random_id(), secret.id.0, expires())).await?;
    session.close().await;
    let what = "records naming: a private object, an unknown address";
    report.equal("15", what, "0, 0", format!("{found}, {nothing}"));
    let denied = read.status == Status::NotAuthorized && read.version.is_none();
    let silent = denied && read.value.is_none();
    report.equal("15", "READ of it: NotAuthorized and nothing else", true, silent);

    let stranger = run.caller(Persona::Stranger);
    let session = stranger.connect(hub).await?;
    let found = session.lookup(everything).await;
    session.close().await;
    report.equal("15", "lookup by a stranger", 0, found?.len());
    Ok(())
}

fn named_and_private(run: &Run) -> Option<&Item> {
    let nobody = HashSet::new();
    let named = |item: &&Item| !truth(run, &Query::new(item.id.0), &nobody).is_empty();
    run.manifest.of_kind(Kind::Object).filter(|item| item.private).find(named)
}
