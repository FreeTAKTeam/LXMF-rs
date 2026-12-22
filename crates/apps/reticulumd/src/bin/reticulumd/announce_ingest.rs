use super::bridge::{identity_from_key_hex, PeerCrypto, PeerCryptoCache};
use reticulum_daemon::announce_names::{
    delivery_stamp_cost_from_app_data, lxmf_aspect_from_name_hash, parse_peer_name_from_app_data,
    pn_peering_cost_from_app_data, pn_stamp_cost_flexibility_from_app_data,
    pn_stamp_cost_from_app_data, AnnounceNamesDecodeError,
};
use rns_rpc::RpcDaemon;
use rns_transport::time::now_epoch_secs_i64;
use rns_transport::transport::AnnounceEvent;
use std::sync::{Arc, Mutex};

pub(super) async fn ingest_announce_event(
    daemon: &Arc<RpcDaemon>,
    event: AnnounceEvent,
    peer_crypto: &Mutex<PeerCryptoCache>,
) {
    let dest = event.destination.lock().await;
    let peer = hex::encode(dest.desc.address_hash.as_slice());
    let identity = dest.desc.identity;
    let (peer_name, peer_name_source) = if event.app_data.is_empty() {
        (None, None)
    } else {
        match parse_peer_name_from_app_data(event.app_data.as_slice()) {
            Ok(Some((name, source))) => (Some(name), Some(source.to_string())),
            Ok(None) => (None, None),
            Err(e) => {
                log::warn!("[daemon] rx announce peer={}: failed to parse peer name: {e}", peer);
                (None, None)
            }
        }
    };
    let _ratchet = event.ratchet;
    peer_crypto.lock().expect("peer map").insert(peer.clone(), PeerCrypto { identity });
    if let Some(name) = peer_name.as_ref() {
        log::debug!("[daemon] rx announce peer={} name={}", peer, name);
    } else {
        log::debug!("[daemon] rx announce peer={}", peer);
    }
    let timestamp = now_epoch_secs_i64();
    let app_data = event.app_data.as_slice();
    let app_data_hex = (!app_data.is_empty()).then(|| hex::encode(app_data));
    let name_hash = dest.desc.name.as_name_hash_slice();
    let aspect = lxmf_aspect_from_name_hash(name_hash);
    let announced_aspect = aspect.clone().or_else(|| other_aspect_from_name_hash(name_hash));
    drop(dest);
    let hops = Some(u32::from(event.hops));
    let interface = Some(hex::encode(event.interface.as_slice()));
    let stamp_cost = match announce_stamp_cost(aspect.as_deref(), app_data) {
        Ok(cost) => cost,
        Err(e) => {
            log::debug!("[daemon] rx announce peer={}: failed to parse stamp cost: {e}", peer);
            None
        }
    };
    let pn_flexibility = match pn_stamp_cost_flexibility_from_app_data(app_data) {
        Ok(v) => Some(v),
        Err(e) => {
            log::debug!("[daemon] rx announce peer={}: no PN stamp cost flexibility: {e}", peer);
            None
        }
    };
    let pn_peering = match pn_peering_cost_from_app_data(app_data) {
        Ok(v) => Some(v),
        Err(e) => {
            log::debug!("[daemon] rx announce peer={}: no PN peering cost: {e}", peer);
            None
        }
    };
    let daemon = Arc::clone(daemon);
    let persistence_peer = peer.clone();
    // Await the existing sequential persistence owner without parking a reactor
    // worker on SQLite, its write mutex, or the native writer's reply channel.
    if let Err(error) = tokio::task::spawn_blocking(move || {
        if let Err(err) = daemon.accept_announce_with_metadata(
            peer.clone(),
            timestamp,
            peer_name,
            peer_name_source,
            app_data_hex,
            None,
            None,
            None,
            None,
            stamp_cost,
            Some(pn_flexibility),
            Some(pn_peering),
            aspect,
            hops,
            interface,
            None,
            None,
            None,
        ) {
            log::error!("[daemon] failed to persist announce peer={peer}: {err}");
        }
        if let Err(err) = daemon.record_announce_identity(
            peer.as_str(),
            hex::encode(identity.public_key_bytes()).as_str(),
            hex::encode(identity.verifying_key_bytes()).as_str(),
            timestamp,
        ) {
            log::error!("[daemon] failed to persist announce identity peer={peer}: {err}");
        }
        if let Some(aspect) = announced_aspect.as_deref() {
            if let Err(err) = daemon.record_announce_aspect(peer.as_str(), aspect, timestamp) {
                log::error!(
                    "[daemon] failed to persist announce aspect peer={peer} aspect={aspect}: {err}"
                );
            }
        }
    })
    .await
    {
        log::error!("[daemon] announce persistence worker failed peer={persistence_peer}: {error}");
    }
}

/// Aspects beyond LXMF's that clients tell apart (MeshChat's visualiser shows Nomad Network
/// nodes); LXMF's own come from `lxmf_aspect_from_name_hash`, which also drives stamp costs.
const OTHER_ASPECTS: [(&str, &str); 2] = [("nomadnetwork", "node"), ("lxst", "telephony")];
/// Every aspect recorded for announces, LXMF's included.
const ALL_ASPECTS: [(&str, &str); 5] = [
    ("lxmf", "delivery"),
    ("lxmf", "propagation"),
    ("lxmf", "propagation.control"),
    OTHER_ASPECTS[0],
    OTHER_ASPECTS[1],
];

