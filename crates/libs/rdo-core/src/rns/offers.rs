//! Offering owned Relationships and Properties to the nodes that serve the
//! objects they name.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use rns_transport::destination::link::Link;
use rns_transport::identity::PrivateIdentity;
use rns_transport::transport::Transport;
use tokio::sync::Mutex;
use tokio::task::JoinSet;

use super::requests::exchange;
use super::{lock, object, OwnerService};
use crate::error::{RdoError, Result};
use crate::identity::Destination;
use crate::offers::{check_result, encode_request, recipients, OFFER_PATH};
use crate::record::Record;

/// Nodes contacted at once.
const MAX_CONTACTS: usize = 8;
/// Heads loaded at a time for one node, about what one request holds.
const LOAD_STEP: usize = 256;

/// Offers any number of records on an identified Link, in as many requests as
/// they need. An entry is true if the node holds that revision or a later one.
pub async fn offer(
    transport: &Transport,
    link: &Arc<Mutex<Link>>,
    records: &[Record],
    timeout: Duration,
) -> Result<Vec<bool>> {
    let mut answers = Vec::with_capacity(records.len());
    while answers.len() < records.len() {
        let (count, request) = encode_request(&records[answers.len()..])?;
        let result = exchange(transport, link, OFFER_PATH, request, timeout).await?;
        answers.extend(check_result(count, &result)?);
    }
    Ok(answers)
}

/// What became of the records waiting for one object's node.
#[derive(Debug)]
pub struct Delivery {
    /// The object whose Link carried the offers.
    pub object: Destination,
    /// Records that its node now holds.
    pub kept: Vec<Destination>,
    /// Records that its node does not keep. They are not offered to it again
    /// until they change.
    pub refused: Vec<Destination>,
    /// Why the others still wait.
    pub error: Option<RdoError>,
}

/// Offers the owned records that the application added, and their later changes.
/// Nothing happens in the background: the application calls
/// [`Outbox::deliver`] when [`OwnerService::changed`] returns, and from time to
/// time while something waits.
///
/// It is kept in memory. After a restart, [`Outbox::add`] the records again; a
/// repeated offer is harmless.
pub struct Outbox {
    owners: Arc<OwnerService>,
    me: PrivateIdentity,
    /// The records to offer again when they change.
    added: BTreeSet<Destination>,
    /// By the object whose node should hear of them.
    waiting: BTreeMap<Destination, BTreeSet<Destination>>,
}

impl Outbox {
    /// `me` is this node's own Identity, by which others decide whether they
    /// accept its offers. It is never an object's.
    pub fn new(owners: Arc<OwnerService>, me: PrivateIdentity) -> Self {
        Self { owners, me, added: BTreeSet::new(), waiting: BTreeMap::new() }
    }

    /// Queues the head of an owned Relationship or Property for every object it
    /// names. Call it after publication, and after a change that did not come
    /// through [`OwnerService`], which reports its own.
    ///
    /// The nodes that receive the record may show it, with its owner statement,
    /// to whoever may read the object it names. Do not add a record that must
    /// stay private.
    pub fn add(&mut self, record: &Destination) {
        let Some(owner) = self.owners.owner(record) else { return };
        let named = {
            let owner = lock(&owner);
            // A legacy v1 object has no record to offer.
            if !owner.is_object_identity() {
                return;
            }
            recipients(owner.history())
        };
        self.added.insert(*record);
        for object in named {
            // Lookups on this node find its own records without an offer.
            if self.owners.owner(&object).is_none() {
                self.waiting.entry(object).or_default().insert(*record);
            }
        }
    }

    /// The objects whose nodes have not answered yet.
    pub fn waiting(&self) -> impl Iterator<Item = &Destination> {
        self.waiting.keys()
    }

