//! Announce stamp policy at ingress (RNS 1.6 `Identity.validate_announce`).

use super::*;
use crate::destination::AnnounceInfo;
use crate::destination_stamp::{
    ensure_destination_stamp, prepare_destination_stamp, AnnounceStampEmission, StampMiningError,
};

/// Ingest policy, own-announce stamping and where mined stamps are kept.
#[derive(Clone, Debug, Default)]
pub(super) struct AnnounceStampSettings {
    pub(super) policy: AnnounceStampPolicy,
    pub(super) emission: Option<AnnounceStampEmission>,
    pub(super) store_path: Option<PathBuf>,
}

impl TransportHandler {
    pub(super) fn stamp_policy(&self) -> AnnounceStampPolicy {
        self.config.announce_stamps.policy
    }

    pub(super) fn stamp_emission(&self) -> Option<(AnnounceStampEmission, Option<PathBuf>)> {
        let settings = &self.config.announce_stamps;
        settings.emission.map(|emission| (emission, settings.store_path.clone()))
    }
}

impl Transport {
    /// RNS 1.6 `STAMP_DESTINATIONS` for `send_announce`. A stamp already in
    /// memory or in the store is attached at once. A destination with none
    /// yet announces unstamped now, so peers that don't enforce stamps hear it
    /// without delay, and a background search sends a stamped announce as
    /// soon as it finds one (upstream holds the announce until then).
    pub(super) async fn stamp_own_announce(
        &self,
        destination: &Arc<Mutex<SingleInputDestination>>,
        app_data: Option<&[u8]>,
    ) {
        let Some((emission, store)) = self.handler.lock().await.stamp_emission() else {
            return;
        };
        if prepare_destination_stamp(destination, emission, store.as_deref()).await.is_some() {
            return;
        }
        let (destination, handler) = (destination.clone(), self.handler.clone());
        let (cancel, app_data) = (self.cancel.clone(), app_data.map(<[u8]>::to_vec));
        tokio::spawn(async move {
            match ensure_destination_stamp(&destination, emission, store.as_deref(), &cancel).await
            {
                Ok(_) => {
                    let packet = destination.lock().await.announce(OsRng, app_data.as_deref());
                    match packet {
                        Ok(packet) => handler.lock().await.send_packet(packet).await,
                        Err(err) => log::warn!("[tp] stamped announce failed: {err:?}"),
                    }
                }
                Err(StampMiningError::Failed) => log::warn!("[tp] announce stamp mining failed"),
                Err(StampMiningError::Pending | StampMiningError::Cancelled) => {}
            }
        });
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
