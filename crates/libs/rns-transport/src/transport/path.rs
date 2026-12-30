use super::lazy_destinations::{defer_cold_lookup, PendingLazyPacket};
use super::path_timing::routed_link_proof_wait;
use super::*;
use crate::destination::link::clamp_link_request_signalling_mtu;
use crate::iface::InterfaceMode;
use crate::packet::{DestinationType, Header, HeaderType, PacketType, PropagationType};

mod requests;
pub(super) use requests::{
    handle_decoded_path_request, handle_decoded_path_request_local,
    handle_decoded_path_request_transit, handle_path_request,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RouteDecision {
    pub packet: Packet,
    pub next_iface: Option<AddressHash>,
}

pub(super) fn route_inbound_packet(
    path_table: &PathTable,
    original_packet: &Packet,
    lookup: Option<AddressHash>,
) -> RouteDecision {
    let lookup = lookup.unwrap_or(original_packet.destination);

    let Some(entry) = path_table.get(&lookup) else {
        return RouteDecision { packet: original_packet.clone(), next_iface: None };
    };

    // Centralized direct-hop criterion (issue #515): see
    // `PathEntry::is_direct` for the full invariant and its dependency on
    // `apply_receive_hop_increment` in transport/jobs.rs.
    // A shared-instance client contributes an extra local hop to the stored
    // distance. The final network peer is still direct when the selected
    // next-hop identity is the destination itself, so it must receive Type 1.
    let is_direct_hop = entry.is_direct() || entry.received_from == lookup;
    let packet = if is_direct_hop {
        Packet {
            header: Header {
                ifac_flag: original_packet.header.ifac_flag,
                header_type: HeaderType::Type1,
                context_flag: original_packet.header.context_flag,
                propagation_type: PropagationType::Broadcast,
                destination_type: original_packet.header.destination_type,
                packet_type: original_packet.header.packet_type,
                hops: original_packet.header.hops,
            },
            ifac: None,
            destination: original_packet.destination,
            transport: None,
            context: original_packet.context,
            data: original_packet.data.clone(),
        }
    } else {
        Packet {
            header: Header {
                ifac_flag: original_packet.header.ifac_flag,
                header_type: HeaderType::Type2,
                context_flag: original_packet.header.context_flag,
                propagation_type: PropagationType::Transport,
                destination_type: original_packet.header.destination_type,
                packet_type: original_packet.header.packet_type,
                hops: original_packet.header.hops,
            },
            ifac: None,
            destination: original_packet.destination,
            transport: Some(entry.received_from),
            context: original_packet.context,
            data: original_packet.data.clone(),
        }
    };

    RouteDecision { packet, next_iface: Some(entry.iface) }
}

pub(super) fn route_outbound_packet(
    path_table: &PathTable,
    original_packet: &Packet,
    connected_to_shared_instance: bool,
) -> RouteDecision {
    if original_packet.header.header_type == HeaderType::Type2 {
        return RouteDecision { packet: original_packet.clone(), next_iface: None };
    }

    if original_packet.header.packet_type == PacketType::Announce {
        return RouteDecision { packet: original_packet.clone(), next_iface: None };
    }

    if original_packet.header.destination_type == DestinationType::Plain
        || original_packet.header.destination_type == DestinationType::Group
    {
        return RouteDecision { packet: original_packet.clone(), next_iface: None };
    }

    let Some(entry) = path_table.get(&original_packet.destination) else {
        return RouteDecision { packet: original_packet.clone(), next_iface: None };
    };

    // Centralized `Transport.outbound()` header rule (issue #515): see
    // `PathEntry::type1_eligible` for the full reference-parity rule and
    // why `received_from` deliberately doesn't factor into it.
    let type1_eligible = entry.type1_eligible(connected_to_shared_instance);

    if type1_eligible {
        return RouteDecision { packet: original_packet.clone(), next_iface: Some(entry.iface) };
    }

    RouteDecision {
        packet: Packet {
            header: Header {
                ifac_flag: original_packet.header.ifac_flag,
                header_type: HeaderType::Type2,
                context_flag: original_packet.header.context_flag,
                propagation_type: PropagationType::Transport,
                destination_type: original_packet.header.destination_type,
                packet_type: original_packet.header.packet_type,
                hops: original_packet.header.hops,
            },
            ifac: original_packet.ifac,
            destination: original_packet.destination,
            transport: Some(entry.received_from),
            context: original_packet.context,
            data: original_packet.data.clone(),
        },
        next_iface: Some(entry.iface),
    }
}

async fn send_to_next_hop_with_policy<'a>(
    packet: &Packet,
    handler: &MutexGuard<'a, TransportHandler>,
    lookup: Option<AddressHash>,
    allow_when_transport_disabled: bool,
) -> bool {
    if !handler.config.transport_enabled && !allow_when_transport_disabled {
        log::debug!(
            "[tp-diag] forward_next_hop_skip node={} dst={} reason=transport_disabled",
            handler.config.name,
            packet.destination
        );
        return false;
    }

    let decision = route_inbound_packet(&handler.path_table, packet, lookup);
    let packet = decision.packet;
    let maybe_iface = decision.next_iface;

    if let Some(iface) = maybe_iface {
        log::debug!(
            "[tp-diag] forward_next_hop node={} dst={} lookup={} out={} iface={}",
            handler.config.name,
            packet.destination,
            lookup.map(|value| value.to_string()).unwrap_or_else(|| "-".to_string()),
            packet,
            iface
        );
        handler.send(TxMessage { tx_type: TxMessageType::Direct(iface), packet }).await;
    } else {
        log::debug!(
            "[tp-diag] forward_next_hop_miss node={} dst={} lookup={}",
            handler.config.name,
            packet.destination,
            lookup.map(|value| value.to_string()).unwrap_or_else(|| "-".to_string())
        );
    }

    maybe_iface.is_some()
}

