/// Most unanswered lookups one interface may have waiting here. The recursion
/// caps in `allow_recursive_at` only see entries this admission did not make,
/// so without a bound a flood of unknown hashes grew the table until expiry.
const MAX_WAITING_DISCOVERIES_PER_IFACE: usize = 1_024;

impl PathRequests {
    pub fn register_discovery_before_queue(
        &mut self,
        destination: &AddressHash,
        on_iface: AddressHash,
    ) -> bool {
        let now = Instant::now();
        self.prune_discovery(now);
        if let Some(inflight) = self.discovery.get_mut(destination) {
            if !inflight.requesting_ifaces.contains(&on_iface) {
                inflight.requesting_ifaces.push(on_iface);
            }
            return core::mem::take(&mut inflight.retry_ready);
        }
        if self.pending_recursive_count(Some(on_iface)) >= MAX_WAITING_DISCOVERIES_PER_IFACE {
            log::debug!(
                "tp({}): refusing path request for {}: iface {} has too many waiting",
                self.name,
                destination,
                on_iface
            );
            return false;
        }
        let expiry = now + self.request_timeout;
        self.discovery.insert(
            *destination,
            InflightPathRequest {
                expires_at: expiry,
                outbound_iface: Some(on_iface),
                requesting_ifaces: vec![on_iface],
                engaged: false,
                retry_ready: false,
            },
        );
        self.increment_pending_recursive_count(Some(on_iface));
        self.queue.push_back((*destination, expiry));
        true
    }

    /// No interface took the relayed request. The requesters keep waiting, so an
    /// announce still answers them, but a retry is relayed instead of being
    /// batched onto a request that never left this node (#858).
    pub fn mark_discovery_unsent(&mut self, destination: &AddressHash) {
        if let Some(inflight) = self.discovery.get_mut(destination) {
            inflight.engaged = false;
            inflight.retry_ready = true;
        }
    }

    pub fn rollback_admission(&mut self, request: &PathRequest, on_iface: AddressHash) {
        let key = (request.destination, request.tag_bytes.clone());
        self.cache.remove(&key);
        let should_remove = self
            .discovery
            .get_mut(&request.destination)
            .is_some_and(|inflight| {
                if inflight.engaged {
                    return false;
                }
                inflight.requesting_ifaces.retain(|iface| *iface != on_iface);
                // Requesters batched onto the rejected one still wait.
                inflight.retry_ready = true;
                inflight.requesting_ifaces.is_empty()
            });
        if should_remove {
            if let Some(inflight) = self.discovery.remove(&request.destination) {
                self.decrement_pending_recursive_count(inflight.outbound_iface);
            }
        }
    }
}
