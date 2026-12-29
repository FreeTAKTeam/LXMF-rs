//! Fetches the records of many objects over one Link, and verifies each.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use rns_transport::destination::link::Link;
use rns_transport::transport::Transport;
use tokio::sync::Mutex;
use tokio::task::{Id, JoinSet};

use super::super::requests::exchange;
use crate::batch::{check_result, encode_request, Outcome, BATCH_PATH, MAX_BATCH_OBJECTS};
use crate::error::{RdoError, Result};
use crate::identity::Destination;

/// Objects in the first request, before the size of the records is known.
const FIRST_BATCH: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchLimits {
    /// Most objects in one request, up to [`MAX_BATCH_OBJECTS`].
    pub objects: usize,
    /// Batches requested, received or verified at once. Each holds up to
    /// 64 KiB of records.
    pub in_flight: usize,
    /// For one batch, from its request to the end of its answer.
    pub timeout: Duration,
}

impl Default for FetchLimits {
    fn default() -> Self {
        Self { objects: MAX_BATCH_OBJECTS, in_flight: 8, timeout: Duration::from_secs(60) }
    }
}

/// The objects still to be fetched. It outlives a Link: after an error, close
/// that Link, call [`RecordFetch::next`] with a new one, and only what is
/// missing is asked for. Opening a Link without closing the old one can return
/// the old one again, because a dead peer is not noticed at once.
pub struct RecordFetch {
    pending: VecDeque<Destination>,
    requested: HashMap<Id, Vec<Destination>>,
    batches: JoinSet<Result<Vec<Outcome>>>,
    /// The size of the next request, following what fits one answer.
    batch: usize,
    failed: Option<RdoError>,
}

impl RecordFetch {
    /// Repeated objects are fetched once.
    pub fn new(objects: impl IntoIterator<Item = Destination>) -> Self {
        let mut seen = HashSet::new();
        Self {
            pending: objects.into_iter().filter(|object| seen.insert(*object)).collect(),
            requested: HashMap::new(),
            batches: JoinSet::new(),
            batch: FIRST_BATCH,
            failed: None,
        }
    }

    /// Objects without an outcome yet.
    pub fn remaining(&self) -> usize {
        self.pending.len() + self.requested.values().map(Vec::len).sum::<usize>()
    }

    /// The outcomes of the next batch to arrive, in any order, or `None` when
    /// every object has one. New batches are requested only from here, so a
    /// slow caller slows the fetch down instead of filling memory.
    ///
    /// When a batch fails, no more are requested, the others in flight are
    /// returned first, and then the error. The objects without an outcome
    /// stay in the fetch. Dropping this future loses nothing.
    pub async fn next(
        &mut self,
        transport: &Arc<Transport>,
        link: &Arc<Mutex<Link>>,
        limits: &FetchLimits,
    ) -> Result<Option<Vec<(Destination, Outcome)>>> {
        loop {
            while self.failed.is_none()
                && self.batches.len() < limits.in_flight.max(1)
                && !self.pending.is_empty()
            {
                self.request(transport, link, limits);
            }
            let Some(joined) = self.batches.join_next_with_id().await else {
                return self.failed.take().map_or(Ok(None), Err);
            };
            let (id, result) = match joined {
                Ok((id, result)) => (id, result),
                Err(error) => (error.id(), Err(verification_failed(error))),
            };
            let mut asked = self.requested.remove(&id).unwrap_or_default();
            match result {
                Ok(outcomes) => {
                    let unanswered = asked.split_off(outcomes.len());
                    self.batch = next_batch_size(outcomes.len(), unanswered.len());
                    self.requeue(unanswered);
                    return Ok(Some(asked.into_iter().zip(outcomes).collect()));
                }
                Err(error) => {
                    self.requeue(asked);
                    self.failed.get_or_insert(error);
                }
            }
        }
    }

    fn requeue(&mut self, objects: Vec<Destination>) {
        objects.into_iter().rev().for_each(|object| self.pending.push_front(object));
    }

    fn request(
        &mut self,
        transport: &Arc<Transport>,
        link: &Arc<Mutex<Link>>,
        limits: &FetchLimits,
    ) {
        let most = limits.objects.clamp(1, MAX_BATCH_OBJECTS);
        let count = self.batch.min(most).min(self.pending.len());
        let asked: Vec<Destination> = self.pending.drain(..count).collect();
        let (transport, link, timeout) = (transport.clone(), link.clone(), limits.timeout);
        let objects = asked.clone();
        let task = self.batches.spawn(async move {
            let request = encode_request(&objects)?;
            let bytes = exchange(&transport, &link, BATCH_PATH, request, timeout).await?;
            // Hundreds of signature checks: a blocking thread per batch keeps
            // them off the runtime and spreads them over the cores.
            tokio::task::spawn_blocking(move || check_result(&objects, &bytes))
                .await
                .map_err(verification_failed)?
        });
        self.requested.insert(task.id(), asked);
    }
}

fn verification_failed(error: tokio::task::JoinError) -> RdoError {
    RdoError::Transport(format!("batch task failed: {error}"))
}

/// Asks for a little more than the last answer held, so that answers stay
/// full without repeating most objects of every request.
fn next_batch_size(answered: usize, unanswered: usize) -> usize {
    let next = if unanswered == 0 { answered * 2 } else { answered + answered / 8 + 1 };
    next.clamp(1, MAX_BATCH_OBJECTS)
}
