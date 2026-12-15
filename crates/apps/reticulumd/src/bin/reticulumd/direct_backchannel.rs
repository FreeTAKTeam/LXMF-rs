use rns_transport::destination::link::Link;
use rns_transport::hash::AddressHash;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

/// Local delivery source chosen for an identified outbound delivery link, so
/// backchannel traffic on that link reaches the sending service identity.
///
/// Python LXMF keeps this state on the `RNS.Link` object, so it is released
/// with the link. Here an entry lives only while its link is still owned
/// somewhere; entries for released links are pruned on the next record.
#[derive(Clone, Default)]
pub(super) struct DirectBackchannelLinks {
    outbound_local_sources: Arc<Mutex<HashMap<AddressHash, LocalSource>>>,
}

struct LocalSource {
    source: [u8; 16],
    link: Weak<tokio::sync::Mutex<Link>>,
}

impl DirectBackchannelLinks {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn record_outbound_local_source(
        &self,
        link: &Arc<tokio::sync::Mutex<Link>>,
        link_id: AddressHash,
        source: [u8; 16],
    ) {
        match self.outbound_local_sources.lock() {
            Ok(mut guard) => {
                guard.retain(|_, entry| entry.link.strong_count() > 0);
                guard.insert(link_id, LocalSource { source, link: Arc::downgrade(link) });
            }
            Err(error) => {
                log::error!(
                    "[daemon] outbound local-source cache lock poisoned link={link_id}: {error}"
                );
            }
        }
    }

    pub(super) fn outbound_local_source(&self, link_id: &AddressHash) -> Option<[u8; 16]> {
        match self.outbound_local_sources.lock() {
            Ok(guard) => guard
                .get(link_id)
                .filter(|entry| entry.link.strong_count() > 0)
                .map(|entry| entry.source),
            Err(error) => {
                log::error!(
                    "[daemon] outbound local-source cache lock poisoned link={link_id}: {error}"
                );
                None
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.outbound_local_sources.lock().expect("local-source cache lock").len()
    }
}

#[cfg(test)]
mod tests {
    use super::DirectBackchannelLinks;
    use rns_transport::destination::link::Link;
    use rns_transport::destination::{DestinationDesc, DestinationName};
    use rns_transport::hash::AddressHash;
    use rns_transport::identity::PrivateIdentity;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    fn delivery_link(seed: u8) -> Arc<Mutex<Link>> {
        let identity = PrivateIdentity::new_from_name(&format!("backchannel-{seed}"));
        Arc::new(Mutex::new(Link::new(
            DestinationDesc {
                identity: *identity.as_identity(),
                address_hash: *identity.address_hash(),
                name: DestinationName::new("lxmf", "delivery"),
            },
            tokio::sync::broadcast::channel(1).0,
        )))
    }

    // Issue #709: one entry per identified outbound delivery link, and nothing
    // ever removed one, so the map grew with every link the hub opened.
    #[test]
    fn released_links_do_not_accumulate_local_sources() {
        let sources = DirectBackchannelLinks::new();
        for seed in 0..64_u8 {
            let link = delivery_link(seed);
            sources.record_outbound_local_source(&link, AddressHash::new([seed; 16]), [seed; 16]);
            drop(link);
        }
        let live = delivery_link(200);
        let live_id = AddressHash::new([200; 16]);
        sources.record_outbound_local_source(&live, live_id, [9; 16]);

        assert_eq!(sources.len(), 1);
        assert_eq!(sources.outbound_local_source(&live_id), Some([9; 16]));
        assert_eq!(sources.outbound_local_source(&AddressHash::new([3; 16])), None);
    }

    #[test]
    fn live_link_keeps_its_local_source() {
        let sources = DirectBackchannelLinks::new();
        let link = delivery_link(1);
        let id = AddressHash::new([1; 16]);
        sources.record_outbound_local_source(&link, id, [4; 16]);
        sources.record_outbound_local_source(&delivery_link(2), AddressHash::new([2; 16]), [5; 16]);
        assert_eq!(sources.outbound_local_source(&id), Some([4; 16]));
    }
}
