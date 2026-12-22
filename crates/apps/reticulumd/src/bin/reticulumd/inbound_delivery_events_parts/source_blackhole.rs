//! Inbound LXMF source-identity blackhole admission.
//!
//! Python LXMF 1.2.0 records `source_blackholed` while unpacking a message
//! (`RNS.Reticulum.is_blackholed(source_identity)`) and `lxmf_delivery` drops
//! such a message before ticket handling, stamp validation, ignore policy and
//! storage. The Rust transport owns the identity blackhole list, so this check
//! resolves the source destination's identity there and compares its identity
//! hash. An unknown source identity is not blackholed, matching Python.

use super::drop_events::emit_source_blackholed_drop_event;
use super::{InboundDeliveryKind, InboundDropEvent};
use lxmf::inbound_decode::InboundPayloadMode;
use rns_rpc::RpcDaemon;
use rns_transport::hash::AddressHash;
use rns_transport::transport::Transport;

const ADDRESS_HASH_LEN: usize = 16;

/// Where an inbound LXMF payload came from, for the drop event.
#[derive(Clone, Copy)]
pub(crate) struct InboundSourceCheck<'a> {
    pub(crate) delivery_kind: InboundDeliveryKind,
    pub(crate) raw_destination_hex: &'a str,
    pub(crate) destination: [u8; 16],
    pub(crate) payload: &'a [u8],
    pub(crate) payload_mode: InboundPayloadMode,
}

/// Drops the inbound message when its resolved source identity is
/// blackholed. Returns `true` when the message was dropped and the caller
/// must stop processing it.
pub(crate) async fn drop_if_source_blackholed(
    daemon: &RpcDaemon,
    transport: Option<&Transport>,
    check: InboundSourceCheck<'_>,
) -> bool {
    let Some(transport) = transport else {
        return false;
    };
    let Some(source_bytes) = inbound_source_hash(check.payload, check.payload_mode) else {
        // Too short to carry a source hash; decoding rejects it separately.
        return false;
    };
    let source = AddressHash::new(source_bytes);
    let Some(identity) = transport.destination_identity(&source).await else {
        return false;
    };
    let identity_hash = identity.address_hash;
    if !transport.is_identity_blackholed(&identity_hash).await {
        return false;
    }
    log::info!(
        "[daemon-rx] dropping inbound LXMF message from blackholed source={} identity={} dst={}",
        hex::encode(source.as_slice()),
        hex::encode(identity_hash.as_slice()),
        check.raw_destination_hex
    );
    emit_source_blackholed_drop_event(
        daemon,
        InboundDropEvent {
            reason: "source_blackholed",
            delivery_kind: check.delivery_kind,
            raw_destination_hex: check.raw_destination_hex,
            destination: check.destination,
            payload_mode: check.payload_mode,
            bytes_len: check.payload.len(),
            detail: Some("source identity is blackholed".to_string()),
            record: None,
        },
        source_bytes,
    );
    true
}

/// The LXMF source hash follows the destination hash in full-wire payloads
/// and leads destination-stripped (Opportunistic) payloads.
fn inbound_source_hash(payload: &[u8], mode: InboundPayloadMode) -> Option<[u8; 16]> {
    let offset = match mode {
        InboundPayloadMode::FullWire => ADDRESS_HASH_LEN,
        InboundPayloadMode::DestinationStripped => 0,
    };
    payload.get(offset..offset + ADDRESS_HASH_LEN)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::inbound_source_hash;
    use lxmf::inbound_decode::InboundPayloadMode;

    #[test]
    fn source_hash_offset_follows_payload_mode() {
        let mut wire = vec![0xAAu8; 16];
        wire.extend_from_slice(&[0xBBu8; 16]);
        wire.extend_from_slice(&[0u8; 64]);
        assert_eq!(inbound_source_hash(&wire, InboundPayloadMode::FullWire), Some([0xBB; 16]));
        assert_eq!(
            inbound_source_hash(&wire[16..], InboundPayloadMode::DestinationStripped),
            Some([0xBB; 16])
        );
        assert_eq!(inbound_source_hash(&wire[..20], InboundPayloadMode::FullWire), None);
    }
}
