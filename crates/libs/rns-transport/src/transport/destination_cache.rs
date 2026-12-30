use super::*;
use std::collections::HashSet;

impl TransportHandler {
    pub(super) async fn prune_destination_cache(&mut self) {
        // Prepared SINGLE proofs and live links can outlast their learned route.
        let mut referenced: HashSet<_> =
            self.packet_cache.lock().await.tracked_destinations().collect();
        // Detached tunnels retain validated announcements for reconnection and
        // source authentication until their paths expire during cleanup.
        referenced.extend(self.tunnel_table.destinations());
        referenced.extend(self.link_table.destinations());
        referenced.extend(self.out_links.keys().copied());
        for link in self.in_links.values() {
            let link = link.lock().await;
            if let Some(peer) = link.identified_peer_identity() {
                referenced.insert(
                    SingleOutputDestination::new(*peer, link.destination().name).desc.address_hash,
                );
            }
        }
        let before = self.single_out_destinations.len();
        let single_in_destinations = &self.single_in_destinations;
        let lazy_destinations = self.lazy_destinations.lock().unwrap_or_else(|e| e.into_inner());
        let path_table = &self.path_table;
        self.single_out_destinations.retain(|address, _| {
            path_table.get(address).is_some()
                || single_in_destinations.contains_key(address)
                || lazy_destinations.contains_resident(address)
                || referenced.contains(address)
        });
        drop(lazy_destinations);
        let cached = &self.single_out_destinations;
        self.announced_link_costs.retain(|address, _| cached.contains_key(address));
        self.single_out_destinations_removed_total +=
            (before - self.single_out_destinations.len()) as u64;
    }
}

impl Transport {
    /// Nonblocking cache-lifetime query for daemon identity-cache cleanup.
    /// A busy handler returns `None`; callers must retain the entry and retry.
    pub fn destination_is_cached_now(&self, destination: &AddressHash) -> Option<bool> {
        let handler = self.handler.try_lock().ok()?;
        let lazy_resident =
            handler.lazy_destinations.try_lock().ok()?.contains_resident(destination);
        Some(
            handler.single_out_destinations.contains_key(destination)
                || handler.single_in_destinations.contains_key(destination)
                || lazy_resident,
        )
    }
}
