impl InterfaceManager {
    pub fn receiver(&self) -> Arc<tokio::sync::Mutex<InterfaceRxReceiver>> {
        self.rx_recv.clone()
    }

    pub fn cleanup(&mut self) {
        self.ifaces.retain(|iface| !iface.stop.is_cancelled());
        let active = self.interface_hashes();
        self.worker_tasks.retain(|address, task| active.contains(address) && !task.is_finished());
    }

    fn interface_tree_hashes(
        &self,
        address: AddressHash,
    ) -> std::collections::HashSet<AddressHash> {
        let mut tree = std::collections::HashSet::from([address]);
        loop {
            let previous_len = tree.len();
            for iface in &self.ifaces {
                if iface.parent.is_some_and(|parent| tree.contains(&parent)) {
                    tree.insert(iface.address);
                }
            }
            if tree.len() == previous_len {
                return tree;
            }
        }
    }

    /// Take worker handles before cancellation so a caller can confirm the
    /// listener and any accepted children have released their resources. This
    /// does not fence new children; retirement uses `retire_worker_tree`.
    pub fn take_worker_tree(&mut self, address: AddressHash) -> Vec<tokio::task::JoinHandle<()>> {
        self.interface_tree_hashes(address)
            .into_iter()
            .filter_map(|address| self.worker_tasks.remove(&address))
            .collect()
    }

    /// Close child admission and take every existing worker under one manager borrow.
    /// The caller must still perform Transport cleanup, even if another manager
    /// operation garbage-collects the cancelled registrations before it runs.
    pub fn retire_worker_tree(&mut self, address: AddressHash) -> Vec<tokio::task::JoinHandle<()>> {
        let tree = self.interface_tree_hashes(address);
        for iface in &self.ifaces {
            if tree.contains(&iface.address) {
                iface.stop.cancel();
            }
        }
        tree.into_iter().filter_map(|address| self.worker_tasks.remove(&address)).collect()
    }

    pub fn stop_interface(&mut self, address: AddressHash) -> bool {
        let tree = self.interface_tree_hashes(address);
        let mut stopped = false;
        for iface in &self.ifaces {
            if tree.contains(&iface.address) {
                iface.stop.cancel();
                stopped = true;
            }
        }
        self.cleanup();
        for address in tree {
            self.worker_tasks.remove(&address);
        }
        stopped
    }

    pub fn lowest_interface_bitrate(&self) -> Option<u64> {
        self.ifaces
            .iter()
            .filter(|iface| !iface.stop.is_cancelled() && iface.online.load(Ordering::Acquire))
            .map(|iface| iface.announce_bitrate_bps)
            .filter(|bitrate| *bitrate > 0)
            .min()
    }

    /// Drops every pending announce and returns the number removed.
    pub fn drop_announce_queues(&mut self) -> usize {
        self.ifaces
            .iter_mut()
            .map(|iface| {
                let dropped = iface.announce_queue.len();
                iface.announce_queue.clear();
                release_sparse_announce_capacity(&mut iface.announce_queue);
                dropped
            })
            .sum()
    }

    /// Summed announce-queue buffers across interfaces (issue #709 metrics).
    /// One broadcast is shared by every queue it landed in, so each distinct
    /// message allocation (message plus the two `Arc` counters) counts once.
    pub fn announce_queue_memory(&self) -> AnnounceQueueMemory {
        let mut memory = AnnounceQueueMemory::default();
        let mut messages = std::collections::HashSet::new();
        for iface in &self.ifaces {
            let queue = &iface.announce_queue;
            memory.entries += queue.len();
            memory.capacity += queue.capacity();
            messages.extend(queue.iter().map(|entry| Arc::as_ptr(&entry.message)));
        }
        let message_alloc = std::mem::size_of::<TxMessage>() + 2 * std::mem::size_of::<usize>();
        memory.estimated_bytes = memory.capacity * std::mem::size_of::<QueuedAnnounce>()
            + messages.len() * message_alloc;
        memory
    }

