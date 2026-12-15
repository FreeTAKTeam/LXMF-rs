use crate::error::RnsError;
use crate::packet::PacketIfac;
use crate::transport::{IfacContext, IFAC_MIN_SIZE};

/// RNS uses a 16-byte IFAC tag unless an interface explicitly overrides the
/// configured size. The TOML/RNS setting is in bits and is converted to bytes
/// before it reaches the wire codec.
pub const DEFAULT_IFAC_SIZE_BYTES: usize = 16;
pub const MAX_IFAC_SIZE_BYTES: usize = 64;

/// Shared live IFAC state for a carrier and its interface-manager metadata.
/// Keeping the state, violation counter, and carrier default together avoids
/// passing loosely related wire-policy arguments through runtime constructors.
#[derive(Clone)]
pub(crate) struct IfacRuntime {
    pub(crate) state: IfacState,
    pub(crate) violations: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub(crate) default_size_bytes: usize,
}

impl IfacRuntime {
    pub(crate) fn disabled(default_size_bytes: usize) -> Self {
        Self {
            state: std::sync::Arc::new(std::sync::RwLock::new(None)),
            violations: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            default_size_bytes,
        }
    }

    pub(crate) fn from_parts(
        state: IfacState,
        violations: std::sync::Arc<std::sync::atomic::AtomicU64>,
    ) -> Self {
        Self {
            state,
            violations,
            default_size_bytes: DEFAULT_IFAC_SIZE_BYTES,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IfacWireError {
    #[error("IFAC flag is missing on an authenticated interface")]
    MissingFlag,
    #[error("IFAC flag is set on an unauthenticated interface")]
    UnexpectedFlag,
    #[error("IFAC tag or frame is invalid")]
    InvalidTag,
    #[error("IFAC codec failed: {0}")]
    Codec(#[from] RnsError),
}

impl InterfaceSharedConfig {
    /// Build the exact RNS IFAC context represented by this shared config.
    ///
    /// `ifac_size` follows Python Reticulum's configuration contract: it is a
    /// number of bits, while `IfacContext` consumes bytes. A size without credentials is
    /// rejected so a configuration cannot look authenticated while silently
    /// running plaintext.
    pub fn ifac_context(&self) -> Result<Option<IfacContext>, RnsError> {
        self.ifac_context_with_default_size(DEFAULT_IFAC_SIZE_BYTES)
    }

    /// Build an IFAC context using a carrier-specific default when the config
    /// omits `ifac_size`. Python Reticulum assigns this default from the
    /// concrete interface class (for example, 8 bytes for serial/KISS and
    /// 16 bytes for TCP/UDP).
    pub fn ifac_context_with_default_size(
        &self,
        default_size_bytes: usize,
    ) -> Result<Option<IfacContext>, RnsError> {
        let network_name = self.network_name.as_deref().filter(|value| !value.is_empty());
        let passphrase = self.passphrase.as_deref().filter(|value| !value.is_empty());

        if network_name.is_none() && passphrase.is_none() {
            return if self.ifac_size.is_some() {
                Err(RnsError::InvalidArgument)
            } else {
                Ok(None)
            };
        }

        let ifac_size = match self.ifac_size {
            // Pinned Python Reticulum only overrides the carrier default when
            // the configured bit count reaches IFAC_MIN_SIZE * 8; smaller
            // values are ignored. For accepted values it floors to bytes.
            Some(bits) if bits >= (IFAC_MIN_SIZE as u64) * 8 => {
                usize::try_from(bits / 8).map_err(|_| RnsError::InvalidArgument)?
            }
            Some(bits) if bits < (IFAC_MIN_SIZE as u64) * 8 => default_size_bytes,
            Some(_) => return Err(RnsError::InvalidArgument),
            None => default_size_bytes,
        };
        if !(IFAC_MIN_SIZE..=MAX_IFAC_SIZE_BYTES).contains(&ifac_size) {
            return Err(RnsError::InvalidArgument);
        }

        IfacContext::from_network_credentials(ifac_size, network_name, passphrase).map(Some)
    }
}

/// Apply IFAC to a serialized packet before a carrier-specific framing layer.
pub fn encode_ifac(state: &IfacState, raw: &[u8]) -> Result<Vec<u8>, IfacWireError> {
    let guard = state.read().map_err(|_| RnsError::ConnectionError)?;
    match guard.as_ref() {
        Some(context) => context.encode(raw).map_err(IfacWireError::Codec),
        None => {
            if raw.first().is_some_and(|byte| byte & 0x80 != 0) {
                Err(IfacWireError::UnexpectedFlag)
            } else {
                Ok(raw.to_vec())
            }
        }
    }
}

/// Authenticate and remove IFAC before packet deserialization.
pub fn decode_ifac(state: &IfacState, raw: &[u8]) -> Result<Vec<u8>, IfacWireError> {
    let guard = state.read().map_err(|_| RnsError::ConnectionError)?;
    decode_ifac_with_context(guard.as_ref(), raw)
}

fn decode_ifac_with_context(
    context: Option<&IfacContext>,
    raw: &[u8],
) -> Result<Vec<u8>, IfacWireError> {
    let authenticated = raw.first().is_some_and(|byte| byte & 0x80 != 0);
    match context {
        Some(context) => {
            if !authenticated {
                return Err(IfacWireError::MissingFlag);
            }
            let decoded = match context.decode(raw) {
                Ok(decoded) => decoded,
                Err(RnsError::InvalidArgument) => return Err(IfacWireError::InvalidTag),
                Err(error) => return Err(IfacWireError::Codec(error)),
            };
            decoded.ok_or(IfacWireError::InvalidTag)
        }
        None => {
            if authenticated {
                Err(IfacWireError::UnexpectedFlag)
            } else {
                Ok(raw.to_vec())
            }
        }
    }
}

/// Serialize a packet and apply the interface's live IFAC policy.
pub fn encode_packet_ifac(
    state: &IfacState,
    packet: &Packet,
) -> Result<Vec<u8>, IfacWireError> {
    let mut raw = Vec::new();
    let mut framed = Vec::new();
    encode_packet_ifac_into(state, packet, &mut raw, &mut framed)?;
    // `framed` is only populated when IFAC is active.
    Ok(if framed.is_empty() { raw } else { framed })
}

/// Reusable-buffer form of [`encode_packet_ifac`] for carrier TX loops.
///
/// `raw` receives the serialized packet and, only when IFAC is active,
/// `framed` receives the authenticated frame; both are overwritten and keep
/// their capacity across calls. The returned slice borrows whichever buffer
/// holds the bytes to put on the wire.
pub fn encode_packet_ifac_into<'a>(
    state: &IfacState,
    packet: &Packet,
    raw: &'a mut Vec<u8>,
    framed: &'a mut Vec<u8>,
) -> Result<&'a [u8], IfacWireError> {
    raw.clear();
    packet.write_bytes_to(raw).map_err(IfacWireError::Codec)?;
    let guard = state.read().map_err(|_| RnsError::ConnectionError)?;
    match guard.as_ref() {
        Some(context) => {
            context.encode_into(raw, framed)?;
            Ok(framed.as_slice())
        }
        None if raw.first().is_some_and(|byte| byte & 0x80 != 0) => {
            Err(IfacWireError::UnexpectedFlag)
        }
        None => {
            framed.clear();
            Ok(raw.as_slice())
        }
    }
}

/// Authenticate a carrier payload and deserialize only the authenticated
/// packet bytes. This is deliberately the only packet admission helper used
/// by carrier receive loops.
pub fn decode_packet_ifac(state: &IfacState, raw: &[u8]) -> Result<Packet, IfacWireError> {
    // Hold one policy snapshot across wire decoding and provenance marking.
    // Reconfiguration must not change the context between those decisions.
    let (raw, authenticated) = {
        let context = state.read().map_err(|_| RnsError::ConnectionError)?;
        let authenticated = context.is_some();
        (decode_ifac_with_context(context.as_ref(), raw)?, authenticated)
    };
    let mut packet = Packet::from_bytes(&raw).map_err(IfacWireError::Codec)?;
    if authenticated {
        // `Packet::header.ifac_flag` describes the packet bytes after IFAC has
        // been removed. Keep the wire-authentication fact as non-serialized
        // metadata so transport admission does not mistake a verified frame
        // for a missing IFAC header.
        packet.ifac = Some(PacketIfac::new_from_slice(&[]));
    }
    Ok(packet)
}

pub fn is_ifac_violation(error: &IfacWireError) -> bool {
    matches!(
        error,
        IfacWireError::MissingFlag
            | IfacWireError::UnexpectedFlag
            | IfacWireError::InvalidTag
    )
}

/// Record a carrier-level IFAC rejection while keeping the payload private.
pub fn record_ifac_violation(
    counter: &std::sync::atomic::AtomicU64,
    error: &IfacWireError,
) {
    counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    log::debug!("IFAC wire frame rejected: {error}");
}

#[cfg(test)]
mod ifac_wire_tests {
    use super::*;

    fn state(config: InterfaceSharedConfig) -> IfacState {
        std::sync::Arc::new(std::sync::RwLock::new(
            config.ifac_context().expect("IFAC config").clone(),
        ))
    }

    #[test]
    fn configured_size_matches_python_bit_contract() {
        let config = InterfaceSharedConfig {
            ifac_size: Some(16),
            network_name: Some("field-net".to_string()),
            ..InterfaceSharedConfig::default()
        };
        assert_eq!(config.ifac_context().expect("context").expect("enabled").ifac_size(), 2);
    }

    #[test]
    fn missing_credentials_fail_closed_and_python_size_coercion_is_preserved() {
        assert!(InterfaceSharedConfig {
            ifac_size: Some(16),
            ..InterfaceSharedConfig::default()
        }
        .ifac_context()
        .is_err());
        let below_minimum = InterfaceSharedConfig {
            ifac_size: Some(7),
            network_name: Some("field-net".to_string()),
            ..InterfaceSharedConfig::default()
        };
        assert_eq!(
            below_minimum
                .ifac_context_with_default_size(16)
                .expect("Python ignores below-minimum size")
                .expect("credentials still enable IFAC")
                .ifac_size(),
            16
        );
    }

    #[test]
    fn authenticated_state_rejects_plaintext_and_bad_tag() {
        let config = InterfaceSharedConfig {
            network_name: Some("field-net".to_string()),
            ..InterfaceSharedConfig::default()
        };
        let state = state(config);
        let raw = [0x01_u8; 32];
        assert!(matches!(decode_ifac(&state, &raw), Err(IfacWireError::MissingFlag)));
        let mut framed = encode_ifac(&state, &raw).expect("encode");
        framed[2] ^= 1;
        assert!(matches!(decode_ifac(&state, &framed), Err(IfacWireError::InvalidTag)));
    }

    #[test]
    fn authenticated_state_rejects_truncated_and_invalid_length_frames() {
        let config = InterfaceSharedConfig {
            network_name: Some("field-net".to_string()),
            ..InterfaceSharedConfig::default()
        };
        let state = state(config);
        let framed = encode_ifac(&state, &[0x01_u8; 32]).expect("encode");

        assert!(matches!(decode_ifac(&state, &framed[..1]), Err(IfacWireError::InvalidTag)));
        assert!(matches!(
            decode_ifac(&state, &framed[..framed.len() - 1]),
            Err(IfacWireError::InvalidTag)
        ));
        assert!(matches!(
            decode_ifac(&state, &[0x80, 0x01]),
            Err(IfacWireError::InvalidTag)
        ));
        assert!(is_ifac_violation(&IfacWireError::InvalidTag));
    }

    #[test]
    fn unauthenticated_state_rejects_authenticated_frames() {
        let authenticated = state(InterfaceSharedConfig {
            network_name: Some("field-net".to_string()),
            ..InterfaceSharedConfig::default()
        });
        let plain = std::sync::Arc::new(std::sync::RwLock::new(None));
        let framed = encode_ifac(&authenticated, &[0x01_u8; 32]).expect("encode");
        assert!(matches!(decode_ifac(&plain, &framed), Err(IfacWireError::UnexpectedFlag)));
    }

    #[test]
    fn unauthenticated_state_accepts_plaintext_frames() {
        let plain = std::sync::Arc::new(std::sync::RwLock::new(None));
        let raw = [0x01_u8; 32];
        assert_eq!(decode_ifac(&plain, &raw).expect("plaintext frame"), raw);
    }

    #[test]
    fn packet_decode_keeps_ifac_policy_and_authentication_provenance_together() {
        let packet = Packet {
            destination: crate::hash::AddressHash::new_from_slice(&[0x42; 16]),
            data: crate::packet::PacketDataBuffer::new_from_slice(b"packet-ifac-test"),
            ..Packet::default()
        };
        let raw = packet.to_bytes().expect("serialize packet");
        let authenticated = state(InterfaceSharedConfig {
            network_name: Some("field-net".to_string()),
            ..InterfaceSharedConfig::default()
        });
        let framed = encode_packet_ifac(&authenticated, &packet).expect("encode IFAC packet");

        assert!(matches!(
            decode_packet_ifac(&authenticated, &raw),
            Err(IfacWireError::MissingFlag)
        ));
        let decoded = decode_packet_ifac(&authenticated, &framed).expect("decode IFAC packet");
        assert_eq!(decoded.data.as_slice(), b"packet-ifac-test");
        assert_eq!(decoded.ifac.map(|ifac| ifac.length), Some(0));

        let plaintext = std::sync::Arc::new(std::sync::RwLock::new(None));
        assert!(matches!(
            decode_packet_ifac(&plaintext, &framed),
            Err(IfacWireError::UnexpectedFlag)
        ));
        let decoded_plaintext = decode_packet_ifac(&plaintext, &raw).expect("decode plaintext");
        assert!(decoded_plaintext.ifac.is_none());
    }

    #[test]
    fn python_non_byte_aligned_ifac_bits_floor_to_bytes() {
        let config = InterfaceSharedConfig {
            ifac_size: Some(9),
            passphrase: Some("test-ifac-passphrase".to_string()),
            ..InterfaceSharedConfig::default()
        };

        let context = config
            .ifac_context_with_default_size(16)
            .expect("pinned Python accepts 9 IFAC bits")
            .expect("passphrase enables IFAC");

        assert_eq!(context.ifac_size(), 1);

        let largest = InterfaceSharedConfig { ifac_size: Some(519), ..config.clone() }
            .ifac_context_with_default_size(16)
            .expect("pinned Python floors 519 bits to the 64-byte maximum")
            .expect("passphrase enables IFAC");
        assert_eq!(largest.ifac_size(), 64);

        let too_large = InterfaceSharedConfig { ifac_size: Some(520), ..config };
        assert!(too_large.ifac_context_with_default_size(16).is_err());
    }
}
