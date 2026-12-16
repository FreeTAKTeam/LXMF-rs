//! Issue #522: the production TCP TX path reuses its serialization, IFAC and
//! HDLC buffers across packets without changing the bytes on the wire.

use std::sync::{Arc, RwLock};

use super::{tcp_wire_buffer_capacity, TcpTxBuffers};
use crate::buffer::OutputBuffer;
use crate::iface::hdlc::Hdlc;
use crate::iface::{encode_packet_ifac, encode_packet_ifac_into, IfacState, IfacWireError};
use crate::packet::{Packet, PacketDataBuffer};
use crate::transport::IfacContext;

const MTU: usize = 4096;

fn disabled() -> IfacState {
    Arc::new(RwLock::new(None))
}

fn authenticated() -> IfacState {
    Arc::new(RwLock::new(Some(
        IfacContext::from_network_credentials(16, Some("tx-reuse-net"), Some("secret"))
            .expect("IFAC context"),
    )))
}

fn packet(payload: &[u8]) -> Packet {
    Packet { data: PacketDataBuffer::new_from_slice(payload), ..Default::default() }
}

/// Reference framing built from the allocating public helpers.
fn reference_wire(state: &IfacState, packet: &Packet) -> Vec<u8> {
    let framed = encode_packet_ifac(state, packet).expect("reference IFAC");
    let mut wire = vec![0_u8; tcp_wire_buffer_capacity(framed.len())];
    let len = {
        let mut output = OutputBuffer::new(&mut wire);
        Hdlc::encode(&framed, &mut output).expect("reference HDLC");
        output.offset()
    };
    wire.truncate(len);
    wire
}

/// Payloads covering long, short and fully-escaped frames, sent largest first
/// so any stale tail from a previous packet would show up in a later one.
fn mixed_payloads() -> Vec<Vec<u8>> {
    vec![vec![0x7e; 400], b"short".to_vec(), vec![0x7d; 64], (0..=255).collect(), vec![0x42; 1]]
}

#[test]
fn reused_tx_buffers_match_allocating_encoder_for_every_frame_shape() {
    for state in [disabled(), authenticated()] {
        let mut buffers = TcpTxBuffers::default();
        for payload in mixed_payloads() {
            let packet = packet(&payload);
            let expected = reference_wire(&state, &packet);
            let (raw_len, wire) =
                buffers.encode_ifac_packet(&packet, MTU, &state).expect("encode reused");
            assert_eq!(raw_len, packet.serialized_len().expect("len"));
            assert_eq!(wire, expected.as_slice());
        }
    }
}

#[test]
fn production_tx_path_stops_allocating_after_the_largest_frame() {
    for (state, ifac_active) in [(disabled(), false), (authenticated(), true)] {
        let mut buffers = TcpTxBuffers::default();
        let largest = packet(&[0x7e; 400]);
        buffers.encode_ifac_packet(&largest, MTU, &state).expect("warm up");
        let raw = (buffers.raw.as_ptr(), buffers.raw.capacity());
        let ifac = (buffers.ifac.as_ptr(), buffers.ifac.capacity());
        let wire = (buffers.wire.as_ptr(), buffers.wire.capacity());
        assert_eq!(buffers.ifac.capacity() > 0, ifac_active, "IFAC scratch is lazy");

        for payload in mixed_payloads() {
            buffers.encode_ifac_packet(&packet(&payload), MTU, &state).expect("encode");
            assert_eq!((buffers.raw.as_ptr(), buffers.raw.capacity()), raw);
            assert_eq!((buffers.wire.as_ptr(), buffers.wire.capacity()), wire);
            if ifac_active {
                assert_eq!((buffers.ifac.as_ptr(), buffers.ifac.capacity()), ifac);
            }
        }
    }
}

#[test]
fn reusable_ifac_encoder_overwrites_previous_contents_and_keeps_policy() {
    let mut raw = vec![0xaa; 900];
    let mut framed = vec![0xbb; 900];
    let small = packet(b"x");

    let plain = encode_packet_ifac_into(&disabled(), &small, &mut raw, &mut framed)
        .expect("plain")
        .to_vec();
    assert_eq!(plain, small.to_bytes().expect("bytes"));
    assert!(framed.is_empty(), "plaintext egress must not leave stale IFAC bytes");

    let state = authenticated();
    let authenticated = encode_packet_ifac_into(&state, &small, &mut raw, &mut framed)
        .expect("authenticated")
        .to_vec();
    assert_eq!(authenticated, encode_packet_ifac(&state, &small).expect("reference"));

    let mut flagged = small.clone();
    flagged.header.ifac_flag = crate::packet::IfacFlag::Authenticated;
    assert!(matches!(
        encode_packet_ifac_into(&disabled(), &flagged, &mut raw, &mut framed),
        Err(IfacWireError::UnexpectedFlag)
    ));
}
