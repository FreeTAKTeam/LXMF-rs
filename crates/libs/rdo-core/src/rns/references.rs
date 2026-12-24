//! Lookups and offers over RNS (binding v2): a node that answers
//! `/rdo/1/references` and `/rdo/1/offer`, and the client side of a lookup.

use std::sync::Arc;
use std::time::Duration;

use rns_transport::destination::link::Link;
use rns_transport::destination::SingleInputDestination;
use rns_transport::hash::AddressHash;
use rns_transport::transport::Transport;
use tokio::sync::Mutex;

use super::records::Entry;
use super::requests::{exchange, serve};
use super::{Clock, OwnerService};
use crate::error::{RdoError, Result};
use crate::offers::{self, OFFER_PATH};
use crate::owner::Policy;
use crate::references::{self, Page, Query, MAX_REFERENCES, REFERENCES_PATH};
use crate::store::{RecordStore, ReplicaLimits, Scope, Terms};

/// Serves lookups, and offers from the peers that the policy accepts. A node
/// offers both only while this runs.
pub struct ReferenceService {
    transport: Arc<Transport>,
    store: Arc<dyn RecordStore>,
    policy: Arc<dyn Policy + Send + Sync>,
    clock: Clock,
    entry: Entry,
    scope: Scope,
    limits: ReplicaLimits,
}

impl ReferenceService {
    /// Answers on the Link of any owned object, and keeps offered records that
    /// name one. `store` is the one in which the owners were created: objects
    /// whose owner uses another store are not found.
    pub fn for_owner(owner: Arc<OwnerService>, store: Arc<dyn RecordStore>) -> Self {
        Self {
            transport: owner.transport.clone(),
            store,
            policy: owner.policy.clone(),
            clock: owner.clock,
            entry: Entry::Objects(owner),
            scope: Scope::NamesOwned,
            limits: ReplicaLimits::default(),
        }
    }

    /// Answers on `node`, a Destination from
    /// [`register_node`](super::records::register_node), and keeps offered
    /// records that name an object with a record in `store`.
    pub async fn for_node(
        transport: Arc<Transport>,
        node: &Arc<Mutex<SingleInputDestination>>,
        store: Arc<dyn RecordStore>,
        policy: Arc<dyn Policy + Send + Sync>,
        clock: Clock,
    ) -> Self {
        let entry = Entry::node(node).await;
        let limits = ReplicaLimits::default();
        Self { transport, store, policy, clock, entry, scope: Scope::NamesHeld, limits }
    }

    /// Bounds what offers may add to the store.
    pub fn with_limits(self, limits: ReplicaLimits) -> Self {
        Self { limits, ..self }
    }

    /// Runs until the transport's event channels close.
    pub async fn run(&self) -> Result<()> {
        let (store, policy) = (self.store.clone(), self.policy.clone());
        let (entry, clock, scope, limits) =
            (self.entry.clone(), self.clock, self.scope, self.limits);
        serve(&self.transport, &[REFERENCES_PATH, OFFER_PATH], move |call| {
            if !entry.admits(&call.destination) {
                return None;
            }
            let (peer, request) = (call.peer.as_ref(), &call.request[..]);
            let answered = if call.path == OFFER_PATH {
                let terms = |sender| Terms { sender, now: clock(), scope, limits };
                offers::answer(peer, request, &*policy, &*store, terms)
            } else {
                references::answer(peer, request, &*policy, &*store, MAX_REFERENCES)
            };
            // An empty answer would say that nothing matches or was kept.
            answered.unwrap_or_else(|error| {
                let hash = AddressHash::new(call.destination);
                log::error!("rdo: {} on {hash} not answered: {error}", call.path);
                None
            })
        })
        .await
    }
}

/// One lookup, page by page. It outlives a Link: after an error, call
/// [`ReferenceLookup::next`] again, with a new Link if need be.
#[derive(Debug, Clone)]
pub struct ReferenceLookup {
    query: Query,
    done: bool,
}

impl ReferenceLookup {
    pub fn new(query: Query) -> Self {
        Self { query, done: false }
    }

    /// The next page, or `None` after the last one. The first page can be
    /// empty. Pages are not a snapshot: records may change between them.
    pub async fn next(
        &mut self,
        transport: &Transport,
        link: &Arc<Mutex<Link>>,
        timeout: Duration,
    ) -> Result<Option<Page>> {
        if self.done {
            return Ok(None);
        }
        let request = self.query.encode()?;
        let bytes = exchange(transport, link, REFERENCES_PATH, request, timeout).await?;
        let query = self.query.clone();
        // Hundreds of signature checks; keep them off the runtime.
        let page = tokio::task::spawn_blocking(move || references::check_result(&query, &bytes))
            .await
            .map_err(|error| RdoError::Transport(format!("lookup task failed: {error}")))??;
        self.query.after = page.next;
        self.done = page.next.is_none();
        Ok(Some(page))
    }
}
