//! Tunnel synthesis wire format (`RNS.Transport.synthesize_tunnel` and
//! `tunnel_synthesize_handler`).
//!
//! The legacy body is `public_key | interface_hash | random_hash | signature`.
//! Since RNS 1.6.0 a msgpack map follows the signature and is covered by it:
//! implementation name, version, transport status and the interface's
//! destination and path request costs. RNS 1.5.x and older drop any body that
//! is not exactly the legacy length, so this node still synthesizes in the
//! legacy form and uses the extended form only to answer a peer that sent it.

use super::*;
use crate::hash::ADDRESS_HASH_SIZE;
use crate::identity::PUBLIC_KEY_LENGTH;
use crate::packet::{ContextFlag, Header, HeaderType, IfacFlag, PropagationType, PACKET_MDU};
use ed25519_dalek::{Signature, SIGNATURE_LENGTH};
use rmpv::Value as RmpValue;
use rns_core::stamp::StampCost;

/// Implementation name sent in the extended form, as in interface discovery.
pub const IMPLEMENTATION_NAME: &str = "LXMF-rs";

const TRANSPORT_IMPL: u64 = 0xfd;
const TRANSPORT_VERS: u64 = 0xfc;
const DST_COST: u64 = 0xfb;
const PR_COST: u64 = 0xfa;
const TRANSPORT: u64 = 0x01;

const KEY_SIZE: usize = PUBLIC_KEY_LENGTH * 2;
const LEGACY_LEN: usize = KEY_SIZE + HASH_SIZE + ADDRESS_HASH_SIZE + SIGNATURE_LENGTH;

/// What a remote transport said about itself in an extended synthesis
/// (Python's `interface.remote_impl`, `remote_vers`, `remote_is_tn`,
/// `remote_dst_cost` and `remote_pr_cost`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteTransportInfo {
    pub implementation: String,
    pub version: Vec<u64>,
    pub transport_enabled: bool,
    pub destination_cost: StampCost,
    pub path_request_cost: StampCost,
}

/// The extension this node sends when it answers an extended synthesis.
#[derive(Clone, Copy, Debug)]
pub(super) struct LocalSynthesisInfo {
    pub transport_enabled: bool,
    pub destination_cost: StampCost,
    pub path_request_cost: StampCost,
}

impl LocalSynthesisInfo {
    /// What this node says about itself on `iface`: like Python's
    /// `interface.destination_cost` and `interface.pr_cost`, an interface's
    /// own costs replace the transport's.
    pub(super) async fn for_interface(handler: &TransportHandler, iface: &AddressHash) -> Self {
        let config = &handler.config;
        let manager = handler.iface_manager.lock().await;
        let own = manager.shared_config(iface);
        Self {
            transport_enabled: config.transport_enabled,
            destination_cost: own
                .and_then(|own| own.destination_cost)
                .unwrap_or(config.announce_stamp_policy().required),
            path_request_cost: own
                .and_then(|own| own.pr_cost)
                .unwrap_or(config.path_request_stamps.policy.required),
        }
    }

    fn encode(&self) -> Vec<u8> {
        let map = RmpValue::Map(vec![
            (RmpValue::from(TRANSPORT_IMPL), RmpValue::from(IMPLEMENTATION_NAME)),
            (RmpValue::from(TRANSPORT_VERS), RmpValue::from(env!("CARGO_PKG_VERSION"))),
            (RmpValue::from(TRANSPORT), RmpValue::Boolean(self.transport_enabled)),
            (RmpValue::from(DST_COST), RmpValue::F64(self.destination_cost.as_f64())),
            (RmpValue::from(PR_COST), RmpValue::F64(self.path_request_cost.as_f64())),
        ]);
        let mut out = Vec::new();
        rmpv::encode::write_value(&mut out, &map).expect("encoding into a Vec cannot fail");
        out
    }
}

