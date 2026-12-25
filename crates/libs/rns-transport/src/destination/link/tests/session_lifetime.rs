use super::*;
use crate::destination::DestinationName;

const IFACE: AddressHash = AddressHash::new([41; ADDRESS_HASH_SIZE]);

type Events = tokio::sync::broadcast::Receiver<LinkEventData>;

fn link_pair() -> (Link, Link, Events) {
    let signer = PrivateIdentity::new_from_rand(OsRng);
    let identity = *signer.as_identity();
    let destination = DestinationDesc {
        identity,
        address_hash: identity.address_hash,
        name: DestinationName::new("lxmf", "session"),
    };
    let (events, seen) = tokio::sync::broadcast::channel(16);
    let mut local = Link::new(destination, events.clone());
    let request = local.request();
    let peer = Link::new_from_request(&request, signer.sign_key().clone(), destination, events)
        .expect("native responder");
    (local, peer, seen)
}

/// One Link for each time without a session: before the handshake, after either
/// end closed it, and once it starts again.
fn links_without_session() -> Vec<(&'static str, Link, Events)> {
    let mut links = Vec::new();
    let (pending, _, seen) = link_pair();
    links.push(("pending", pending, seen));
    for state in ["closed here", "closed by the peer", "restarted"] {
        let (mut local, mut peer, mut seen) = link_pair();
        assert!(matches!(local.handle_packet(&peer.prove(), IFACE), LinkHandleResult::Activated));
        match state {
            "closed here" => local.close(),
            "closed by the peer" => {
                let close = peer.teardown().expect("close packet");
                local.handle_packet(&close, IFACE);
            }
            _ => {
                local.restart();
                local.request();
            }
        }
        while seen.try_recv().is_ok() {}
        links.push((state, local, seen));
    }
    links
}

#[test]
fn a_link_without_a_session_encrypts_nothing() {
    for (state, link, _) in links_without_session() {
        let mut out = [0u8; PACKET_MDU];
        let sealed = link.encrypt(b"answer", &mut out);
        assert!(matches!(sealed, Err(RnsError::ConnectionError)), "{state}");
        assert!(out.iter().all(|byte| *byte == 0), "{state}: nothing left in the buffer");
        for packet in [
            link.data_packet(b"answer"),
            link.request_packet(b"answer"),
            link.response_packet(b"answer"),
            link.channel_packet(b"answer"),
            link.identify_packet(b"answer"),
        ] {
            assert!(matches!(packet, Err(RnsError::ConnectionError)), "{state}");
        }
    }
}

#[test]
fn a_link_without_a_session_accepts_nothing() {
    let no_key = CachedFernet::new_from_slices(&[0; 32], &[0; 32]);
    for (state, mut link, mut seen) in links_without_session() {
        let status = link.status();
        for (context, plain) in [
            (PacketContext::None, b"data".to_vec()),
            (PacketContext::Request, b"request".to_vec()),
            (PacketContext::LinkClose, link.id().as_slice().to_vec()),
        ] {
            let (mut out, mut opened) = ([0u8; PACKET_MDU], [0u8; PACKET_MDU]);
            let token =
                no_key.encrypt(OsRng, PlainText::from(&plain[..]), &mut out).expect("token");
            let opened = link.decrypt(token.as_bytes(), &mut opened);
            assert!(matches!(opened, Err(RnsError::ConnectionError)), "{state}");
            let packet = Packet {
                header: Header { destination_type: DestinationType::Link, ..Default::default() },
                ifac: None,
                destination: *link.id(),
                transport: None,
                context,
                data: PacketDataBuffer::new_from_slice(token.as_bytes()),
            };
            assert!(matches!(link.handle_packet(&packet, IFACE), LinkHandleResult::None));
            assert!(seen.try_recv().is_err(), "{state}: {context:?} raised an event");
            assert_eq!(link.status(), status, "{state}: {context:?}");
        }
    }
}
