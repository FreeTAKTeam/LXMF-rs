use crate::direct_backchannel::DirectBackchannelLinks;

use rns_rpc::{RpcDaemon, RpcRequest};

use rns_transport::destination::link::{LinkEvent, LinkStatus};
use rns_transport::destination::{DestinationName, SingleInputDestination};

use rns_transport::hash::AddressHash;

use rns_transport::identity::{DecryptIdentity, Identity};

use rns_transport::packet::PacketContext;

use rns_transport::resource::{ResourceEventKind, ResourceProgress};

use rns_transport::transport::Transport;

use routing::InboundLxmfDestination;

use serde_json::{json, Value};

use sha2::Digest;

use std::sync::Arc;

#[cfg(test)]
pub(super) fn spawn_inbound_worker(
    daemon: Arc<RpcDaemon>,
    transport: Arc<Transport>,
    control: PropagationControlContext,
    direct_backchannel_links: Option<DirectBackchannelLinks>,
) {
    let resource_events = transport.resource_events();
    spawn_inbound_worker_with_resource_events(
        daemon, transport, control, direct_backchannel_links, resource_events,
    );
}

pub(super) fn spawn_inbound_worker_with_resource_events(
    daemon: Arc<RpcDaemon>,
    transport: Arc<Transport>,
    control: PropagationControlContext,
    direct_backchannel_links: Option<DirectBackchannelLinks>,
    mut rx: tokio::sync::broadcast::Receiver<rns_transport::resource::ResourceEvent>,
) {
    if control.enabled {
        control::spawn_control_worker(daemon.clone(), transport.clone(), control.clone());
    }
    let resource_control = control.clone();
    let resource_outbound_sources = direct_backchannel_links.clone();
    spawn_packet_inbound_worker(
        daemon.clone(),
        transport.clone(),
        control,
        direct_backchannel_links,
    );
    tokio::spawn(async move {
        let local_delivery_destination = routing::local_delivery_destination_hash(
            resource_control.delivery_destination.as_ref(),
        )
        .await;
        loop {
            let event = match rx.recv().await {
                Ok(event) => event,
                // Skipped completions include inbound requests that will now time out.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    log::warn!("[daemon-rx] resource event channel lagged; skipped {skipped} events");
                    continue;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            };
            match event.kind {
                ResourceEventKind::Complete(complete) => {
                    if let Some(destination) = routing::resolve_resource_destination(
                        transport.as_ref(),
                        &event.link_id,
                        local_delivery_destination,
                        resource_outbound_sources.as_ref(),
                    )
                    .await
                    {
                        match destination {
                            InboundLxmfDestination::Delivery(destination) => {
                                delivery_events::accept_delivery_resource(
                                    daemon.as_ref(),
                                    transport.as_ref(),
                                    destination,
                                    &complete.data,
                                )
                                .await;
                            }
                            InboundLxmfDestination::Propagation => {
                                if complete.is_request {
                                    match resource_request_id(&complete.request_id) {
                                        Some(request_id) => {
                                            if let Err(error) =
                                                control::handle_resource_control_request(
                                                    daemon.as_ref(),
                                                    transport.as_ref(),
                                                    &resource_control,
                                                    &event.link_id,
                                                    &complete.data,
                                                    request_id,
                                                    true,
                                                )
                                                .await
                                            {
                                                log::error!(
                                                    "[daemon-control] failed to handle propagation resource request link={} error={}",
                                                    event.link_id,
                                                    error
                                                );
                                            }
                                        }
                                        None => {
                                            log::warn!(
                                                "[daemon-control] ignoring propagation resource request with invalid request id link={}",
                                                event.link_id
                                            );
                                        }
                                    }
                                    continue;
                                }
                                if complete.is_response {
                                    continue;
                                }
                                let remote_peer = match complete.peer_identity_hash {
                                    Some(identity_hash) => {
                                        Some(propagation_destination_hash(&identity_hash))
                                    }
                                    None => {
                                        remote_propagation_peer_for_link(
                                            transport.as_ref(),
                                            &event.link_id,
                                        )
                                        .await
                                    }
                                };
                                let peer_link_validated =
                                    match resource_control.validated_peer_links.lock() {
                                        Ok(guard) => guard.contains(&event.link_id),
                                        Err(err) => {
                                            log::warn!(
                                                "[daemon-rx] failed to read validated peer links for link={}: {err}",
                                                hex::encode(event.link_id.as_slice())
                                            );
                                            false
                                        }
                                    };
                                if let Err(error) =
                                    propagation::ingest_propagation_resource_from_peer_with_transport(
                                        daemon.as_ref(),
                                        &complete.data,
                                        resource_control.delivery_destination.as_ref(),
                                        remote_peer.as_deref(),
                                        peer_link_validated,
                                        Some(transport.as_ref()),
                                    )
                                    .await
                                {
                                    log::debug!(
                                        "[daemon-rx] dropping inbound propagation resource: {}",
                                        error
                                    );
                                }
                            }
                        }
                    }
                }
                // Retained delivery owners consume their native completion
                // watches. Broadcast traffic cannot publish or retire them.
                ResourceEventKind::OutboundComplete | ResourceEventKind::OutboundFailed
                | ResourceEventKind::OutboundRejected | ResourceEventKind::OutboundCancelled => {},
                ResourceEventKind::InboundFailed(failure) => {
                    log::warn!(
                        "[daemon-rx] inbound resource failed link={} hash={} reason={} received={}/{}",
                        event.link_id,
                        event.hash,
                        failure.reason,
                        failure.progress.received_parts,
                        failure.progress.total_parts
                    );
                }
                ResourceEventKind::SegmentComplete(segment) => {
                    log::debug!(
                        "[daemon-rx] resource segment complete link={} original_hash={} segment={}/{}",
                        event.link_id,
                        segment.original_hash,
                        segment.segment_index,
                        segment.total_segments
                    );
                }
                ResourceEventKind::Progress(progress) => {
                    log::debug!(
                        "[daemon-rx] {}",
                        resource_progress_status(
                            &event.hash.to_string(),
                            &event.link_id.to_string(),
                            &progress
                        )
                    );
                }
            }
        }
    });
}