/// A verified synthesis: the tunnel it names, and the remote's extension if
/// it sent one.
#[derive(Debug)]
pub(super) struct TunnelSynthesis {
    pub tunnel_id: Hash,
    pub remote: Option<RemoteTransportInfo>,
}

pub(super) fn synthesis_packet(
    identity: &PrivateIdentity,
    interface_hash: Hash,
    extension: Option<LocalSynthesisInfo>,
) -> Packet {
    let public_identity = identity.as_identity();
    let random_hash = AddressHash::new_from_rand(OsRng);
    let ext_payload = extension.map(|info| info.encode()).unwrap_or_default();

    let mut signed_data = Vec::with_capacity(LEGACY_LEN + ext_payload.len());
    signed_data.extend_from_slice(public_identity.public_key_bytes());
    signed_data.extend_from_slice(public_identity.verifying_key_bytes());
    signed_data.extend_from_slice(interface_hash.as_slice());
    signed_data.extend_from_slice(random_hash.as_slice());
    signed_data.extend_from_slice(&ext_payload);
    let signature = identity.sign(&signed_data);

    let signed_prefix = KEY_SIZE + HASH_SIZE + ADDRESS_HASH_SIZE;
    let mut data = PacketDataBuffer::new_from_slice(&signed_data[..signed_prefix]);
    data.safe_write(&signature.to_bytes());
    data.safe_write(&ext_payload);

    Packet {
        header: Header {
            ifac_flag: IfacFlag::Open,
            header_type: HeaderType::Type1,
            context_flag: ContextFlag::Unset,
            propagation_type: PropagationType::Broadcast,
            destination_type: DestinationType::Plain,
            packet_type: PacketType::Data,
            hops: 0,
        },
        ifac: None,
        destination: create_tunnel_synthesize_destination().desc.address_hash,
        transport: None,
        context: PacketContext::None,
        data,
    }
}

/// Python `tunnel_synthesize_handler` up to the point where it records the
/// tunnel: length bounds, signature over the body and extension, and the
/// extension's fields and types.
pub(super) fn parse_synthesis(data: &[u8]) -> Result<TunnelSynthesis, RnsError> {
    if data.len() > PACKET_MDU || data.len() < LEGACY_LEN {
        return Err(RnsError::PacketError);
    }
    let random_hash_start = KEY_SIZE + HASH_SIZE;
    let signature_start = random_hash_start + ADDRESS_HASH_SIZE;
    let ext_payload = &data[LEGACY_LEN..];

    let identity = Identity::try_new_from_slices(
        &data[..PUBLIC_KEY_LENGTH],
        &data[PUBLIC_KEY_LENGTH..KEY_SIZE],
    )?;
    let signature = Signature::from_slice(&data[signature_start..LEGACY_LEN])
        .map_err(|_| RnsError::CryptoError)?;
    let mut signed_data = Vec::with_capacity(signature_start + ext_payload.len());
    signed_data.extend_from_slice(&data[..signature_start]);
    signed_data.extend_from_slice(ext_payload);
    identity.verify(&signed_data, &signature).map_err(|_| RnsError::IncorrectSignature)?;

    let remote = if ext_payload.is_empty() { None } else { Some(parse_extension(ext_payload)?) };
    Ok(TunnelSynthesis { tunnel_id: Hash::new_from_slice(&data[..random_hash_start]), remote })
}

