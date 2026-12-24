//! Who may READ a shared Package's publication record and pull it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex};

use super::lock;
use crate::identity::{Destination, PublicIdentity};

/// Allowed recipients' identity hashes, by Package Destination.
pub(super) type Allowed = Arc<StdMutex<HashMap<Destination, HashSet<Destination>>>>;

pub(super) struct AllowedReaders(pub(super) Allowed);

impl rdo_core::Policy for AllowedReaders {
    fn may_read(&self, who: &PublicIdentity, object: &Destination) -> bool {
        lock(&self.0).get(object).is_some_and(|readers| readers.contains(&who.hash()))
    }
    fn may_propose(&self, _: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdo_core::Policy;

    #[test]
    fn a_reader_of_one_package_cannot_read_another() {
        let reader = PublicIdentity([1; 64]);
        let (shared, private) = ([2; 16], [3; 16]);
        let allowed = Allowed::default();
        lock(&allowed).entry(shared).or_default().insert(reader.hash());
        lock(&allowed).entry(private).or_default().insert([4; 16]);
        let policy = AllowedReaders(allowed);
        assert!(policy.may_read(&reader, &shared));
        assert!(!policy.may_read(&reader, &private));
        assert!(!policy.may_propose(&reader, &shared));
    }
}
