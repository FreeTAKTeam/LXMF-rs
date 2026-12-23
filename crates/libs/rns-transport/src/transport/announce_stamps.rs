//! Announce stamp policy at ingress (RNS 1.6 `Identity.validate_announce`).

use super::*;
use crate::destination::AnnounceInfo;
use crate::destination_stamp::{
    ensure_destination_stamp, prepare_destination_stamp, AnnounceStampEmission, StampMiningError,
};
use rns_core::stamp::StampCost;

/// Ingest policy, own-announce stamping and where mined stamps are kept.
#[derive(Clone, Debug, Default)]
pub(super) struct AnnounceStampSettings {
    pub(super) policy: AnnounceStampPolicy,
    pub(super) emission: Option<AnnounceStampEmission>,
    pub(super) store_path: Option<PathBuf>,
    /// `Destination.set_link_cost` for single destinations: the Link cost a
    /// destination announces and requires instead of the emission default.
    pub(super) link_costs: HashMap<AddressHash, StampCost>,
    /// App data of the latest announce of each destination whose stamp is
    /// still being mined; the stamped announce that follows carries it.
    pub(super) awaiting_stamp: HashMap<AddressHash, Option<Vec<u8>>>,
}

impl AnnounceStampSettings {
    /// The Link cost `destination` announces and requires: its own, else the
    /// emission default, else `LR_COST`. Capped at `LINK_COST_CAP`.
    pub(super) fn link_cost(&self, destination: &AddressHash) -> StampCost {
        let default = self.emission.unwrap_or_default();
        match self.link_costs.get(destination) {
            Some(cost) => AnnounceStampEmission { link_cost: *cost, ..default }.capped_link_cost(),
            None if self.emission.is_some() => default.capped_link_cost(),
            None => StampCost::LINK_REQUEST_COST,
        }
    }
}

impl TransportHandler {
    /// The policy for an announce that arrived on `iface`: the transport's,
    /// with the interface's own `destination_cost` as the required value
    /// when it has one (RNS 1.6.2 `Interface.destination_cost`).
    pub(super) async fn stamp_policy(&self, iface: &AddressHash) -> AnnounceStampPolicy {
        let policy = self.config.announce_stamps.policy;
        let manager = self.iface_manager.lock().await;
        match manager.shared_config(iface).and_then(|config| config.destination_cost) {
            Some(required) => AnnounceStampPolicy { required, ..policy },
            None => policy,
        }
    }

    /// [`validate_stamped`] under the policy for `iface`.
    pub(super) async fn validate_announce<'a>(
        &self,
        packet: &'a Packet,
        iface: &AddressHash,
    ) -> Result<Option<AnnounceInfo<'a>>, RnsError> {
        validate_stamped(packet, self.stamp_policy(iface).await)
    }

    pub(super) fn stamp_emission(
        &self,
        destination: &AddressHash,
    ) -> Option<(AnnounceStampEmission, Option<PathBuf>)> {
        let settings = &self.config.announce_stamps;
        settings.emission.map(|emission| {
            let link_cost = settings.link_cost(destination);
            (AnnounceStampEmission { link_cost, ..emission }, settings.store_path.clone())
        })
    }

    /// The app data the stamped announce of `destination` has to carry, or
    /// `None` when no stamped announce is due any more.
    fn take_awaiting_stamp(&mut self, destination: &AddressHash) -> Option<Option<Vec<u8>>> {
        self.config.announce_stamps.awaiting_stamp.remove(destination)
    }
}