fn parse_extension(bytes: &[u8]) -> Result<RemoteTransportInfo, RnsError> {
    let mut cursor = std::io::Cursor::new(bytes);
    let value = rmpv::decode::read_value(&mut cursor).map_err(|_| RnsError::PacketError)?;
    let RmpValue::Map(entries) = value else {
        return Err(RnsError::PacketError);
    };
    let field = |key: u64| {
        entries
            .iter()
            .find(|(entry_key, _)| entry_key.as_u64() == Some(key))
            .map(|(_, value)| value)
            .ok_or(RnsError::PacketError)
    };
    let implementation = field(TRANSPORT_IMPL)?;
    let version = field(TRANSPORT_VERS)?;
    let transport = field(TRANSPORT)?;
    let destination_cost = field(DST_COST)?;
    let path_request_cost = field(PR_COST)?;

    let version = version.as_str().and_then(version_tuple).ok_or(RnsError::PacketError)?;
    let implementation = implementation.as_str().ok_or(RnsError::PacketError)?;
    if implementation.is_empty() || sanitize_name(implementation) != implementation {
        return Err(RnsError::PacketError);
    }
    let RmpValue::Boolean(transport_enabled) = *transport else {
        return Err(RnsError::PacketError);
    };
    Ok(RemoteTransportInfo {
        implementation: implementation.to_owned(),
        version,
        transport_enabled,
        destination_cost: float_cost(destination_cost)?,
        path_request_cost: float_cost(path_request_cost)?,
    })
}

/// Python requires `type(cost) == float` and then quantizes it; integers are
/// refused.
fn float_cost(value: &RmpValue) -> Result<StampCost, RnsError> {
    let cost = match value {
        RmpValue::F64(cost) => *cost,
        RmpValue::F32(cost) => f64::from(*cost),
        _ => return Err(RnsError::PacketError),
    };
    StampCost::from_cost(cost).map_err(|_| RnsError::PacketError)
}

fn is_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
}

/// Python `InterfaceAnnounceHandler.sanitize_name`.
pub(super) fn sanitize_name(name: &str) -> String {
    let mut name: String = name.chars().filter(char::is_ascii).collect();
    name = name.trim_matches(|ch: char| ch.is_ascii_whitespace()).to_owned();
    for run in [5usize, 3, 2] {
        name = name.replace(&" ".repeat(run), " ");
    }
    let start = name.find(is_name_char).unwrap_or(name.len());
    let mut name = name[start..].to_owned();
    while name.chars().last().is_some_and(|ch| !is_name_char(ch) && ch != ')') {
        name.pop();
    }
    name
}

/// Python `Discovery.version_tuple`: leading digits of each dot-separated
/// component, stopping at the first component without any.
pub(super) fn version_tuple(version: &str) -> Option<Vec<u64>> {
    let mut components = Vec::new();
    for component in version.trim().split('.') {
        let digits: String = component.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            break;
        }
        components.push(digits.parse().ok()?);
    }
    (!components.is_empty()).then_some(components)
}

impl Transport {
    /// What the peer on `iface` said about itself in an RNS 1.6 tunnel
    /// synthesis, if it sent the extended form.
    pub async fn remote_transport_info(&self, iface: &AddressHash) -> Option<RemoteTransportInfo> {
        let remotes = self.handler.lock().await.tunnel_table.remote_transports();
        remotes.into_iter().find(|(remote_iface, _)| remote_iface == iface).map(|(_, info)| info)
    }

    /// Every interface's remote transport info, including interfaces that
    /// have since closed.
    pub async fn remote_transports(&self) -> Vec<(AddressHash, RemoteTransportInfo)> {
        self.handler.lock().await.tunnel_table.remote_transports()
    }

    /// Number of tunnels this node has recorded from inbound syntheses.
    pub async fn tunnel_count(&self) -> usize {
        self.handler.lock().await.tunnel_table.tunnels.len()
    }
}

impl super::tunnels::TunnelTable {
    /// Evicts per-interface synthesis state for interfaces that are no longer
    /// active in `IfaceManager`, bounding memory growth and resetting reverse
    /// synthesis state when an interface is torn down.
    pub(super) fn prune_inactive_synthesis<F>(&mut self, mut is_active: F) -> usize
    where
        F: FnMut(&AddressHash) -> bool,
    {
        let before = self.synthesis.len();
        self.synthesis.retain(|iface, _| is_active(iface));
        before - self.synthesis.len()
    }
}

#[cfg(test)]
#[path = "tunnel_synthesis_tests.rs"]
mod tests;