    /// Contacts every waiting object's node once and offers the current heads.
    /// Whatever fails keeps waiting for the next call. `timeout` is for each
    /// step: path, Link and answer.
    pub async fn deliver(&mut self, timeout: Duration) -> Vec<Delivery> {
        for record in self.owners.take_changed() {
            if self.added.contains(&record) {
                self.add(&record);
            }
        }
        let mut todo = self.waiting.clone().into_iter();
        let mut contacts = JoinSet::new();
        let mut done = Vec::new();
        loop {
            while contacts.len() < MAX_CONTACTS {
                let Some((object, records)) = todo.next() else { break };
                let (owners, me) = (self.owners.clone(), self.me.clone());
                contacts.spawn(async move { contact(owners, me, object, records, timeout).await });
            }
            let Some(delivery) = contacts.join_next().await else { return done };
            match delivery {
                Ok(delivery) => {
                    self.settle(&delivery);
                    done.push(delivery);
                }
                Err(error) => log::error!("rdo: offer task failed: {error}"),
            }
        }
    }

    fn settle(&mut self, delivery: &Delivery) {
        let Some(waiting) = self.waiting.get_mut(&delivery.object) else { return };
        for record in delivery.kept.iter().chain(&delivery.refused) {
            waiting.remove(record);
        }
        if waiting.is_empty() {
            self.waiting.remove(&delivery.object);
        }
    }
}

async fn contact(
    owners: Arc<OwnerService>,
    me: PrivateIdentity,
    object: Destination,
    records: BTreeSet<Destination>,
    timeout: Duration,
) -> Delivery {
    let transport = owners.transport.clone();
    let mut delivery = Delivery { object, kept: Vec::new(), refused: Vec::new(), error: None };
    let opened = async {
        let resolved = object::resolve(&transport, &object, timeout).await?;
        object::open_link(&transport, &me, &resolved, timeout).await
    };
    let link = match opened.await {
        Ok(link) => link,
        Err(error) => return Delivery { error: Some(error), ..delivery },
    };
    delivery.error = offer_heads(&owners, &link, records, timeout, &mut delivery).await.err();
    if let Err(error) = transport.teardown_link(&link).await {
        log::warn!("rdo: link after offers not closed: {error:?}");
    }
    delivery
}

async fn offer_heads(
    owners: &Arc<OwnerService>,
    link: &Arc<Mutex<Link>>,
    records: BTreeSet<Destination>,
    timeout: Duration,
    delivery: &mut Delivery,
) -> Result<()> {
    let transport = &owners.transport;
    for step in Vec::from_iter(records).chunks(LOAD_STEP) {
        let heads =
            load(owners, step.to_vec(), |owner| owner.record().map(|head| vec![head])).await?;
        for (head, kept) in heads.iter().zip(offer(transport, link, &heads, timeout).await?) {
            let record = head.object().destination();
            // The node may lack a revision in between. A withdrawal and a
            // genesis revision need none.
            let retry =
                !kept && !head.revision().is_withdrawal() && head.revision().parent.is_some();
            let kept = kept
                || (retry && {
                    let all = load(owners, vec![record], |owner| owner.records()).await?;
                    offer(transport, link, &all, timeout).await?.last() == Some(&true)
                });
            if kept { &mut delivery.kept } else { &mut delivery.refused }.push(record);
        }
    }
    Ok(())
}

/// Reads owners on a blocking thread: one that waits for its disk is locked.
async fn load(
    owners: &Arc<OwnerService>,
    objects: Vec<Destination>,
    read: impl Fn(&crate::Owner) -> Result<Vec<Record>> + Send + 'static,
) -> Result<Vec<Record>> {
    let owners = owners.clone();
    let load = move || -> Result<Vec<Record>> {
        let mut records = Vec::new();
        for owner in objects.iter().filter_map(|object| owners.owner(object)) {
            records.extend(read(&lock(&owner))?);
        }
        Ok(records)
    };
    tokio::task::spawn_blocking(load)
        .await
        .map_err(|error| RdoError::Transport(format!("offer task failed: {error}")))?
}
