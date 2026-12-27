impl RpcDaemon {
    pub fn set_propagation_destination_hash(&self, hash: Option<String>) {
        let mut guard = self
            .propagation_destination_hash
            .lock()
            .expect("propagation_destination_hash mutex poisoned");
        *guard = hash;
    }

    pub fn local_propagation_hash(&self) -> Option<String> {
        self.propagation_destination_hash
            .lock()
            .expect("propagation_destination_hash mutex poisoned")
            .clone()
    }

    pub fn outbound_propagation_cost_lookup(
        &self,
        peer: Option<&str>,
    ) -> (Option<String>, Option<u32>, &'static str) {
        let selected = peer
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| self.outbound_propagation_node());
        let Some(peer) = selected else {
            return (None, None, "unavailable");
        };
        // A daemon never receives its own announce, so its own node's cost comes
        // from its configuration, rounded up as in that announce.
        if self.local_propagation_hash().is_some_and(|own| own.eq_ignore_ascii_case(&peer)) {
            let cost = self
                .propagation_state
                .lock()
                .expect("propagation mutex poisoned")
                .target_cost
                .ceil();
            return (Some(peer), Some(cost), "local_node");
        }
        let cost = match self.peers.lock() {
            Ok(guard) => {
                guard
                    .values()
                    .find(|record| record.peer.eq_ignore_ascii_case(peer.as_str()))
                    .and_then(|record| record.propagation_stamp_cost)
            }
            Err(err) => {
                log::warn!("[rpc-daemon] failed to read peer cost cache for {peer}: {err}");
                None
            }
        };
        let cost = match cost {
            Some(cost) => Some(cost),
            None => match self.store.latest_announce_stamp_cost_for(peer.as_str()) {
                Ok(cost) => cost,
                Err(error) => {
                    log::error!("failed to read propagation stamp cost peer={peer}: {error}");
                    None
                }
            },
        };
        let source = if cost.is_some() { "cached_announce" } else { "unavailable" };
        (Some(peer), cost, source)
    }
}
