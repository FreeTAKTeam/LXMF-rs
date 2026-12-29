//! A Twin: owns a third of the graph, each object under its own key, with its
//! revisions and replay records in SQLite. It offers what it says about other
//! Twins' objects to them, and answers lookups with what they offered.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rdo_core::rns::offers::Outbox;
use rdo_core::rns::records::RecordService;
use rdo_core::rns::references::ReferenceService;
use rdo_core::rns::{object, system_clock, OwnerService};
use rdo_core::store::{
    Chain, Commit, OwnerStore, Replay, ReplayKey, SqliteStore, StoreError, StoreResult,
};
use rdo_core::{Destination, Owner, OwnerStatement, PublicIdentity, RdoError, Revision};
use rns_transport::identity::PrivateIdentity;
use serde_json::{json, Value};

use crate::call::Caller;
use crate::control::{self, Command};
use crate::manifest::{Id, Item};
use crate::serve::{client, common, Context};
use crate::{graph, keys, node, supervisor, Res};

/// Long enough for the client to see that its answer is not coming.
const DOWN_AFTER_CRASH: Duration = Duration::from_secs(3);
/// For each step of an offer: path, Link and answer. Any shorter and a stale
/// path is never replaced, see `Run::patient`.
const OFFER_TIMEOUT: Duration = Duration::from_secs(30);
/// Pause before offers that failed are tried again.
const OFFER_RETRY: Duration = Duration::from_secs(3);
/// When all owner statements were issued: any fixed time in the past.
const ISSUED: u64 = 1_766_000_000;

/// The database, and a way to lose the node between a commit and its answer.
struct CrashStore {
    inner: Arc<SqliteStore>,
    armed: Mutex<Option<Destination>>,
}

impl CrashStore {
    fn arm(&self, object: Option<Destination>) {
        *self.armed.lock().unwrap_or_else(PoisonError::into_inner) = object;
    }

    fn armed(&self, object: &Destination) -> bool {
        *self.armed.lock().unwrap_or_else(PoisonError::into_inner) == Some(*object)
    }
}

impl OwnerStore for CrashStore {
    fn create(
        &self,
        object: &Destination,
        key: Option<&PublicIdentity>,
        chain: &[Revision],
    ) -> StoreResult<()> {
        self.inner.create(object, key, chain)
    }

    fn set_key(&self, object: &Destination, key: &PublicIdentity) -> StoreResult<()> {
        self.inner.set_key(object, key)
    }

    fn set_statement(&self, object: &Destination, statement: Option<&[u8]>) -> StoreResult<()> {
        self.inner.set_statement(object, statement)
    }

    fn load(&self, object: &Destination) -> StoreResult<Chain> {
        self.inner.load(object)
    }

    fn replay(&self, key: &ReplayKey, now: u64) -> StoreResult<Option<Replay>> {
        self.inner.replay(key, now)
    }

    fn commit(&self, commit: &Commit<'_>, now: u64) -> StoreResult<()> {
        self.inner.commit(commit, now)?;
        if commit.successor.is_some() && self.armed(&commit.key.object) {
            log::warn!("killed after a commit, before its answer");
            supervisor::kill_me(DOWN_AFTER_CRASH);
        }
        Ok(())
    }
}

/// What the outbox has done, for the client.
#[derive(Default)]
struct Offers {
    waiting: AtomicUsize,
    kept: AtomicUsize,
    refused: AtomicUsize,
}

pub async fn run(context: Arc<Context>, ready: impl Fn(String)) -> Res<()> {
    let database = Arc::new(SqliteStore::open(context.database())?);
    let store = Arc::new(CrashStore { inner: database.clone(), armed: Mutex::new(None) });
    let transport = &context.transport;
    let service =
        Arc::new(OwnerService::new(transport.clone(), context.policy.clone(), system_clock));
    let mut outbox = Outbox::new(service.clone(), context.keys.node[0].clone());
    let mut registered = Vec::with_capacity(context.keys.items.len());
    for (key, id) in context.keys.items.iter().zip(&context.member.items) {
        let item = context.manifest.item(*id).ok_or("an own object is not in the manifest")?;
        service.add(owner(&context, key, item, &store)?);
        registered.push(object::register(transport, key).await);
        if !context.options.no_offers {
            outbox.add(&id.0);
        }
    }
    context.stamp(&registered).await?;
    node::attach(transport, &context.options.net, false).await?;
    let records = RecordService::for_owner(service.clone());
    let references = ReferenceService::for_owner(service.clone(), database);
    let (owners, offers) = (service.clone(), Arc::new(Offers::default()));
    offers.waiting.store(outbox.waiting().count(), Ordering::Relaxed);
    tokio::spawn(async move { records.run().await });
    tokio::spawn(async move { references.run().await });
    tokio::spawn(async move { owners.run().await });
    tokio::spawn(send_offers(outbox, service, offers.clone()));
    ready(format!("serves {} objects", registered.len()));

    let act = |command| {
        let (context, store, offers) = (context.clone(), store.clone(), offers.clone());
        async move { act(&context, &store, &offers, command).await }
    };
    control::serve(transport.clone(), client(&context.manifest)?, act).await
}

/// Opens an owned object, or publishes it if this is the first start.
fn owner(
    context: &Context,
    key: &PrivateIdentity,
    item: &Item,
    store: &Arc<CrashStore>,
) -> Res<Owner> {
    let signer = || keys::signer(key);
    match Owner::open_object(signer(), store.clone()) {
        Err(RdoError::Store(StoreError::UnknownObject)) => {}
        opened => return Ok(opened?),
    }
    let genesis = graph::genesis(item, &signer())?;
    let mut owner = Owner::create_object(signer(), vec![genesis], store.clone())?;
    if item.stated {
        let twin = keys::signer(&context.keys.node[0]);
        owner.set_statement(Some(OwnerStatement::issue(&signer(), &twin, ISSUED)))?;
    }
    Ok(owner)
}

/// Offers what waits, now and after every change, until every node has it.
async fn send_offers(mut outbox: Outbox, service: Arc<OwnerService>, offers: Arc<Offers>) {
    loop {
        for delivery in outbox.deliver(OFFER_TIMEOUT).await {
            offers.kept.fetch_add(delivery.kept.len(), Ordering::Relaxed);
            offers.refused.fetch_add(delivery.refused.len(), Ordering::Relaxed);
            if let Some(error) = delivery.error {
                log::info!("offer on {}: {error}", Id(delivery.object));
            }
        }
        let waiting = outbox.waiting().count();
        offers.waiting.store(waiting, Ordering::Relaxed);
        if waiting == 0 {
            service.changed().await;
        } else {
            // A change does not have to wait for the nodes that are away.
            let _ = tokio::time::timeout(OFFER_RETRY, service.changed()).await;
        }
    }
}

async fn act(context: &Context, store: &CrashStore, offers: &Offers, command: Command) -> Value {
    match command {
        Command::CrashAfterCommit(id) => {
            store.arm(Some(id.0));
            json!("ok")
        }
        Command::ProposeTo(id) => {
            let caller = Caller::new(context.transport.clone(), context.keys.node[0].clone());
            match caller.repeat_content(id).await {
                Ok(status) => json!(format!("{status:?}")),
                Err(error) => json!({ "error": error.to_string() }),
            }
        }
        other => {
            let count = |counter: &AtomicUsize| counter.load(Ordering::Relaxed);
            let status = json!({
                "ready": count(&offers.waiting) == 0,
                "offers_waiting": count(&offers.waiting),
                "offers_kept": count(&offers.kept),
                "offers_refused": count(&offers.refused),
            });
            common(context, other, status).await
        }
    }
}
