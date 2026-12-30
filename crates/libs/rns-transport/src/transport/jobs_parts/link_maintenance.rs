use super::*;

#[allow(dead_code)]
pub(in crate::transport) async fn handle_check_links<'a>(
    mut handler: MutexGuard<'a, TransportHandler>,
) {
    let mut links_to_remove: Vec<AddressHash> = Vec::new();
    let mut closed_link_ids: Vec<AddressHash> = Vec::new();
    let mut pending_packets: Vec<Packet> = Vec::new();
    let mut direct_messages: Vec<TxMessage> = Vec::new();
    let mut closed_pending_destinations: Vec<AddressHash> = Vec::new();
    let mut rediscovery_requests: Vec<AddressHash> = Vec::new();
    let now = std::time::Instant::now();

    // Clean up input links
    let inbound = handler.in_links.iter().map(|(id, link)| (*id, link.clone())).collect::<Vec<_>>();
    for link_entry in inbound {
        let mut link = link_entry.1.lock().await;
        if let Some(iface) = link.ingress_iface() {
            for packet in link.poll_channel_timeouts(now) {
                direct_messages.push(TxMessage { tx_type: TxMessageType::Direct(iface), packet });
            }
        }
        match link.status() {
            LinkStatus::Closed => {
                links_to_remove.push(link_entry.0);
                closed_link_ids.push(*link.id());
            }
            LinkStatus::Pending | LinkStatus::Handshake => {
                if link.elapsed() > INTERVAL_INPUT_LINK_CLEANUP {
                    link.close_with_reason(LinkCloseReason::Timeout);
                    links_to_remove.push(link_entry.0);
                    closed_link_ids.push(*link.id());
                }
            }
            LinkStatus::Active | LinkStatus::Stale => {
                if let LinkWatchdogAction::SendTeardown(packet) = link.check_watchdog(false) {
                    if let Some(iface) = link.ingress_iface() {
                        direct_messages
                            .push(TxMessage { tx_type: TxMessageType::Direct(iface), packet });
                    }
                    links_to_remove.push(link_entry.0);
                    closed_link_ids.push(*link.id());
                }
            }
        }
        direct_messages.extend(super::super::requests::poll_request_cleanup(
            &mut handler,
            &mut link,
            now,
        ));
    }

    for addr in &links_to_remove {
        handler.remove_in_link(addr);
    }
    for link_id in &closed_link_ids {
        handler.resource_manager.remove_link_state(*link_id);
    }

    links_to_remove.clear();
    closed_link_ids.clear();

    let outbound =
        handler.out_links.iter().map(|(id, link)| (*id, link.clone())).collect::<Vec<_>>();
    for link_entry in outbound {
        let mut link = link_entry.1.lock().await;
        let mut remove_entry = false;
        if let Some(iface) = link.ingress_iface() {
            for packet in link.poll_channel_timeouts(now) {
                direct_messages.push(TxMessage { tx_type: TxMessageType::Direct(iface), packet });
            }
        }
        match link.status() {
            LinkStatus::Closed => {
                let destination = link.destination().address_hash;
                let rediscover_closed_pending =
                    !handler.config.transport_enabled && !link.was_activated();
                links_to_remove.push(link_entry.0);
                remove_entry = true;
                closed_link_ids.push(*link.id());
                if rediscover_closed_pending {
                    closed_pending_destinations.push(destination);
                }
            }
            LinkStatus::Active | LinkStatus::Stale => match link.check_watchdog(true) {
                LinkWatchdogAction::SendKeepAlive => {
                    if let Some(iface) = link.ingress_iface() {
                        direct_messages.push(TxMessage {
                            tx_type: TxMessageType::Direct(iface),
                            packet: link.keep_alive_packet(KEEP_ALIVE_REQUEST),
                        });
                    }
                }
                LinkWatchdogAction::SendTeardown(packet) => {
                    if let Some(iface) = link.ingress_iface() {
                        direct_messages
                            .push(TxMessage { tx_type: TxMessageType::Direct(iface), packet });
                    }
                    links_to_remove.push(link_entry.0);
                    remove_entry = true;
                    closed_link_ids.push(*link.id());
                }
                LinkWatchdogAction::None => {}
            },
            LinkStatus::Pending | LinkStatus::Handshake if link.establishment_timed_out(now) => {
                // `RNS.Link`'s watchdog: a link that never came up is closed
                // rather than requested forever, and a non-transport instance
                // expires the path it was tried on and asks for a fresh one.
                log::debug!(
                    "tp({}): link {} establishment timed out",
                    handler.config.name,
                    link.id()
                );
                let destination = link.destination().address_hash;
                link.close_with_reason(LinkCloseReason::Timeout);
                links_to_remove.push(link_entry.0);
                remove_entry = true;
                closed_link_ids.push(*link.id());
                if !handler.config.transport_enabled {
                    closed_pending_destinations.push(destination);
                }
            }
            LinkStatus::Pending => {
                if link.elapsed() > INTERVAL_OUTPUT_LINK_REPEAT {
                    log::warn!("tp({}): repeat link request {}", handler.config.name, link.id());
                    let destination = link.destination().address_hash;
                    let next_hop_mtu = match handler.path_table.next_hop_iface(&destination) {
                        Some(iface) => handler.iface_manager.lock().await.mtu(&iface),
                        None => None,
                    };
                    let packet = match next_hop_mtu {
                        Some(mtu) => link.request_with_mtu(mtu),
                        None => link.request(),
                    };
                    pending_packets.push(packet);
                }
            }
            LinkStatus::Handshake => {}
        }
        let current_id = *link.id();
        direct_messages.extend(super::super::requests::poll_request_cleanup(
            &mut handler,
            &mut link,
            now,
        ));
        if !remove_entry {
            handler.out_links.sync_id(link_entry.0, current_id);
        }
    }

    for addr in &links_to_remove {
        handler.out_links.remove_by_dest(addr);
    }
    for link_id in &closed_link_ids {
        handler.resource_manager.remove_link_state(*link_id);
    }
    super::super::resource_wire::publish_resource_events(&mut handler).await;
    closed_pending_destinations.sort();
    closed_pending_destinations.dedup();
    for destination in closed_pending_destinations {
        if handler.path_table.expire_path(&destination) {
            log::debug!(
                "tp({}): expired path to {} after pending link never activated",
                handler.config.name,
                destination
            );
        }
        if !handler.config.connected_to_shared_instance
            && !handler.path_requests.outgoing_request_recently_sent(
                &destination,
                now.into(),
                PATH_REQUEST_MI,
            )
        {
            rediscovery_requests.push(destination);
        }
    }

    for packet in pending_packets {
        handler.send_packet(packet).await;
    }
    rediscovery_requests.sort();
    rediscovery_requests.dedup();
    for destination in rediscovery_requests {
        log::debug!(
            "tp({}): trying to rediscover path for {} since a pending link never activated",
            handler.config.name,
            destination
        );
        handler.request_path(&destination, None, None).await;
    }
    for message in direct_messages {
        handler.send(message).await;
    }
}