/// The aspect `destination` was announced under, found by hashing its announced identity under
/// each known aspect: a destination hash is the aspect's name hash plus the identity's hash.
fn aspect_of(destination: &str, identity: rns_transport::identity::Identity) -> Option<String> {
    ALL_ASPECTS.into_iter().find_map(|(app, aspect)| {
        let name = rns_transport::destination::DestinationName::new(app, aspect);
        let hash = rns_transport::destination::SingleOutputDestination::new(identity, name)
            .desc
            .address_hash;
        hash.to_hex_string().eq_ignore_ascii_case(destination).then(|| format!("{app}.{aspect}"))
    })
}

/// Names the aspect of every destination announced before aspects were recorded, from the
/// identity its announce left behind, so clients need not wait for it to announce again.
pub(super) fn backfill_announce_aspects(daemon: &RpcDaemon) {
    let pending = match daemon.announce_identities_without_aspect() {
        Ok(pending) => pending,
        Err(err) => {
            return log::error!(
                "[daemon] announce aspect backfill could not read identities: {err}"
            )
        }
    };
    let found: Vec<(String, String, i64)> = pending
        .into_iter()
        .filter_map(|(destination, public_key, verifying_key, at)| {
            let identity = match identity_from_key_hex(&public_key, &verifying_key) {
                Ok(identity) => identity,
                Err(err) => {
                    log::debug!(
                        "[daemon] announce aspect backfill skips destination={destination}: {err}"
                    );
                    return None;
                }
            };
            aspect_of(&destination, identity).map(|aspect| (destination, aspect, at))
        })
        .collect();
    match daemon.record_announce_aspects(&found) {
        Ok(()) => log::info!("[daemon] named the aspect of {} earlier announces", found.len()),
        Err(err) => log::error!("[daemon] announce aspect backfill could not save: {err}"),
    }
}

fn other_aspect_from_name_hash(name_hash: &[u8]) -> Option<String> {
    OTHER_ASPECTS.into_iter().find_map(|(app, aspect)| {
        let name = rns_transport::destination::DestinationName::new(app, aspect);
        (name.as_name_hash_slice() == name_hash).then(|| format!("{app}.{aspect}"))
    })
}

fn announce_stamp_cost(
    aspect: Option<&str>,
    app_data: &[u8],
) -> Result<Option<u32>, AnnounceNamesDecodeError> {
    match aspect {
        Some("lxmf.delivery") => delivery_stamp_cost_from_app_data(app_data),
        _ => pn_stamp_cost_from_app_data(app_data).map(Some),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reticulum_daemon::announce_names::{
        encode_delivery_announce_app_data, encode_propagation_node_app_data,
        PropagationNodeAnnounceConfig,
    };
    use rns_rpc::PropagationCost;

    #[test]
    fn an_identity_names_the_aspect_of_its_destinations() {
        let identity = rns_transport::identity::PrivateIdentity::new_from_name("aspect-backfill")
            .as_identity()
            .to_owned();
        let destination = |app: &str, aspect: &str| {
            let name = rns_transport::destination::DestinationName::new(app, aspect);
            rns_transport::destination::SingleOutputDestination::new(identity, name)
                .desc
                .address_hash
                .to_hex_string()
        };
        assert_eq!(
            aspect_of(&destination("nomadnetwork", "node"), identity).as_deref(),
            Some("nomadnetwork.node")
        );
        assert_eq!(
            aspect_of(&destination("lxmf", "delivery").to_uppercase(), identity).as_deref(),
            Some("lxmf.delivery")
        );
        assert_eq!(aspect_of(&destination("example", "thing"), identity), None);
    }

    #[test]
    fn other_aspects_are_recognised_by_name_hash() {
        let hash = |app: &str, aspect: &str| {
            rns_transport::destination::DestinationName::new(app, aspect)
                .as_name_hash_slice()
                .to_vec()
        };
        assert_eq!(
            other_aspect_from_name_hash(&hash("nomadnetwork", "node")).as_deref(),
            Some("nomadnetwork.node")
        );
        assert_eq!(
            other_aspect_from_name_hash(&hash("lxst", "telephony")).as_deref(),
            Some("lxst.telephony")
        );
        assert_eq!(
            other_aspect_from_name_hash(&hash("lxmf", "delivery")),
            None,
            "LXMF's own are named elsewhere"
        );
        assert_eq!(other_aspect_from_name_hash(&hash("example", "thing")), None);
    }

    #[test]
    fn announce_stamp_cost_uses_delivery_shape_for_delivery_aspect() {
        let app_data =
            encode_delivery_announce_app_data("peer", Some(19)).expect("delivery app data");

        assert_eq!(
            announce_stamp_cost(Some("lxmf.delivery"), app_data.as_slice()).expect("ok"),
            Some(19)
        );
    }

    #[test]
    fn announce_stamp_cost_uses_propagation_shape_for_non_delivery_aspects() {
        let app_data = encode_propagation_node_app_data(
            Some("peer"),
            PropagationNodeAnnounceConfig {
                stamp_cost: PropagationCost::from_integer(21),
                stamp_cost_flexibility: PropagationCost::from_integer(5),
                peering_cost: PropagationCost::from_integer(13),
                ..PropagationNodeAnnounceConfig::default()
            },
        )
        .expect("propagation app data");

        assert_eq!(
            announce_stamp_cost(Some("lxmf.propagation"), app_data.as_slice()).expect("ok"),
            Some(21)
        );
        assert_eq!(announce_stamp_cost(None, app_data.as_slice()).expect("ok"), Some(21));
    }
}