fn resource_request_id(request_id: &Option<Vec<u8>>) -> Option<[u8; 16]> {
    let bytes = request_id.as_ref()?;
    if bytes.len() != 16 {
        return None;
    }
    let mut out = [0u8; 16];
    out.copy_from_slice(bytes.as_slice());
    Some(out)
}

fn resource_progress_status(hash: &str, link_id: &str, progress: &ResourceProgress) -> String {
    format!(
        "resource progress hash={hash} link={link_id} bytes={}/{} parts={}/{}",
        progress.received_bytes,
        progress.total_bytes,
        progress.received_parts,
        progress.total_parts
    )
}

/// Fallback for transfers the peer never identified on, such as responses on
/// links we opened, where the peer is the destination we linked to.
async fn remote_propagation_peer_for_link(
    transport: &Transport,
    link_id: &AddressHash,
) -> Option<String> {
    let link = match transport.find_in_link(link_id).await {
        Some(link) => link,
        None => transport.find_out_link(link_id).await?,
    };
    let guard = link.lock().await;
    // A closed link has already reset its peer identity; hashing it would name
    // a peer that does not exist.
    if guard.status() == LinkStatus::Closed {
        return None;
    }
    let identity = guard.identified_peer_identity().unwrap_or_else(|| guard.peer_identity());
    Some(propagation_destination_hash(&identity.address_hash))
}

fn propagation_destination_hash(identity_hash: &AddressHash) -> String {
    let name = DestinationName::new("lxmf", "propagation");
    let hash = sha2::Sha256::new()
        .chain_update(name.as_name_hash_slice())
        .chain_update(identity_hash.as_slice())
        .finalize();
    hex::encode(&hash[..16])
}

fn spawn_packet_inbound_worker(
    daemon: Arc<RpcDaemon>,
    transport: Arc<Transport>,
    control: PropagationControlContext,
    direct_backchannel_links: Option<DirectBackchannelLinks>,
) {
    let daemon_inbound = daemon;
    let inbound_transport = transport;
    let mut rx = inbound_transport.received_data_events_with_proofs();
    tokio::spawn(async move {
        let local_delivery_destination =
            routing::local_delivery_destination_hash(control.delivery_destination.as_ref()).await;
        loop {
            match rx.recv().await {
                Ok(received) => {
                    let event = received.received;
                    if routing::should_skip_control_payload(&event, &control) {
                        continue;
                    }
                    let data = event.data.as_slice();
                    let raw_destination_hex = hex::encode(event.destination.as_slice());
                    let Some(resolved_destination) = routing::resolve_packet_destination(
                        inbound_transport.as_ref(),
                        &control,
                        &event.destination,
                        event.payload_mode,
                        local_delivery_destination,
                        direct_backchannel_links.as_ref(),
                    )
                    .await
                    else {
                        log::debug!(
                            "[daemon-rx] skipping unresolved full-wire payload: dst={} len={} ctx={:?}",
                            raw_destination_hex,
                            data.len(),
                            event.context
                        );
                        continue;
                    };

                    if routing::should_skip_resolved_control_payload(
                        resolved_destination,
                        event.context,
                    ) {
                        continue;
                    }

                    delivery_events::log_resolved_packet(
                        &raw_destination_hex,
                        resolved_destination,
                        event.payload_mode,
                        event.ratchet_used,
                        data,
                    );

                    match resolved_destination {
                        InboundLxmfDestination::Propagation => {
                            if let Err(error) = propagation::ingest_propagation_envelope_with_transport(
                                daemon_inbound.as_ref(),
                                data,
                                control.delivery_destination.as_ref(),
                                Some(inbound_transport.as_ref()),
                            )
                            .await
                            {
                                log::debug!(
                                    "[daemon-rx] dropping inbound propagation payload: dst={} error={}",
                                    raw_destination_hex, error
                                );
                            }
                            continue;
                        }
                        InboundLxmfDestination::Delivery(destination) => {
                            let admitted = delivery_events::accept_delivery_packet(
                                daemon_inbound.as_ref(),
                                inbound_transport.as_ref(),
                                &raw_destination_hex,
                                destination,
                                data,
                                event.payload_mode,
                            )
                            .await;
                            if admitted {
                                if let Some(proof) = received.proof {
                                    if !inbound_transport.prove_destination_packet(proof).await {
                                        log::warn!("[daemon-rx] accepted LXMF packet proof dispatch failed dst={}", raw_destination_hex);
                                    }
                                }
                            }
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    // Deferred packets skipped here remain unproved and may be retried.
                    log::warn!(
                        "[daemon-rx] received-data channel lagged; skipped {} events",
                        skipped
                    );
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}