pub(super) async fn handle_fixed_destinations<'a>(
    packet: &Packet,
    handler: &mut MutexGuard<'a, TransportHandler>,
    iface: AddressHash,
    path_request: Option<PathRequest>,
) -> bool {
    if packet.destination == handler.fixed_dest_path_requests {
        if let Some(request) = path_request {
            handle_decoded_path_request(request, handler, iface).await;
        } else {
            handle_path_request(packet, handler, iface).await;
        }
        true
    } else if packet.destination == handler.fixed_dest_tunnel_synthesize {
        super::tunnels::handle_tunnel_synthesize_packet(packet, handler, iface).await;
        true
    } else {
        false
    }
}

pub(super) async fn handle_link_request_as_destination<'a>(
    destination: Arc<Mutex<SingleInputDestination>>,
    packet: &Packet,
    iface: AddressHash,
    handler: &mut MutexGuard<'a, TransportHandler>,
) {
    let mut destination = destination.lock().await;
    match destination.handle_packet(packet) {
        DestinationHandleStatus::LinkProof => {
            let link_id = LinkId::from(packet);
            if !handler.in_links.contains_key(&link_id) && handler.admits_link_request(packet) {
                log::trace!("tp({}): send proof to {}", handler.config.name, packet.destination);

                // The proof confirms this MTU and every send on the link is
                // sized by it, so it is capped at what the ingress interface
                // carries, as the reference does for a local destination.
                let mut request = packet.clone();
                if let Some(mtu) = handler.iface_manager.lock().await.mtu(&iface) {
                    clamp_link_request_signalling_mtu(&mut request, mtu);
                }
                let link = Link::new_from_request(
                    &request,
                    destination.sign_key().clone(),
                    destination.desc,
                    handler.link_in_event_tx.clone(),
                );

                if let Ok(mut link) = link {
                    link.set_ingress_iface(iface);
                    link.follow_proof_policy(&destination.proof_policy);
                    link.set_max_request_size(destination.max_request_size());
                    log::trace!(
                        "[tp] link_proof_tx dst={} link_id={}",
                        packet.destination,
                        link.id()
                    );
                    // Link-request proofs must go back over the interface that delivered
                    // the request so multi-hop requestors can activate the link.
                    handler
                        .send(TxMessage {
                            tx_type: TxMessageType::Direct(iface),
                            packet: link.prove(),
                        })
                        .await;

                    let saved_link_id = *link.id();
                    let dest_hash = link.destination().address_hash;
                    log::debug!(
                        "tp({}): save input link {} for destination {}",
                        handler.config.name,
                        saved_link_id,
                        dest_hash
                    );

                    handler.insert_in_link(saved_link_id, Arc::new(Mutex::new(link)), dest_hash);
                }
            }
        }
        DestinationHandleStatus::None => {}
    }
}

