//! Which objects requests have changed, for the application to offer.

use std::collections::BTreeSet;
use std::sync::Mutex as StdMutex;

use tokio::sync::Notify;

use super::lock;
use crate::identity::Destination;

/// Objects with a new head since an [`super::offers::Outbox`] last looked. Bounded by
/// `max_len`; additional distinct changes set `overflowed = true`.
struct ChangedInner {
    objects: BTreeSet<Destination>,
    overflowed: bool,
    max_len: usize,
}

pub(super) struct Changed {
    inner: StdMutex<ChangedInner>,
    pub added: Notify,
}

impl Changed {
    pub fn new(max_len: usize) -> Self {
        Self {
            inner: StdMutex::new(ChangedInner {
                objects: BTreeSet::new(),
                overflowed: false,
                max_len,
            }),
            added: Notify::new(),
        }
    }

    pub fn record(&self, destination: Destination) {
        let mut inner = lock(&self.inner);
        if inner.objects.contains(&destination) {
            return;
        }
        if inner.objects.len() >= inner.max_len {
            inner.overflowed = true;
            drop(inner);
            self.added.notify_one();
            return;
        }
        inner.objects.insert(destination);
        drop(inner);
        self.added.notify_one();
    }

    /// The changed objects, and whether there were more than the queue holds.
    pub fn take(&self) -> (BTreeSet<Destination>, bool) {
        let mut inner = lock(&self.inner);
        (std::mem::take(&mut inner.objects), std::mem::take(&mut inner.overflowed))
    }

    pub fn is_empty_and_not_overflowed(&self) -> bool {
        let inner = lock(&self.inner);
        inner.objects.is_empty() && !inner.overflowed
    }

    pub fn snapshot(&self) -> (usize, bool) {
        let inner = lock(&self.inner);
        (inner.objects.len(), inner.overflowed)
    }
}