    pub fn policy(&self, address: &AddressHash) -> Option<InterfacePolicy> {
        self.ifaces
            .iter()
            .find(|i| i.address == *address)
            .map(|iface| InterfacePolicy { mode: iface.mode, gravity: iface.gravity })
    }

    pub fn interface_hashes(&self) -> std::collections::HashSet<AddressHash> {
        self.ifaces.iter().map(|iface| iface.address).collect()
    }

    pub fn online(&self, address: &AddressHash) -> Option<bool> {
        self.ifaces
            .iter()
            .find(|iface| iface.address == *address)
            .map(|iface| !iface.stop.is_cancelled() && iface.online.load(Ordering::Acquire))
    }

    pub fn display_name(&self, address: &AddressHash) -> Option<&str> {
        self.ifaces
            .iter()
            .find(|iface| iface.address == *address)
            .and_then(|iface| iface.display_name.as_deref())
    }

    pub fn set_display_name(&mut self, address: AddressHash, display_name: Option<String>) -> bool {
        let mut updated = false;
        for iface in &mut self.ifaces {
            if iface.address == address || iface.parent == Some(address) {
                iface.display_name = display_name.clone();
                updated |= iface.address == address;
            }
        }
        updated
    }

    pub fn tcp_client_path_table_metadata(
        &self,
        address: &AddressHash,
    ) -> Option<&TcpClientPathTableMetadata> {
        self.ifaces
            .iter()
            .find(|iface| iface.address == *address)
            .and_then(|iface| iface.tcp_client_path_table_metadata.as_ref())
    }

    pub fn set_tcp_client_path_table_metadata(
        &mut self,
        address: AddressHash,
        metadata: Option<TcpClientPathTableMetadata>,
    ) -> bool {
        let Some(iface) = self.ifaces.iter_mut().find(|iface| iface.address == address) else {
            return false;
        };
        iface.tcp_client_path_table_metadata = metadata;
        true
    }

    pub fn is_shared_instance(&self, address: &AddressHash) -> bool {
        self.ifaces
            .iter()
            .find(|iface| iface.address == *address)
            .is_some_and(|iface| iface.is_shared_instance)
    }

    /// Returns whether `address` is a client interface spawned by a local
    /// shared-instance parent.
    ///
    /// The child relationship is the authority here. A child copying the
    /// parent's `is_shared_instance` bit is not enough: Python Reticulum
    /// distinguishes the shared-instance interface itself from the
    /// `LocalClientInterface` objects attached to it, and announce handling
    /// uses the latter classification for immediate local-client behavior.
    pub fn is_local_client_interface(&self, address: &AddressHash) -> bool {
        let Some(iface) = self.ifaces.iter().find(|iface| iface.address == *address) else {
            return false;
        };
        let Some(parent) = iface.parent else {
            return false;
        };
        self.ifaces
            .iter()
            .find(|candidate| candidate.address == parent)
            .is_some_and(|candidate| candidate.is_shared_instance)
    }

    /// Snapshot active local-client children without holding the manager lock
    /// across the subsequent packet sends.
    pub fn local_client_interfaces(&self) -> Vec<AddressHash> {
        self.ifaces
            .iter()
            .filter(|iface| !iface.stop.is_cancelled())
            .filter(|iface| self.is_local_client_interface(&iface.address))
            .map(|iface| iface.address)
            .collect()
    }

    pub fn gravity(&self, address: &AddressHash) -> Option<i64> {
        self.ifaces.iter().find(|i| i.address == *address).map(|i| i.gravity)
    }

    /// Update live policy throughout the registered subtree. Existing paths
    /// are reconsidered only when the normal routing owner handles an announce.
    pub fn set_gravity(&mut self, address: AddressHash, gravity: i64) -> bool {
        if !self.ifaces.iter().any(|iface| iface.address == address) {
            return false;
        }
        let tree = self.interface_tree_hashes(address);
        for iface in &mut self.ifaces {
            if tree.contains(&iface.address) {
                iface.gravity = gravity;
            }
        }
        true
    }

    pub fn set_shared_instance(&mut self, address: AddressHash, enabled: bool) -> bool {
        let mut updated = false;
        for iface in &mut self.ifaces {
            if iface.address == address || iface.parent == Some(address) {
                iface.is_shared_instance = enabled;
                updated |= iface.address == address;
            }
        }
        updated
    }

