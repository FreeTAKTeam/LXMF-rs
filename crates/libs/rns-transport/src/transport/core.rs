use super::jobs::manage_transport;
use super::*;

const TRANSPORT_EVENT_CHANNEL_CAPACITY: usize = 1024;

impl Transport {
    pub fn new(config: TransportConfig) -> Self {
        let (announce_tx, _) = tokio::sync::broadcast::channel(TRANSPORT_EVENT_CHANNEL_CAPACITY);
        let (link_in_event_tx, _) =
            tokio::sync::broadcast::channel(TRANSPORT_EVENT_CHANNEL_CAPACITY);
        let (link_out_event_tx, _) =
            tokio::sync::broadcast::channel(TRANSPORT_EVENT_CHANNEL_CAPACITY);
        let (received_data_tx, _) =
            tokio::sync::broadcast::channel(TRANSPORT_EVENT_CHANNEL_CAPACITY);
        let (received_data_with_proof_tx, _) =
            tokio::sync::broadcast::channel(TRANSPORT_EVENT_CHANNEL_CAPACITY);
        let (iface_messages_tx, _) =
            tokio::sync::broadcast::channel(TRANSPORT_EVENT_CHANNEL_CAPACITY);
        let (resource_events_tx, _) =
            tokio::sync::broadcast::channel(TRANSPORT_EVENT_CHANNEL_CAPACITY);

        let iface_manager = InterfaceManager::new(128);

        let rx_receiver = iface_manager.receiver();
        let packet_signals = iface_manager.packet_signals();

        let iface_manager = Arc::new(Mutex::new(iface_manager));

        let announce_cache_capacity = config.announce_cache_capacity;
        let announce_retry_limit = config.announce_retry_limit;
        let announce_queue_len = config.announce_queue_len;
        let announce_cap = config.announce_cap;
        let path_request_timeout_secs = config.path_request_timeout_secs;
        let link_proof_timeout_secs =
            config.link_proof_timeout_secs.unwrap_or(link_table::UNKNOWN_DISTANCE_PROOF_WAIT_SECS);
        let link_idle_timeout_secs = config.link_idle_timeout_secs;
        let resource_retry_interval_secs = config.resource_retry_interval_secs;
        let resource_retry_limit = config.resource_retry_limit;
        let ratchet_store = config.ratchet_store_path.as_ref().map(|path| {
            let mut store = RatchetStore::new(path.clone());
            store.clean_expired(now_secs());
            store
        });

        // RNS 1.6 path requests always carry the requester's transport id,
        // which the stamped form needs in front of the tag.
        let transport_id = Some(*config.identity.address_hash());
        let mut path_requests = PathRequests::new(
            config.name.as_str(),
            transport_id,
            announce_queue_len,
            announce_cap,
            path_request_timeout_secs,
        );
        path_requests.set_stamp_settings(config.path_request_stamps);

        let path_request_dest = create_path_request_destination().desc.address_hash;
        let tunnel_synthesize_dest = create_tunnel_synthesize_destination().desc.address_hash;
        let inbound_queues = Arc::new(InboundQueues::new(config.inbound_queue_limits));

        let cancel = CancellationToken::new();
        let name = config.name.clone();
        let lazy_destinations =
            Arc::new(std::sync::Mutex::new(lazy_destinations::LazyDestinationState::new()));
        let handler = Arc::new(Mutex::new(TransportHandler {
            config,
            iface_manager: iface_manager.clone(),
            announce_table: AnnounceTable::new(announce_cache_capacity, announce_retry_limit),
            link_table: LinkTable::new(
                Duration::from_secs(link_proof_timeout_secs),
                Duration::from_secs(link_idle_timeout_secs),
            ),
            path_table: PathTable::new(),
            single_in_destinations: HashMap::new(),
            single_in_destination_app_data: HashMap::new(),
            lazy_destinations: lazy_destinations.clone(),
            single_out_destinations: HashMap::new(),
            announced_link_costs: HashMap::new(),
            single_out_destinations_removed_total: 0,
            blackholed_identities: HashMap::new(),
            announce_limits: AnnounceLimits::new(),
            packet_signal_cache: packet_signals,
            network_identity: None,
            discovery_enabled: false,
            out_links: HashMap::new(),
            in_links: HashMap::new(),
            packet_cache: Arc::new(Mutex::new(PacketCache::new())),
            inbound_queues,
            path_requests,
            announce_tx,
            link_in_event_tx: link_in_event_tx.clone(),
            received_data_tx: received_data_tx.clone(),
            received_data_with_proof_tx: received_data_with_proof_tx.clone(),
            ratchet_store,
            resource_manager: ResourceManager::new_with_config(
                Duration::from_secs(resource_retry_interval_secs),
                resource_retry_limit,
            ),
            resource_response_packets: Vec::new(),
            resource_events_tx: resource_events_tx.clone(),
            fixed_dest_path_requests: path_request_dest,
            fixed_dest_tunnel_synthesize: tunnel_synthesize_dest,
            tunnel_table: TunnelTable::new(),
            unicast_udp_ifaces: HashMap::new(),
            multicast_peer_routings: HashMap::new(),
            cancel: cancel.clone(),
            receipt_handler: None,
        }));
        lazy_destinations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_handler_weak(Arc::downgrade(&handler));

        {
            let handler = handler.clone();
            tokio::spawn(manage_transport(handler, rx_receiver, iface_messages_tx.clone()))
        };
        fn spawn_link_data_forwarder(
            mut link_rx: broadcast::Receiver<LinkEventData>,
            received_data_tx: broadcast::Sender<ReceivedData>,
            received_data_with_proof_tx: broadcast::Sender<ReceivedDataWithProof>,
        ) {
            tokio::spawn(async move {
                loop {
                    match link_rx.recv().await {
                        Ok(event) => {
                            if let LinkEvent::Data(payload) = event.event {
                                log::trace!(
                                    "[tp-diag] received_data_forward link_id=/{}// peer=/{}// ctx={:02x} len={}",
                                    event.id,
                                    event.address_hash,
                                    payload.context() as u8,
                                    payload.len()
                                );
                                let received = ReceivedData {
                                    destination: event.id,
                                    data: PacketDataBuffer::new_from_slice(payload.as_slice()),
                                    payload_mode: ReceivedPayloadMode::FullWire,
                                    ratchet_used: false,
                                    context: Some(payload.context()),
                                    request_id: payload.request_id(),
                                    hops: None,
                                    interface: None,
                                    signal: event.signal,
                                };
                                let proof_consumer = received_data_with_proof_tx
                                    .send(ReceivedDataWithProof {
                                        received: received.clone(),
                                        proof: None,
                                    })
                                    .is_ok();
                                if received_data_tx.send(received).is_err() && !proof_consumer {
                                    log::trace!(
                                        "[tp-diag] received data has no active subscribers link_id=/{}//",
                                        event.id
                                    );
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    }
                }
            });
        }
        {
            spawn_link_data_forwarder(
                link_in_event_tx.subscribe(),
                received_data_tx.clone(),
                received_data_with_proof_tx.clone(),
            );
            spawn_link_data_forwarder(
                link_out_event_tx.subscribe(),
                received_data_tx.clone(),
                received_data_with_proof_tx.clone(),
            );
        }

        Self {
            name,
            iface_manager,
            link_in_event_tx,
            link_out_event_tx,
            received_data_tx,
            received_data_with_proof_tx,
            iface_messages_tx,
            resource_events_tx,
            handler,
            lazy_destinations,
            path_table_persistence: super::reticulum_path_store::PathTablePersistence::default(),
            cancel,
        }
    }

    /// Configures a bounded, non-blocking resolver for cold local destinations.
    pub fn set_destination_resolver(
        &self,
        resolver: Arc<dyn DestinationResolver>,
        config: LazyDestinationConfig,
    ) {
        self.lazy_destinations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_resolver(resolver, config);
    }

    /// Returns a point-in-time snapshot of lazy destination residency and counters.
    pub fn lazy_destination_stats(&self) -> LazyDestinationStats {
        let (live_pinned, live_in_links) = match self.handler.try_lock() {
            Ok(handler) => {
                (Some(handler.single_in_destinations.len()), Some(handler.in_links.len()))
            }
            Err(_) => (None, None),
        };
        self.lazy_destinations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stats(live_pinned, live_in_links)
    }

    pub async fn outbound(&self, packet: &Packet) {
        let decision = {
            let handler = self.handler.lock().await;
            super::path::route_outbound_packet(
                &handler.path_table,
                packet,
                handler.config.connected_to_shared_instance,
            )
        };
        let packet = decision.packet;
        let maybe_iface = decision.next_iface;
        let destination = packet.destination;

        if let Some(iface) = maybe_iface {
            self.send_direct(iface, packet).await;
            log::trace!("Sent outbound packet to {}", iface);
        } else {
            let handler = self.handler.lock().await;
            if handler.config.broadcast {
                handler.send(TxMessage { tx_type: TxMessageType::Broadcast(None), packet }).await;
            } else {
                log::trace!("tp({}): no route for outbound packet dst={}", self.name, destination);
            }
        }
    }

    pub fn iface_manager(&self) -> Arc<Mutex<InterfaceManager>> {
        self.iface_manager.clone()
    }

    pub async fn stop_interface(&self, address: AddressHash) -> bool {
        let routing = { self.handler.lock().await.multicast_peer_routings.remove(&address) };

        let virtual_ifaces = match routing {
            Some(routing) => {
                let virtual_ifaces = routing.lock().await.hashes();
                self.handler
                    .lock()
                    .await
                    .unicast_udp_ifaces
                    .retain(|_, (iface, _)| !virtual_ifaces.contains(iface));
                Some(virtual_ifaces)
            }
            None => None,
        };

        let Some(virtual_ifaces) = virtual_ifaces else {
            let peer_routings = {
                let mut handler = self.handler.lock().await;
                let stale_peer = handler
                    .unicast_udp_ifaces
                    .iter()
                    .find_map(|(peer, (iface, _))| (*iface == address).then_some(*peer));
                stale_peer.map(|peer| {
                    handler.unicast_udp_ifaces.remove(&peer);
                    handler.multicast_peer_routings.values().cloned().collect::<Vec<_>>()
                })
            };
            let Some(peer_routings) = peer_routings else {
                return self.iface_manager.lock().await.stop_interface(address);
            };
            for routing in peer_routings {
                let _ = routing.lock().await.remove_by_hash(&address);
            }
            return self.iface_manager.lock().await.stop_interface(address);
        };

        let mut manager = self.iface_manager.lock().await;
        let mut stopped = manager.stop_interface(address);
        for iface in virtual_ifaces {
            stopped |= manager.stop_interface(iface);
        }
        stopped
    }

    pub async fn set_connected_to_shared_instance(&self, connected: bool) {
        self.handler.lock().await.config.set_connected_to_shared_instance(connected);
    }

    pub async fn connected_to_shared_instance(&self) -> bool {
        self.handler.lock().await.config.connected_to_shared_instance
    }

    /// Commit attached-client mode before releasing an owned worker's start
    /// gate. A closed gate or already-cancelled interface leaves mode unchanged.
    /// This contains no packet I/O, callbacks or await while holding the handler.
    pub async fn activate_shared_instance_interface(
        &self,
        activation: tokio::sync::oneshot::Sender<()>,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Result<(), crate::error::RnsError> {
        let mut handler = tokio::select! {
            _ = cancel.cancelled() => return Err(crate::error::RnsError::ConnectionError),
            handler = self.handler.lock() => handler,
        };
        if cancel.is_cancelled() {
            return Err(crate::error::RnsError::ConnectionError);
        }
        let previous = handler.config.connected_to_shared_instance;
        handler.config.set_connected_to_shared_instance(true);
        if activation.send(()).is_err() {
            handler.config.set_connected_to_shared_instance(previous);
            return Err(crate::error::RnsError::ConnectionError);
        }
        Ok(())
    }

    pub fn channel(&self, link_id: AddressHash) -> TransportChannel {
        TransportChannel { handler: self.handler.clone(), link_id }
    }

    pub fn iface_rx(&self) -> broadcast::Receiver<RxMessage> {
        self.iface_messages_tx.subscribe()
    }

    pub fn resource_events(&self) -> broadcast::Receiver<ResourceEvent> {
        self.resource_events_tx.subscribe()
    }

    pub async fn recv_announces(&self) -> broadcast::Receiver<AnnounceEvent> {
        self.handler.lock().await.announce_tx.subscribe()
    }

    /// The last accepted announce packet for `destination`, while cached.
    /// A caller that learns a destination after its announce arrived reads it
    /// here: path responses repeat that announce, and the path table drops
    /// repeats, so `recv_announces` would never report it again.
    pub async fn cached_announce(&self, destination: &AddressHash) -> Option<Packet> {
        let (cached, root) = {
            let handler = self.handler.lock().await;
            let table = &handler.announce_table;
            let root = table.storage_root().map(std::path::Path::to_path_buf);
            let cached = table.shared_cached_packet_for_destination(destination)?;
            (cached.at_live_row(&handler.path_table, destination), root)
        };
        cached.load(root.as_deref(), destination).await
    }

    pub async fn send_packet(&self, packet: Packet) {
        let mut handler = self.handler.lock().await;
        handler.send_packet(packet).await;
    }

    pub async fn send_packet_with_outcome(&self, packet: Packet) -> SendPacketOutcome {
        let mut handler = self.handler.lock().await;
        handler.send_packet_with_outcome(packet).await
    }

    pub async fn send_packet_with_trace(&self, packet: Packet) -> SendPacketTrace {
        let mut handler = self.handler.lock().await;
        handler.send_packet_with_trace(packet).await
    }

    /// Sends a packet and exposes its final hash before interface handoff.
    ///
    /// The observer runs after transport preparation, including encryption,
    /// and before dispatch. Applications can register the hash against their
    /// own message identifier here, then match it with
    /// [`DeliveryReceipt::packet_hash`]. If dispatch later fails, callers
    /// should remove the mapping after inspecting the returned trace.
    /// The observer must return promptly and must not synchronously re-enter
    /// this transport instance.
    pub async fn send_packet_observed_with_trace(
        &self,
        packet: Packet,
        observe_packet_hash: impl FnOnce(Hash),
    ) -> SendPacketTrace {
        let mut handler = self.handler.lock().await;
        handler.send_packet_observed_with_trace(packet, observe_packet_hash).await
    }

    pub async fn send_packet_broadcast_with_trace(&self, packet: Packet) -> SendPacketTrace {
        let mut handler = self.handler.lock().await;
        handler.send_packet_broadcast_with_trace(packet).await
    }

    pub async fn send_prepared_packet_broadcast_with_trace(
        &self,
        packet: Packet,
    ) -> SendPacketTrace {
        let packet_hash = packet.hash();
        let dispatch = self
            .iface_manager
            .lock()
            .await
            .send_with_announce_policy(
                crate::iface::TxMessage {
                    tx_type: crate::iface::TxMessageType::Broadcast(None),
                    packet,
                },
                None,
            )
            .await;
        let outcome = if dispatch.sent_ifaces > 0 || dispatch.queued_ifaces > 0 {
            SendPacketOutcome::SentBroadcast
        } else {
            SendPacketOutcome::DroppedNoRoute
        };
        SendPacketTrace::with_packet_hash(outcome, packet_hash, None, true, dispatch)
    }

    pub async fn send_announce(
        &self,
        destination: &Arc<Mutex<SingleInputDestination>>,
        app_data: Option<&[u8]>,
    ) {
        self.stamp_own_announce(destination, app_data).await;
        // Release the destination before taking the handler. Inbound work
        // locks the handler first and then a local destination (a path
        // request or Link request for it), so holding both in the other order
        // here deadlocks the transport when the two meet.
        let packet = {
            let mut destination = destination.lock().await;
            log::trace!(
                "[tp] announce_tx dst={} app_data_len={}",
                destination.desc.address_hash,
                app_data.map(|value| value.len()).unwrap_or(0)
            );
            destination.announce(OsRng, app_data).expect("valid announce packet")
        };
        let mut handler = self.handler.lock().await;
        handler.send_packet(packet).await;
    }

    pub async fn set_destination_announce_app_data(
        &self,
        destination: &Arc<Mutex<SingleInputDestination>>,
        app_data: Option<Vec<u8>>,
    ) {
        let address_hash = destination.lock().await.desc.address_hash;
        let mut handler = self.handler.lock().await;
        if let Some(app_data) = app_data {
            handler.single_in_destination_app_data.insert(address_hash, app_data);
        } else {
            handler.single_in_destination_app_data.remove(&address_hash);
        }
    }

    /// Installs the handler delivery proofs are reported to. Takes `&self`:
    /// the handler lives behind the transport's own lock, and a `Transport`
    /// is shared as an `Arc` by the time a client is ready to install one.
    pub async fn set_receipt_handler(&self, handler: Box<dyn ReceiptHandler>) {
        self.handler.lock().await.receipt_handler = Some(Arc::from(handler));
    }

    pub fn emit_receipt_for_test(&self, receipt: DeliveryReceipt) {
        let receipt_handler = match self.handler.try_lock() {
            Ok(handler) => handler.receipt_handler.clone(),
            Err(err) => {
                log::warn!("[transport] failed to read receipt handler for test receipt: {err}");
                None
            }
        };

        if let Some(handler) = receipt_handler {
            handler.on_receipt(&receipt);
        }
    }

    pub async fn handle_inbound_for_test(&self, packet: Packet) {
        let (receipt, receipt_handler) = {
            let handler = self.handler.lock().await;
            let receipt = match super::wire_receipt::validated_receipt_hash(&packet, &handler).await
            {
                Ok(receipt_hash) => receipt_hash.map(DeliveryReceipt::new),
                Err(err) => {
                    log::warn!("[transport] failed to validate inbound test receipt: {err:?}");
                    None
                }
            };
            let receipt_handler = handler.receipt_handler.clone();
            (receipt, receipt_handler)
        };

        if let (Some(receipt), Some(handler)) = (receipt, receipt_handler) {
            handler.on_receipt(&receipt);
        }
    }

    pub async fn send_broadcast(&self, packet: Packet, from_iface: Option<AddressHash>) {
        self.handler
            .lock()
            .await
            .send(TxMessage { tx_type: TxMessageType::Broadcast(from_iface), packet })
            .await;
    }

    pub async fn send_direct(&self, addr: AddressHash, packet: Packet) {
        self.handler
            .lock()
            .await
            .send(TxMessage { tx_type: TxMessageType::Direct(addr), packet })
            .await;
    }

    pub async fn synthesize_tunnel_on_interface(&self, iface: AddressHash) -> bool {
        let packet = {
            let mut handler = self.handler.lock().await;
            let interface_hash = handler.iface_manager.lock().await.full_hash(&iface);
            let Some(interface_hash) = interface_hash else {
                return false;
            };
            handler.tunnel_table.note_local_synthesis(iface);
            super::tunnels::synthesize_tunnel_packet(&handler.config.identity, interface_hash)
        };

        self.send_direct(iface, packet).await;
        true
    }
}
