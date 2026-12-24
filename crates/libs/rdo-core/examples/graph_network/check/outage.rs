//! Checks 8 and 9: an owner killed between a commit and its answer, and a Twin
//! that is down, with what 11 and 12 say about a node that was away.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rdo_core::batch::Outcome;
use rdo_core::{OpResult, Request};
use tokio::task::JoinSet;

use super::change::{commit, retyped, twin};
use super::offers::{ends, spread, stays_gone, withdraw};
use super::{batch, graph, yes_or, Run};
use crate::call::{expires, propose, random_id, Caller};
use crate::control::Command;
use crate::manifest::{Id, Item, Kind, Persona};
use crate::report::Report;
use crate::Res;

/// For a request whose answer is lost.
const LOST: Duration = Duration::from_secs(8);
const CONTROL: Duration = Duration::from_secs(20);
const DOWN: u64 = 40;
/// For the offers that waited for a node.
const CATCH_UP: Duration = Duration::from_secs(120);
const SPREAD: Duration = Duration::from_secs(40);
/// How long a restarted node may take to be found again by relays that still
/// know its old connection. They need 6 seconds per hop to give up on it, and
/// the client half a minute to try again. Behind a stock relay it needs a third
/// try, after 62 seconds.
const PATIENCE: Duration = Duration::from_secs(90);
/// The same after the relays have forgotten it too.
const RETURN: Duration = Duration::from_secs(120);
/// For every object of that node, asked for at once. Each has a path of its own.
const ALL_BACK: Duration = PATIENCE;

