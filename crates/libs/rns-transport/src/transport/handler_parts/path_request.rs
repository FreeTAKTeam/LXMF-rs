impl TransportHandler {
    pub(super) async fn send_recursive_path_request_with_modes(
        &self,
        message: TxMessage,
        allowed_modes: Option<&[InterfaceMode]>,
    ) -> TxDispatchTrace {
        let packet = message.packet.clone();
        self.packet_cache.lock().await.track_packet(&packet);
        let dispatch = self
            .iface_manager
            .lock()
            .await
            .relay_path_request(message, allowed_modes, self.path_requests.request_timeout())
            .await;
        self.remember_dispatched_outbound_packet(
            &mut *self.packet_cache.lock().await,
            &packet,
            &dispatch,
        );
        if dispatch.sent_ifaces > 0 {
            self.note_link_packet_sent(&packet).await;
        }
        dispatch
    }

    /// The interfaces that wait for a path to `destination`, now that there is
    /// one. Copies of their request that have not left yet need not leave.
    pub(super) async fn take_answered_requesters(
        &mut self,
        destination: &AddressHash,
    ) -> Vec<AddressHash> {
        let requesters = self.path_requests.take_discovery_requesters(destination);
        if !requesters.is_empty() {
            self.iface_manager.lock().await.forget_queued_path_requests(destination);
        }
        requesters
    }
}