    /// Stop sending this interface the second copy of each announce.
    ///
    /// Python repeats an announce after five seconds unless it hears a
    /// neighbour pass it on, which covers loss on a shared medium. A client
    /// on its own TCP stream already has the first copy, and an end device
    /// never passes it on, so it would get every announce twice. Announces
    /// first sent before this call are still repeated: a client that has just
    /// reconnected missed that copy.
    pub(crate) fn set_skip_repeat_announces(&mut self, address: AddressHash) {
        if let Some(iface) = self.ifaces.iter_mut().find(|iface| iface.address == address) {
            iface.skip_repeat_announces_since = Some(Instant::now());
        }
    }

    /// Also reaches the virtual children that copied this config when they were
    /// registered. Announce policy is read off whichever interface the path
    /// table recorded as the next hop, and for a discovered peer that is the
    /// child, so stopping at the host would leave the peer on the old policy
    /// until it was recreated.
    pub fn set_shared_config(
        &mut self,
        address: AddressHash,
        shared_config: InterfaceSharedConfig,
    ) -> bool {
        match self.try_set_shared_config(address, shared_config) {
            Ok(updated) => updated,
            Err(error) => {
                log::warn!("rejecting shared configuration for interface {address}: {error}");
                false
            }
        }
    }

    /// Apply a shared configuration while exposing invalid IFAC material to
    /// callers that need to report the exact startup or hot-apply failure.
    pub fn try_set_shared_config(
        &mut self,
        address: AddressHash,
        shared_config: InterfaceSharedConfig,
    ) -> Result<bool, crate::error::RnsError> {
        let default_size_bytes = self
            .ifaces
            .iter()
            .find(|iface| iface.address == address)
            .map_or(DEFAULT_IFAC_SIZE_BYTES, |iface| iface.ifac_default_size_bytes);
        let ifac_context = shared_config.ifac_context_with_default_size(default_size_bytes)?;
        // Virtual children share their parent's lock. Acquire each distinct
        // state once, in interface order, before publishing anything. The
        // manager lock serializes configuration writers; packet codecs take
        // only one state lock. No await or external call occurs under guards.
        let mut states: Vec<(IfacState, bool)> = Vec::new();
        for iface in &self.ifaces {
            if (iface.address == address || iface.parent == Some(address))
                && !states.iter().any(|(state, _)| Arc::ptr_eq(state, &iface.ifac_state))
            {
                states.push((
                    iface.ifac_state.clone(),
                    iface.address == address || iface.inherit_ifac,
                ));
            }
        }
        let mut guards = states
            .iter()
            .map(|(state, _)| state.write().map_err(|_| crate::error::RnsError::ConnectionError))
            .collect::<Result<Vec<_>, _>>()?;
        for (guard, (_, inherit_ifac)) in guards.iter_mut().zip(&states) {
            **guard = if *inherit_ifac { ifac_context.clone() } else { None };
        }
        let mut updated = false;
        for iface in &mut self.ifaces {
            if iface.address == address || iface.parent == Some(address) {
                let inherit_ifac = iface.address == address || iface.inherit_ifac;
                iface.shared_config = if inherit_ifac {
                    shared_config.clone()
                } else {
                    shared_config_without_ifac(&shared_config)
                };
                updated |= iface.address == address;
            }
        }
        Ok(updated)
    }

    pub fn detach_interfaces(&mut self) -> usize {
        let detached = self.ifaces.len();
        for interface in &self.ifaces {
            interface.stop.cancel();
        }
        self.cleanup();
        detached
    }

    pub fn prioritize_interfaces(&mut self) {
        self.ifaces.sort_by_key(|iface| std::cmp::Reverse(iface.announce_bitrate_bps));
    }
}

fn shared_config_without_ifac(shared_config: &InterfaceSharedConfig) -> InterfaceSharedConfig {
    let mut child_config = shared_config.clone();
    child_config.ifac_size = None;
    child_config.network_name = None;
    child_config.passphrase = None;
    child_config
}