impl Transport {
    /// RNS 1.6 `STAMP_DESTINATIONS` for `send_announce`. A stamp already in
    /// memory or in the store is attached at once.
    ///
    /// A destination with no stamp yet announces unstamped now, so Rust peers
    /// and RNS releases before 1.6.2 hear it without waiting, and a background
    /// search mines the stamp and sends this announce again, stamped, as soon
    /// as it is found, since RNS 1.6.2 peers drop the unstamped one (#818).
    /// Upstream holds the first announce until the stamp exists instead; an
    /// announce asked for while the search runs goes out unstamped and adds
    /// no second stamped announce. The stamped one carries the app data of the
    /// latest announce, not of the one that started the search, so it never
    /// brings back a name or stamp cost that has changed since.
    pub(super) async fn stamp_own_announce(
        &self,
        destination: &Arc<Mutex<SingleInputDestination>>,
        app_data: Option<&[u8]>,
    ) {
        let hash = destination.lock().await.desc.address_hash;
        let (emission, store) = {
            let mut handler = self.handler.lock().await;
            let Some(stamping) = handler.stamp_emission(&hash) else {
                return;
            };
            let awaiting = &mut handler.config.announce_stamps.awaiting_stamp;
            awaiting.insert(hash, app_data.map(<[u8]>::to_vec));
            stamping
        };
        if prepare_destination_stamp(destination, emission, store.as_deref()).await.is_some() {
            // This announce goes out stamped, so none has to follow it.
            self.handler.lock().await.take_awaiting_stamp(&hash);
            return;
        }
        let (destination, cancel) = (destination.clone(), self.cancel.clone());
        let handler = self.handler.clone();
        tokio::spawn(async move {
            match ensure_destination_stamp(&destination, emission, store.as_deref(), &cancel).await
            {
                Ok(_) => {
                    let latest = handler.lock().await.take_awaiting_stamp(&hash);
                    let Some(app_data) = latest else {
                        return;
                    };
                    let packet = destination.lock().await.announce(OsRng, app_data.as_deref());
                    match packet {
                        Ok(packet) => handler.lock().await.send_packet(packet).await,
                        Err(error) => {
                            log::warn!("[tp] stamped announce for {hash} not sent: {error:?}")
                        }
                    }
                }
                Err(StampMiningError::Pending | StampMiningError::Cancelled) => {}
                Err(StampMiningError::Failed) => {
                    handler.lock().await.take_awaiting_stamp(&hash);
                    log::warn!("[tp] announce stamp mining failed");
                }
            }
        });
    }
}

impl Transport {
    /// `Destination.set_link_cost`: the Link cost `destination` announces in
    /// its stamp trailer and requires of Link requests (under enforcement),
    /// instead of the transport-wide default. `None` restores the default.
    /// LXMF 1.3.1 sets 3.25 on its delivery and propagation destinations.
    pub async fn set_destination_link_cost(
        &self,
        destination: AddressHash,
        cost: Option<StampCost>,
    ) {
        let mut handler = self.handler.lock().await;
        let costs = &mut handler.config.announce_stamps.link_costs;
        match cost {
            Some(cost) => costs.insert(destination, cost),
            None => costs.remove(&destination),
        };
    }
}

/// Validates an announce's signature and judges its stamp against `policy`.
/// An announce refused only for its stamp is filtered quietly, as upstream
/// does, rather than counted as a protocol violation; signature and hash
/// failures still return the error.
pub(super) fn validate_stamped<'a>(
    packet: &'a Packet,
    policy: AnnounceStampPolicy,
) -> Result<Option<AnnounceInfo<'a>>, RnsError> {
    let announce = DestinationAnnounce::validate_with_stamp_cost(packet, policy.required)?;
    if policy.admits(&announce.stamp) {
        return Ok(Some(announce));
    }
    log::debug!(
        "filtered announce for {} under stamp enforcement: {:?}",
        packet.destination,
        announce.stamp
    );
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rns_core::stamp::StampCost;

    fn reference_packet(name: &str) -> Packet {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../test-support/fixtures/rns_1_6_1_announce_stamps.json"
        ))
        .expect("reference fixture");
        let case = fixture["cases"]
            .as_array()
            .expect("cases")
            .iter()
            .find(|case| case["name"] == name)
            .expect("case");
        let raw = hex::decode(case["packet"].as_str().expect("packet")).expect("hex");
        Packet::from_bytes(&raw).expect("decodes")
    }

    #[test]
    fn enforcement_filters_only_announces_without_a_valid_stamp() {
        let unstamped = reference_packet("unstamped_with_app_data");
        let stamped = reference_packet("stamped_with_app_data"); // mined at 6.0
        let low = StampCost::from_cost(6.0).expect("cost");

        let reporting = AnnounceStampPolicy::default();
        assert!(validate_stamped(&unstamped, reporting).expect("valid").is_some());
        assert!(validate_stamped(&stamped, reporting).expect("valid").is_some());

        let strict = AnnounceStampPolicy { enforced: true, ..reporting };
        assert!(validate_stamped(&unstamped, strict).expect("valid").is_none());
        assert!(validate_stamped(&stamped, strict).expect("valid").is_none(), "below 23.5");
        let strict_low = AnnounceStampPolicy { required: low, enforced: true };
        let admitted = validate_stamped(&stamped, strict_low).expect("valid").expect("admitted");
        assert!(admitted.stamp.is_valid());

        let mut tampered = stamped.clone();
        let last = tampered.data.as_slice().len() - 1;
        tampered.data.as_mut_slice()[last] ^= 0x01;
        assert!(validate_stamped(&tampered, strict_low).is_err(), "signature still covers it");
    }
}
