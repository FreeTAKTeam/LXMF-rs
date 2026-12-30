//! Answers path requests, for local destinations and in transit.

use super::*;

pub(in crate::transport) async fn handle_path_request<'a>(
    packet: &Packet,
    handler: &mut MutexGuard<'a, TransportHandler>,
    iface: AddressHash,
) {
    let manager = handler.iface_manager.clone();
    let cost = manager.lock().await.shared_config(&iface).and_then(|config| config.pr_cost);
    let decoded = handler.path_requests.decode_with_cost(packet.data.as_slice(), iface, cost);
    if let Some(request) = decoded {
        handle_decoded_path_request(request, handler, iface).await;
    }
}

pub(in crate::transport) async fn handle_decoded_path_request_local<'a>(
    dest: Arc<Mutex<SingleInputDestination>>,
    app_data: Option<Vec<u8>>,
    request: PathRequest,
    handler: &mut MutexGuard<'a, TransportHandler>,
    iface: AddressHash,
) {
    if !handler.path_requests.allow_local_response(
        &request.destination,
        request.requesting_transport,
        &request.tag_bytes,
        iface,
    ) {
        log::trace!(
            "tp({}): suppressing repeated local path response for {} on {}",
            handler.config.name,
            request.destination,
            iface
        );
        return;
    }

    let response = dest
        .lock()
        .await
        .path_response_with_tag(OsRng, app_data.as_deref(), Some(request.tag_bytes.as_slice()))
        .expect("valid path response");

    handler.send(TxMessage { tx_type: TxMessageType::Direct(iface), packet: response }).await;

    log::trace!("tp({}): send direct path response over {}", handler.config.name, iface);
}

pub(in crate::transport) async fn handle_decoded_path_request<'a>(
    request: PathRequest,
    handler: &mut MutexGuard<'a, TransportHandler>,
    iface: AddressHash,
) {
    if let Some((dest, app_data)) =
        handler.resident_in_destination_with_hit(&request.destination, true)
    {
        handle_decoded_path_request_local(dest, app_data, request, handler, iface).await;
        return;
    }

    let waiting = PendingLazyPacket::PathRequest { request: request.clone(), iface };
    if !defer_cold_lookup(handler, request.destination, waiting) {
        handle_decoded_path_request_transit(request, handler, iface).await;
    }
}

pub(in crate::transport) async fn handle_decoded_path_request_transit<'a>(
    request: PathRequest,
    handler: &mut MutexGuard<'a, TransportHandler>,
    iface: AddressHash,
) {
    if handler.config.transport_enabled {
        if let Some(entry) = handler.path_table.get(&request.destination) {
            let next_hop = entry.received_from;
            let learned_iface = entry.iface;
            let hops = entry.hops;

            if let Some(requestor_id) = request.requesting_transport {
                if requestor_id == next_hop {
                    log::trace!(
                        "tp({}): dropping circular path request from {}",
                        handler.config.name,
                        request.destination
                    );
                    return;
                }
            }

            let incoming_iface_mode = handler.iface_manager.lock().await.mode(&iface);
            // Reference parity (issue #516): Python Reticulum
            // `Transport.py` (~line 3044) suppresses a known-path
            // response when the request arrived on a MODE_ROAMING
            // interface and the known next hop is attached to that
            // same interface (`attached_interface == received_from`),
            // because roaming peers are expected to move and answering
            // would pin a stale route. Behavior here matches the
            // reference exactly; regression coverage lives in
            // `tests_parts/module_prelude.rs`
            // (`roaming_iface_suppresses_known_path_response_when_next_hop_is_same_iface`,
            // `roaming_iface_delays_known_path_response_when_next_hop_differs`,
            // `roaming_suppression_only_applies_to_roaming_mode`).
            if incoming_iface_mode == Some(InterfaceMode::Roaming) && learned_iface == iface {
                log::trace!(
                    "tp({}): suppressing roaming same-iface path response for {}",
                    handler.config.name,
                    request.destination
                );
                return;
            }

            if incoming_iface_mode == Some(InterfaceMode::Roaming) {
                handler.announce_table.add_response_with_extra_grace(
                    request.destination,
                    iface,
                    hops,
                    super::announce_table::PATH_RESPONSE_ROAMING_GRACE,
                );
            } else {
                handler.announce_table.add_response(request.destination, iface, hops);
            }

            log::trace!(
                "tp({}): scheduled remote path response to {} ({} hops) over {}",
                handler.config.name,
                request.destination,
                hops,
                iface
            );

            return;
        }
    }

    if handler.config.transport_enabled {
        let search = handler.iface_manager.lock().await.unknown_path_search(&iface);
        let Some(search) = search else {
            log::trace!(
                "tp({}): not searching for unknown path {} from non-discovery iface {}",
                handler.config.name,
                request.destination,
                iface
            );
            return;
        };
        let slowest_bitrate = handler.iface_manager.lock().await.lowest_interface_bitrate();
        handler
            .path_requests
            .set_request_timeout_lower_bound(medium_path_timeout_for_bitrate(slowest_bitrate));
        if let Some(packet) = handler.path_requests.relay(&request, Some(iface)) {
            let dispatch = handler
                .send_recursive_path_request_with_modes(
                    TxMessage { tx_type: TxMessageType::Broadcast(Some(iface)), packet },
                    search.mode_filter(),
                )
                .await;
            if dispatch.sent_ifaces == 0 && dispatch.queued_ifaces == 0 {
                handler.path_requests.mark_discovery_unsent(&request.destination);
            }
        }
    }
}