pub(super) async fn handle_link_request_as_intermediate<'a>(
    received_from: AddressHash,
    next_hop: AddressHash,
    next_hop_iface: AddressHash,
    packet: &Packet,
    handler: &mut MutexGuard<'a, TransportHandler>,
) {
    let from_local_client =
        handler.iface_manager.lock().await.is_local_client_interface(&received_from);
    if !handler.config.transport_enabled && !from_local_client {
        log::debug!(
            "[tp-diag] link_request_intermediate_skip node={} dst={} from_iface={} reason=transport_disabled",
            handler.config.name,
            packet.destination,
            received_from
        );
        return;
    }
    log::debug!(
        "[tp-diag] link_request_intermediate node={} dst={} from_iface={} next_hop={} next_iface={} packet={}",
        handler.config.name,
        packet.destination,
        received_from,
        next_hop,
        next_hop_iface,
        packet
    );
    let mut packet = packet.clone();
    clamp_forwarded_link_request_mtu(&mut packet, handler, received_from, next_hop_iface).await;
    let remaining_hops = handler.path_table.hops_to(&packet.destination);
    handler.link_table.add(
        &packet,
        packet.destination,
        received_from,
        next_hop,
        next_hop_iface,
        remaining_hops,
    );
    if handler.config.link_proof_timeout_secs.is_none() {
        let pacing = handler.iface_manager.lock().await.announce_pacing(&next_hop_iface);
        let bitrate = pacing.map_or(0, |(bitrate, _)| bitrate);
        handler.link_table.limit_proof_wait(
            &LinkId::from(&packet),
            routed_link_proof_wait(remaining_hops, bitrate),
        );
    }

    send_to_next_hop_with_policy(&packet, handler, None, from_local_client).await;
}

async fn clamp_forwarded_link_request_mtu<'a>(
    packet: &mut Packet,
    handler: &MutexGuard<'a, TransportHandler>,
    received_from: AddressHash,
    next_hop_iface: AddressHash,
) {
    if packet.header.packet_type != PacketType::LinkRequest {
        return;
    }

    let mut max_mtu = usize::MAX;
    {
        let manager = handler.iface_manager.lock().await;
        if let Some(mtu) = manager.mtu(&received_from) {
            max_mtu = max_mtu.min(mtu);
        }
        if let Some(mtu) = manager.mtu(&next_hop_iface) {
            max_mtu = max_mtu.min(mtu);
        }
    }

    clamp_link_request_signalling_mtu(packet, max_mtu);
}

pub(super) async fn handle_link_request<'a>(
    packet: &Packet,
    iface: AddressHash,
    mut handler: MutexGuard<'a, TransportHandler>,
) {
    log::trace!(
        "[tp] link_request dst={} ctx={:02x} hops={}",
        packet.destination,
        packet.context as u8,
        packet.header.hops
    );
    if let Some((destination, _)) =
        handler.resident_in_destination_with_hit(&packet.destination, true)
    {
        log::trace!("tp({}): handle link request for {}", handler.config.name, packet.destination);

        handle_link_request_as_destination(destination, packet, iface, &mut handler).await;
        return;
    }

    let waiting = PendingLazyPacket::LinkRequest { packet: packet.clone(), iface };
    if !defer_cold_lookup(&handler, packet.destination, waiting) {
        handle_link_request_non_local(packet, iface, &mut handler).await;
    }
}

pub(super) async fn handle_link_request_non_local<'a>(
    packet: &Packet,
    iface: AddressHash,
    handler: &mut MutexGuard<'a, TransportHandler>,
) {
    let from_local_client = handler.iface_manager.lock().await.is_local_client_interface(&iface);
    if !handler.config.transport_enabled && !from_local_client {
        log::trace!(
            "tp({}): dropping transit link request to {} because transport forwarding is disabled",
            handler.config.name,
            packet.destination
        );
    } else if let Some((next_hop, next_iface)) = handler.live_next_hop(&packet.destination).await {
        log::trace!(
            "tp({}): handle link request for remote destination {}",
            handler.config.name,
            packet.destination
        );

        handle_link_request_as_intermediate(iface, next_hop, next_iface, packet, handler).await;
    } else if !handle_unknown_owner_local_link_request(packet, iface, handler).await
        && !handler.hold_link_request(packet, iface).await
    {
        log::trace!(
            "tp({}): dropping link request to unknown destination {}",
            handler.config.name,
            packet.destination
        );
    }
}

include!("path_parts/unknown_owner_local_link_request.rs");
include!("path_tests.rs");