/// Repeats `request` on new Links until it is answered.
async fn retry(caller: &Caller, id: Id, request: &Request, limit: Duration) -> Res<OpResult> {
    let end = Instant::now() + limit;
    loop {
        let answer = async {
            let session = caller.connect(id).await?;
            let result = session.call(request).await;
            session.close().await;
            result
        };
        match answer.await {
            Err(error) if Instant::now() < end => {
                log::info!("still no answer: {error}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            done => return done,
        }
    }
}

/// Repeats `request` to an object whose owner was restarted. The relays may
/// keep sending it to the connection that is gone; then this says so, and
/// restarts them to go on with the other checks.
async fn after_restart(
    run: &Run,
    report: &mut Report,
    check: &'static str,
    owner: &str,
    (id, request): (Id, &Request),
) -> Res<OpResult> {
    let caller = run.patient(Persona::Editor);
    let started = Instant::now();
    let first = retry(&caller, id, request, PATIENCE).await;
    let observed = match &first {
        Ok(_) => format!("{:.1} s", started.elapsed().as_secs_f64()),
        Err(_) => "no answer".into(),
    };
    let what = format!("{owner} restarted: its object found again");
    let expected = format!("within {} s", PATIENCE.as_secs());
    report.line(check, what, expected, observed, first.is_ok());
    if first.is_ok() {
        all_back(run, report, check, owner).await;
        return first;
    }
    let restarted = run.restart_relays().await;
    let answer = retry(&caller, id, request, RETURN).await;
    report.note(format!(
        "check {check}: {restarted} relays restarted to forget the old connection of {owner}; its \
         object then answered: {}",
        yes_or(&answer)
    ));
    all_back(run, report, check, owner).await;
    answer
}

/// Reads everything that `owner` owns. Without this, a later check would be the
/// first to use one of the old paths, and fail for that alone.
async fn all_back(run: &Run, report: &mut Report, check: &'static str, owner: &str) {
    let started = Instant::now();
    let mut reads = JoinSet::new();
    for item in run.manifest.items.iter().filter(|item| item.owner == owner) {
        let (caller, id) = (run.patient(Persona::Editor), item.id);
        reads.spawn(async move {
            let request = Request::read(random_id(), id.0, expires());
            retry(&caller, id, &request, ALL_BACK).await.is_ok().then(|| started.elapsed())
        });
    }
    let all = reads.len();
    let back: Vec<_> = reads.join_all().await.into_iter().flatten().collect();
    report.equal(check, format!("all objects of {owner} found again"), all, back.len());
    report.times("object of a restarted Twin found again", back);
}

pub async fn lost_answer(run: &Arc<Run>, report: &mut Report) {
    if let Err(error) = lose_answer(run, report).await {
        report.line("8", "owner killed after a commit, answer lost", "yes", error, false);
    }
}

async fn lose_answer(run: &Run, report: &mut Report) -> Res<()> {
    let owner = twin(run, 0)?;
    let item = run.take(1, Some(&owner.name)).pop().ok_or("no relationship left")?;
    let head = run.head(item.id).await?;
    let caller = run.impatient(Persona::Editor, LOST);
    let session = caller.connect(item.id).await?;
    run.control(&owner, Command::CrashAfterCommit(item.id), CONTROL).await?;
    let request = propose(item.id, head.id, retyped(&head, "urn:example:afterCrash")?);
    let lost = session.call(&request).await;
    session.close().await;
    let what = format!("{} killed after its commit: answer lost", owner.name);
    report.equal("8", what, true, lost.is_err());

    let again = after_restart(run, report, "8", &owner.name, (item.id, &request)).await?;
    report.equal("8", "same request after the restart", "Applied", format!("{:?}", again.status));
    let caller = run.patient(Persona::Editor);
    let read = caller.read(item.id).await?;
    let one = Some(read.id) == again.version && read.parent == Some(head.id);
    report.equal("8", "one revision only, the one in the answer", true, one);
    let other = Request { args: Some(retyped(&head, "urn:example:other")?), ..request.clone() };
    let conflict = retry(&caller, item.id, &other, RETURN).await?;
    let what = "other bytes under the same request ID";
    report.equal("8", what, "Rejected", format!("{:?}", conflict.status));
    let late = Request { id: random_id(), ..request };
    let late = retry(&caller, item.id, &late, RETURN).await?;
    let what = "same change under a new request ID";
    report.equal("8", what, "Stale", format!("{:?}", late.status));
    run.saw(item.id, read);
    Ok(())
}

pub async fn twin_down(run: &Arc<Run>, report: &mut Report) {
    if let Err(error) = down(run, report).await {
        report.line("9", "a Twin is down", "yes", error, false);
    }
}

async fn down(run: &Run, report: &mut Report) -> Res<()> {
    let gone = twin(run, 2)?;
    let own = |item: &&Item| item.owner == gone.name;
    let objects: Vec<Id> = run.manifest.items.iter().filter(own).map(|item| item.id).collect();
    let naming = |item: &&Item| {
        let end = item.source.and_then(|id| run.manifest.owner(id));
        item.owner != gone.name && end == Some(&gone.name) && !item.private
    };
    let about: Vec<Item> =
        run.manifest.of_kind(Kind::Relationship).filter(naming).cloned().collect();
    let about = &about[..about.len().min(5)];
    for item in about {
        run.head(item.id).await?;
    }
    // Relationships of another Twin that name an object of this one.
    let mut others = run.take(2, Some(&twin(run, 0)?.name)).into_iter();
    let (changed, ended) = others.next().zip(others.next()).ok_or("no relationship left")?;
    let away = |item: &Item| -> Res<[Id; 2]> {
        let [source, destination] = ends(item)?;
        let first = run.manifest.owner(source) == Some(&gone.name);
        Ok(if first { [source, destination] } else { [destination, source] })
    };

    run.control(&gone, Command::Down(DOWN), CONTROL).await?;
    let since = Instant::now();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let impatient = run.impatient(Persona::Reader, Duration::from_secs(4));
    let direct = impatient.read(objects[0]).await;
    report.equal(
        "9",
        format!("{} is down: READ at the owner fails", gone.name),
        true,
        direct.is_err(),
    );
    let (all, _) = batch::from_replica(run, Persona::Editor, objects.iter().copied()).await?;
    let valid = all.values().filter(|outcome| matches!(outcome, Outcome::Record(_))).count();
    let what = "its records from the replica, still valid";
    report.equal("9", what, objects.len(), valid);
    let mut read = 0;
    for item in about {
        let current = run.caller(Persona::Reader).read(item.id).await;
        read += usize::from(
            current.is_ok_and(|now| run.known(item.id).is_some_and(|h| h.id == now.id)),
        );
    }
    let what = "relationships of others that name its objects";
    report.equal("9", what, about.len(), read);
    // Both are offered now to the node that is up, and later to this one.
    commit(run, &changed, |head| retyped(head, "urn:example:whileDown")).await?;
    let last = withdraw(run, &ended, away(&ended)?[1]).await?;
    run.remember_withdrawn(ended.clone(), last);
    let mut shown = 0;
    for item in [&changed, &ended] {
        let there = spread(run, away(item)?[1], item.id, SPREAD).await;
        shown += usize::from(there.is_ok());
    }
    report.equal("11", "changed and withdrawn meanwhile: the other end's node", 2, shown);
    let still_down = since.elapsed() < Duration::from_secs(DOWN);
    report.equal("9", "all of that while it was down", true, still_down);

    tokio::time::sleep(Duration::from_secs(DOWN).saturating_sub(since.elapsed())).await;
    let request = Request::read(random_id(), objects[0].0, expires());
    let back = after_restart(run, report, "9", &gone.name, (objects[0], &request)).await?;
    report.equal("9", "READ at the owner again", "Applied", format!("{:?}", back.status));

    let started = Instant::now();
    for (check, item, what) in [
        ("11", &changed, "changed while it was down"),
        ("12", &ended, "withdrawn while it was down"),
    ] {
        let there = spread(run, away(item)?[0], item.id, CATCH_UP).await;
        let what = format!("{} learns what was {what}", gone.name);
        let observed = match &there {
            Ok(_) => format!("{:.1} s", started.elapsed().as_secs_f64()),
            Err(error) => error.to_string(),
        };
        report.line(check, what, "within 120 s", observed, there.is_ok());
    }
    let named = graph::most_named(run, &objects).ok_or("it owns nothing")?;
    let (expected, observed) = graph::complete(run, named).await?;
    let what = "all that names one of its objects, after its restart";
    report.equal("10", what, expected, observed);
    let withdrawn = run.withdrawn();
    let mut gone_for_good = 0;
    for (item, last) in &withdrawn {
        match stays_gone(run, away(item)?[0], last).await {
            Ok(true) => gone_for_good += 1,
            Ok(false) => report.note("an old revision brought a withdrawn one back".into()),
            Err(error) => report.note(format!("withdrawn one not looked up: {error}")),
        }
    }
    let what = "old revisions of withdrawn ones offered after the restart: gone";
    report.equal("12", what, withdrawn.len(), gone_for_good);
    Ok(())
}
