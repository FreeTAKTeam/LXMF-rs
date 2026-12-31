use alloc::sync::Arc;
use std::collections::hash_map::{Iter, Keys, Values};
use std::collections::HashMap;
use tokio::sync::Mutex;

use crate::destination::link::{Link, LinkId};
use crate::hash::AddressHash;

/// Encapsulated outbound link registry keyed by destination [`AddressHash`] with
/// a secondary O(1) lookup index by [`LinkId`].
///
/// The three maps are private so callers cannot mutate `by_dest` without
/// keeping `id_by_dest` and `by_id` in sync.
#[derive(Default)]
pub(crate) struct OutLinks {
    by_dest: HashMap<AddressHash, Arc<Mutex<Link>>>,
    id_by_dest: HashMap<AddressHash, LinkId>,
    by_id: HashMap<LinkId, Arc<Mutex<Link>>>,
}

impl OutLinks {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces the outbound link for `destination` and updates the
    /// `LinkId` index without locking any previously stored link.
    pub(crate) fn insert(
        &mut self,
        destination: AddressHash,
        link_id: LinkId,
        link: Arc<Mutex<Link>>,
    ) -> Option<Arc<Mutex<Link>>> {
        let previous = self.by_dest.insert(destination, link.clone());
        if let Some(old_id) = self.id_by_dest.remove(&destination) {
            if let Some(prev) = previous.as_ref() {
                self.remove_id_if_ptr_eq(&old_id, prev);
            }
        }
        if link_id != AddressHash::new_empty() {
            self.id_by_dest.insert(destination, link_id);
            self.by_id.insert(link_id, link);
        }
        previous
    }

    /// Synchronizes the secondary `LinkId` index for an already-stored
    /// outbound link after a restart/rekey or repeated request.
    pub(crate) fn sync_id(&mut self, destination: AddressHash, link_id: LinkId) {
        let Some(link) = self.by_dest.get(&destination).cloned() else {
            return;
        };
        if link_id == AddressHash::new_empty() {
            if let Some(old_id) = self.id_by_dest.remove(&destination) {
                self.remove_id_if_ptr_eq(&old_id, &link);
            }
            return;
        }
        if self.id_by_dest.get(&destination) == Some(&link_id)
            && self.by_id.get(&link_id).is_some_and(|cur| Arc::ptr_eq(cur, &link))
        {
            return;
        }
        if let Some(old_id) = self.id_by_dest.remove(&destination) {
            self.remove_id_if_ptr_eq(&old_id, &link);
        }
        self.id_by_dest.insert(destination, link_id);
        self.by_id.insert(link_id, link);
    }

    /// Removes the outbound link for `destination` and cleans up its `LinkId`
    /// index entry if it still points at the removed `Arc`.
    pub(crate) fn remove_by_dest(&mut self, destination: &AddressHash) -> Option<Arc<Mutex<Link>>> {
        let removed = self.by_dest.remove(destination)?;
        if let Some(old_id) = self.id_by_dest.remove(destination) {
            self.remove_id_if_ptr_eq(&old_id, &removed);
        }
        Some(removed)
    }

    /// Retains only entries matching `f`, removing evicted entries from both
    /// `id_by_dest` and `by_id` (when pointer-equal).
    pub(crate) fn retain<F>(&mut self, mut f: F)
    where
        F: FnMut(&AddressHash, &mut Arc<Mutex<Link>>) -> bool,
    {
        let mut evicted = Vec::new();
        self.by_dest.retain(|dest, link| {
            let keep = f(dest, link);
            if !keep {
                evicted.push((*dest, link.clone()));
            }
            keep
        });
        for (dest, link) in evicted {
            if let Some(old_id) = self.id_by_dest.remove(&dest) {
                self.remove_id_if_ptr_eq(&old_id, &link);
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.by_dest.clear();
        self.id_by_dest.clear();
        self.by_id.clear();
    }

    pub(crate) fn get_by_dest(&self, destination: &AddressHash) -> Option<&Arc<Mutex<Link>>> {
        self.by_dest.get(destination)
    }

    pub(crate) fn get_by_id(&self, link_id: &LinkId) -> Option<&Arc<Mutex<Link>>> {
        self.by_id.get(link_id)
    }

    #[cfg(test)]
    pub(crate) fn contains_dest(&self, destination: &AddressHash) -> bool {
        self.by_dest.contains_key(destination)
    }

    pub(crate) fn contains_id(&self, link_id: &LinkId) -> bool {
        self.by_id.contains_key(link_id)
    }

    #[allow(dead_code)]
    pub(crate) fn len(&self) -> usize {
        self.by_dest.len()
    }

    #[allow(dead_code)]
    pub(crate) fn is_empty(&self) -> bool {
        self.by_dest.is_empty()
    }

    pub(crate) fn keys(&self) -> Keys<'_, AddressHash, Arc<Mutex<Link>>> {
        self.by_dest.keys()
    }

    pub(crate) fn values(&self) -> Values<'_, AddressHash, Arc<Mutex<Link>>> {
        self.by_dest.values()
    }

    pub(crate) fn iter(&self) -> Iter<'_, AddressHash, Arc<Mutex<Link>>> {
        self.by_dest.iter()
    }

    fn remove_id_if_ptr_eq(&mut self, link_id: &LinkId, link: &Arc<Mutex<Link>>) {
        if self.by_id.get(link_id).is_some_and(|cur| Arc::ptr_eq(cur, link)) {
            self.by_id.remove(link_id);
        }
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn id_index_len(&self) -> usize {
        self.by_id.len()
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn assert_consistent(&self) {
        assert_eq!(self.id_by_dest.len(), self.by_id.len(), "id_by_dest/by_id length mismatch");
        let empty = AddressHash::new_empty();
        for (dest, link_id) in &self.id_by_dest {
            assert_ne!(*link_id, empty, "empty LinkId must not be indexed");
            let by_dest_link =
                self.by_dest.get(dest).expect("id_by_dest destination missing from by_dest");
            let by_id_link =
                self.by_id.get(link_id).expect("id_by_dest link_id missing from by_id");
            assert!(
                Arc::ptr_eq(by_dest_link, by_id_link),
                "by_dest and by_id disagree for destination {dest} / link_id {link_id}"
            );
        }
        for (link_id, by_id_link) in &self.by_id {
            assert_ne!(*link_id, empty, "empty LinkId must not be indexed in by_id");
            assert!(
                self.id_by_dest.iter().any(|(dest, id)| {
                    id == link_id
                        && self.by_dest.get(dest).is_some_and(|cur| Arc::ptr_eq(cur, by_id_link))
                }),
                "by_id entry {link_id} has no matching id_by_dest/by_dest entry"
            );
        }
    }
}
