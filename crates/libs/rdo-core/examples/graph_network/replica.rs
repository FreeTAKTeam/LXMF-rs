//! The replica node: fetches the records of every object from the Twins, keeps
//! them in SQLite and serves them, and lookups over them, under its own
//! `rdo.records` address. It has no object keys.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rdo_core::batch::Outcome;
use rdo_core::rns::records::{FetchLimits, RecordFetch, RecordService};
use rdo_core::rns::references::ReferenceService;
use rdo_core::rns::system_clock;
use rdo_core::store::{ReplicaLimits, Scope, Terms};
use rdo_core::{RecordStore, SqliteStore};
use serde_json::json;

use crate::call::Caller;
use crate::control;
use crate::manifest::{Id, Member, Role};
use crate::serve::{client, common, Context};
use crate::Res;

const RETRY: Duration = Duration::from_secs(2);

pub async fn run(context: Arc<Context>, ready: impl Fn(String)) -> Res<()> {
    let store = Arc::new(SqliteStore::open(context.database())?);
    let (transport, policy) = (&context.transport, &context.policy);
    let records =
        RecordService::for_node(transport.clone(), &context.address, store.clone(), policy.clone());
    let records = records.await;
    let references = ReferenceService::for_node(
        transport.clone(),
        &context.address,
        store.clone(),
        policy.clone(),
        system_clock,
    );
    let references = references.await;
    tokio::spawn(async move { records.run().await });
    tokio::spawn(async move { references.run().await });
    let held = Arc::new(AtomicUsize::new(0));
    let (loading, count) = (context.clone(), held.clone());
    tokio::spawn(async move { load(&loading, &store, &count).await });
    ready("fetches its copies".into());

    let expected = context.manifest.items.len();
    let act = |command| {
        let (context, held) = (context.clone(), held.load(Ordering::Relaxed));
        async move {
            common(&context, command, json!({ "ready": held == expected, "held": held })).await
        }
    };
    control::serve(transport.clone(), client(&context.manifest)?, act).await
}

/// Fetches from every Twin, trying again until each has answered in full.
async fn load(context: &Context, store: &SqliteStore, held: &AtomicUsize) {
    let caller = Caller::new(context.transport.clone(), context.keys.node[0].clone());
    for twin in context.manifest.with_role(Role::Twin) {
        let mut fetch = RecordFetch::new(twin.items.iter().map(|id| id.0));
        while let Err(error) = fetch_from(&caller, twin, &mut fetch, store, held).await {
            log::warn!("copies from {}: {error}", twin.name);
            tokio::time::sleep(RETRY).await;
        }
    }
}

/// A Twin answers for all its objects on the Link of any of them.
async fn fetch_from(
    caller: &Caller,
    twin: &Member,
    fetch: &mut RecordFetch,
    store: &SqliteStore,
    held: &AtomicUsize,
) -> Res<()> {
    let session = caller.connect(twin.items[0]).await?;
    let limits = FetchLimits { timeout: caller.timeout, ..FetchLimits::default() };
    let result = async {
        while let Some(batch) = fetch.next(&caller.transport, session.link(), &limits).await? {
            let mut records = Vec::new();
            for (object, outcome) in batch {
                match outcome {
                    Outcome::Record(record) => records.push(*record),
                    other => log::error!("copy of {}: {other:?}", Id(object)),
                }
            }
            // The application chose these records itself, so all are in scope.
            let terms = Terms {
                sender: twin.keys[0].0.hash(),
                now: system_clock(),
                scope: Scope::Any,
                limits: ReplicaLimits::default(),
            };
            let kept = store.keep(&records, &terms)?.into_iter().filter(|kept| *kept).count();
            held.fetch_add(kept, Ordering::Relaxed);
        }
        Ok(())
    }
    .await;
    session.close().await;
    result
}
