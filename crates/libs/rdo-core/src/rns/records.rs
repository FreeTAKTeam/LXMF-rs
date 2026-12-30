//! Batch reads over RNS (binding v2): serving records on `/rdo/1/batch` and
//! fetching many of them over one Link.

use std::sync::Arc;
use std::time::Duration;

use rns_transport::destination::link::Link;
use rns_transport::destination::{DestinationName, SingleInputDestination};
use rns_transport::hash::AddressHash;
use rns_transport::identity::PrivateIdentity;
use rns_transport::transport::Transport;
use tokio::sync::Mutex;

use super::requests::serve;
use super::{destination_bytes, lock, open_object_link, register, OwnerService};
use crate::batch::{answer, BATCH_PATH};
use crate::error::{RdoError, Result};
use crate::identity::{destination_hash, Destination};
use crate::lookup::APP_NAME;
use crate::owner::Policy;
use crate::record::MAX_RECORD;
use crate::store::RecordStore;

mod fetch;

pub use fetch::{FetchLimits, RecordFetch};

/// The aspect of a node that serves records under its own Identity.
pub const RECORDS_ASPECT: &str = "records";
/// Where a node keeps the encoded records it can supply. Called on a blocking
/// thread, so it may read from disk.
pub trait RecordSource: Send + Sync {
    /// The record held for `object`, `None` if this node holds none.
    fn record(&self, object: &Destination) -> Result<Option<Vec<u8>>>;
}

/// The current heads of the owned v2 objects. A legacy v1 object has no
/// record, so its owner supplies none. When lazy mode is enabled, non-pinned
/// owned objects are served directly from the bounded store without invoking
/// [`super::KeyProvider`] or hydrating an [`Owner`](crate::Owner).
impl RecordSource for OwnerService {
    fn record(&self, object: &Destination) -> Result<Option<Vec<u8>>> {
        if let Some(owner) = self.owner(object) {
            let record = lock(&owner).record().ok();
            return Ok(record.map(|record| record.encode()));
        }
        self.owned_head_record_encoded(object)
    }
}

/// The replicas and v2 heads in one store.
impl<S: RecordStore> RecordSource for S {
    fn record(&self, object: &Destination) -> Result<Option<Vec<u8>>> {
        Ok(RecordStore::record(self, object)?)
    }
}

/// Registers the Destination on which a node offers records under its own
/// Identity. Clients learn it from their configuration; it is not an RDO ID.
pub async fn register_node(
    transport: &Transport,
    node: &PrivateIdentity,
) -> Arc<Mutex<SingleInputDestination>> {
    register(transport, node, DestinationName::new(APP_NAME, RECORDS_ASPECT)).await
}

/// Finds a node's records Destination, opens a Link to it and identifies with
/// `me`.
pub async fn open_node_link(
    transport: &Transport,
    me: &PrivateIdentity,
    node: &Destination,
    timeout: Duration,
) -> Result<Arc<Mutex<Link>>> {
    let bind = |key: crate::PublicIdentity, _app_data: &[u8]| {
        if destination_hash(&key.0, &format!("{APP_NAME}.{RECORDS_ASPECT}")) != *node {
            return Err(RdoError::InvalidBinding("announce is not for a records node"));
        }
        Ok(())
    };
    let ((), desc) = super::resolve(transport, node, timeout, bind).await?;
    open_object_link(transport, me, desc, timeout).await
}

/// On which Links a service answers.
#[derive(Clone)]
pub(super) enum Entry {
    /// Those to a binding v2 object of this owner.
    Objects(Arc<OwnerService>),
    /// Those to the node's own records Destination.
    Node(Destination),
}

impl Entry {
    pub async fn node(node: &Arc<Mutex<SingleInputDestination>>) -> Self {
        Self::Node(destination_bytes(&node.lock().await.desc.address_hash))
    }

    pub fn admits(&self, destination: &Destination) -> bool {
        match self {
            Self::Objects(owners) => owners.admits_v2(destination),
            Self::Node(node) => node == destination,
        }
    }
}

/// Serves `/rdo/1/batch`. A node offers batch reads only while this runs.
pub struct RecordService {
    transport: Arc<Transport>,
    source: Arc<dyn RecordSource>,
    policy: Arc<dyn Policy + Send + Sync>,
    entry: Entry,
}

impl RecordService {
    /// Answers for all owned objects on the Link of any of them, under the
    /// owner's read policy. A requester learns from this that one node holds
    /// the objects it may read.
    pub fn for_owner(owner: Arc<OwnerService>) -> Self {
        let (transport, policy) = (owner.transport.clone(), owner.policy.clone());
        Self { transport, source: owner.clone(), policy, entry: Entry::Objects(owner) }
    }

    /// Answers on `node`, a Destination from [`register_node`].
    pub async fn for_node(
        transport: Arc<Transport>,
        node: &Arc<Mutex<SingleInputDestination>>,
        source: Arc<dyn RecordSource>,
        policy: Arc<dyn Policy + Send + Sync>,
    ) -> Self {
        Self { transport, source, policy, entry: Entry::node(node).await }
    }

    /// Runs until the transport's event channels close.
    pub async fn run(&self) -> Result<()> {
        let (source, policy) = (self.source.clone(), self.policy.clone());
        let entry = self.entry.clone();
        serve(&self.transport, &[BATCH_PATH], move |call| {
            if !entry.admits(&call.destination) {
                return None;
            }
            answer(call.peer.as_ref(), &call.request, &*policy, |object| supplied(&*source, object))
        })
        .await
    }
}

/// A failing source looks like a missing record to the requester, so it has
/// to be reported here.
fn supplied(source: &dyn RecordSource, object: &Destination) -> Option<Vec<u8>> {
    let hash = AddressHash::new(*object);
    match source.record(object) {
        Ok(Some(record)) if record.len() > MAX_RECORD => {
            log::error!("rdo: record of {hash} is {} bytes, over the limit", record.len());
            None
        }
        Ok(record) => record,
        Err(error) => {
            log::error!("rdo: no record for {hash}: {error}");
            None
        }
    }
}
