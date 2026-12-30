//! Runs lookups off the `packet-drain` loop and hands the waiting packets on.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tokio::sync::{oneshot, Mutex, MutexGuard};
use tokio_util::sync::CancellationToken;

use super::state::{
    ColdLookup, ColdLookupAction, LazyDestinationState, PendingLazyPacket, ResolvePermit,
};
use super::{lock, ResolvedDestination};
use crate::destination::SingleInputDestination;
use crate::hash::AddressHash;
use crate::transport::path::{
    handle_decoded_path_request_local, handle_decoded_path_request_transit,
    handle_link_request_as_destination, handle_link_request_non_local,
};
use crate::transport::TransportHandler;

/// Starts or joins the lookup of a cold local destination. `false` leaves the
/// packet to the caller, as one that is not local.
pub(in crate::transport) fn defer_cold_lookup(
    handler: &TransportHandler,
    addr: AddressHash,
    packet: PendingLazyPacket,
) -> bool {
    let state = &handler.lazy_destinations;
    match LazyDestinationState::begin_or_enqueue_cold(state, addr, packet) {
        ColdLookupAction::NotLocal => return false,
        ColdLookupAction::Deferred => {}
        ColdLookupAction::Spawn(lookup) => {
            let handler_arc = lock(state).handler_arc();
            if let Some(handler_arc) = handler_arc {
                spawn_lookup(handler_arc, state.clone(), handler.cancel.clone(), addr, lookup);
            }
        }
    }
    true
}

fn spawn_lookup(
    handler_arc: Arc<Mutex<TransportHandler>>,
    state_arc: Arc<std::sync::Mutex<LazyDestinationState>>,
    cancel: CancellationToken,
    addr: AddressHash,
    lookup: ColdLookup,
) {
    let ColdLookup { resolver, resolve_id, resolve_timeout, cancel_flag, permit } = lookup;
    tokio::spawn(async move {
        let (tx, rx) = oneshot::channel::<(Option<ResolvedDestination>, ResolvePermit)>();
        let cancel_flag_bg = cancel_flag.clone();
        tokio::task::spawn_blocking(move || {
            let resolved = resolver.resolve(&addr);
            // A late result drops here with its `permit`, which frees the slot only
            // once the blocking call has ended.
            if cancel_flag_bg.load(Ordering::Acquire) || tx.send((resolved, permit)).is_err() {
                log::debug!("tp: lookup of {addr} ended after its timeout or cancellation");
            }
        });

        let wait_result = tokio::select! {
            _ = cancel.cancelled() => None,
            res = tokio::time::timeout(resolve_timeout, rx) => {
                match res {
                    Ok(Ok(pair)) => Some(pair),
                    _ => None,
                }
            }
        };

        let Some((resolved, permit)) = wait_result else {
            cancel_flag.store(true, Ordering::Release);
            let pending = lock(&state_arc).cancel_in_flight(&addr, resolve_id);
            if !pending.is_empty() && !cancel.is_cancelled() {
                log::warn!("tp: lookup of {addr} timed out; treating it as not local");
                dispatch_pending_miss(pending, &mut handler_arc.lock().await).await;
            }
            return;
        };

        complete_lazy_resolution(
            handler_arc,
            state_arc,
            cancel,
            addr,
            resolve_id,
            resolved,
            permit,
        )
        .await;
    });
}

async fn complete_lazy_resolution(
    handler_arc: Arc<Mutex<TransportHandler>>,
    state_arc: Arc<std::sync::Mutex<LazyDestinationState>>,
    cancel: CancellationToken,
    addr: AddressHash,
    resolve_id: u64,
    resolved: Option<ResolvedDestination>,
    permit: ResolvePermit,
) {
    let mut handler = handler_arc.lock().await;
    if cancel.is_cancelled() {
        lock(&state_arc).cancel_in_flight(&addr, resolve_id);
        drop(permit);
        return;
    }

    // Re-check explicit `register_destination` precedence BEFORE touching active map.
    if let Some(pinned) = handler.single_in_destinations.get(&addr).cloned() {
        let pinned_app_data = handler.single_in_destination_app_data.get(&addr).cloned();
        let pending = {
            let mut state = lock(&state_arc);
            let pending = state.take_in_flight_for_completion(&addr, resolve_id);
            state.finish_miss(addr, permit, false);
            pending
        };
        if let Some(pending) = pending {
            dispatch_pending_local(pinned, pinned_app_data, pending, &mut handler).await;
        }
        return;
    }

    // Take the in-flight entry once; if cancelled/deregistered/timed out, do not publish.
    let Some(pending) = lock(&state_arc).take_in_flight_for_completion(&addr, resolve_id) else {
        drop(permit);
        return;
    };

    match resolved {
        Some(resolved) => {
            if resolved.destination.desc.address_hash != addr {
                log::warn!(
                    "tp({}): rejecting lazy destination {} with mismatched hash {}",
                    handler.config.name,
                    addr,
                    resolved.destination.desc.address_hash
                );
                lock(&state_arc).finish_miss(addr, permit, true);
                dispatch_pending_miss(pending, &mut handler).await;
                return;
            }
            if resolved.destination.ratchets_enabled() || resolved.destination.deferred_proofs() {
                log::warn!(
                    "tp({}): rejecting lazy destination {} with unsupported stateful config (ratchets={}, deferred_proofs={})",
                    handler.config.name,
                    addr,
                    resolved.destination.ratchets_enabled(),
                    resolved.destination.deferred_proofs()
                );
                lock(&state_arc).finish_miss(addr, permit, true);
                dispatch_pending_miss(pending, &mut handler).await;
                return;
            }

            let app_data = resolved.app_data;
            let dest_arc = Arc::new(Mutex::new(resolved.destination));
            let published =
                lock(&state_arc).publish_resolved(addr, dest_arc.clone(), app_data.clone(), permit);
            if published {
                dispatch_pending_local(dest_arc, app_data, pending, &mut handler).await;
            } else {
                dispatch_pending_miss(pending, &mut handler).await;
            }
        }
        None => {
            lock(&state_arc).finish_miss(addr, permit, true);
            dispatch_pending_miss(pending, &mut handler).await;
        }
    }
}

async fn dispatch_pending_local<'a>(
    dest: Arc<Mutex<SingleInputDestination>>,
    app_data: Option<Vec<u8>>,
    pending: VecDeque<PendingLazyPacket>,
    handler: &mut MutexGuard<'a, TransportHandler>,
) {
    for item in pending {
        match item {
            PendingLazyPacket::PathRequest { request, iface } => {
                handle_decoded_path_request_local(
                    dest.clone(),
                    app_data.clone(),
                    request,
                    handler,
                    iface,
                )
                .await;
            }
            PendingLazyPacket::LinkRequest { packet, iface } => {
                handle_link_request_as_destination(dest.clone(), &packet, iface, handler).await;
            }
        }
    }
}

async fn dispatch_pending_miss<'a>(
    pending: VecDeque<PendingLazyPacket>,
    handler: &mut MutexGuard<'a, TransportHandler>,
) {
    for item in pending {
        match item {
            PendingLazyPacket::PathRequest { request, iface } => {
                handle_decoded_path_request_transit(request, handler, iface).await;
            }
            PendingLazyPacket::LinkRequest { packet, iface } => {
                handle_link_request_non_local(&packet, iface, handler).await;
            }
        }
    }
}
