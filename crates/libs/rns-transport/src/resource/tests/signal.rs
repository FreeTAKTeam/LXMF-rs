use super::*;

#[test]
fn a_completed_inbound_resource_carries_the_links_last_signal() {
    let (mut sender_link, mut receiver_link) = resource_link_pair();
    let mut sender = ResourceManager::new_with_config(Duration::from_secs(30), 8);
    let mut receiver = ResourceManager::new_with_config(Duration::from_secs(30), 8);
    let payload = vec![0x5a; 700];
    let (original_hash, advertisement) =
        sender.start_send(&sender_link, payload.clone(), None).expect("start resource");
    sender.confirm_outbound_dispatch(original_hash, true);
    let heard = crate::transport::PacketSignal { rssi: Some(-101.0), snr: Some(-3.5), q: Some(28.9) };
    receiver_link.note_signal(Some(heard));

    let mut to_receiver = vec![advertisement];
    let mut delivered = None;
    for _ in 0..1_000 {
        if to_receiver.is_empty() {
            break;
        }
        let mut to_sender = Vec::new();
        for packet in std::mem::take(&mut to_receiver) {
            let plain = decrypt_link_packet(&receiver_link, &packet);
            to_sender.extend(receiver.handle_packet(&plain, &mut receiver_link));
        }
        for event in receiver.drain_events() {
            if let ResourceEventKind::Complete(complete) = event.kind {
                delivered = Some(complete);
            }
        }
        for packet in to_sender {
            let plain = decrypt_link_packet(&sender_link, &packet);
            to_receiver.extend(sender.handle_packet(&plain, &mut sender_link));
        }
        sender.drain_events();
    }

    let complete = delivered.expect("the transfer completes");
    assert_eq!(complete.data, payload);
    assert_eq!(complete.signal, Some(heard), "the link's last signal rides with the completed transfer");
}

fn transfer(
    sender_link: &mut Link,
    receiver_link: &mut Link,
    payload: Vec<u8>,
) -> Vec<ResourceEvent> {
    let mut sender = ResourceManager::new_with_config(Duration::from_secs(30), 8);
    let mut receiver = ResourceManager::new_with_config(Duration::from_secs(30), 8);
    let (original_hash, advertisement) =
        sender.start_send(sender_link, payload, None).expect("start resource");
    sender.confirm_outbound_dispatch(original_hash, true);
    let mut to_receiver = vec![advertisement];
    for _ in 0..1_000 {
        if to_receiver.is_empty() {
            break;
        }
        let mut to_sender = Vec::new();
        for packet in std::mem::take(&mut to_receiver) {
            let plain = decrypt_link_packet(receiver_link, &packet);
            to_sender.extend(receiver.handle_packet(&plain, receiver_link));
        }
        for packet in to_sender {
            let plain = decrypt_link_packet(sender_link, &packet);
            to_receiver.extend(sender.handle_packet(&plain, sender_link));
        }
        sender.drain_events();
    }
    receiver.drain_events()
}

// Issue #824: an LXMF peer tears the sync link down as soon as it holds the
// resource proof. Closing resets the link's identity, so the identity the
// peer proved must ride on the completion event the daemon reads afterwards.
#[test]
fn a_completed_inbound_resource_keeps_the_identity_proved_on_its_link() {
    let (mut sender_link, mut receiver_link) = resource_link_pair();
    let peer = PrivateIdentity::new_from_rand(OsRng);
    let identify = sender_link
        .identify_packet(&sender_link.identify_payload(&peer))
        .expect("identify packet");
    receiver_link.handle_packet(&identify, AddressHash::new_from_rand(OsRng));
    assert!(receiver_link.identified_peer_identity().is_some());

    let payload = vec![0x6b; 700];
    let events = transfer(&mut sender_link, &mut receiver_link, payload.clone());
    receiver_link.close();
    assert!(receiver_link.identified_peer_identity().is_none(), "closing clears the link");

    let complete = events
        .into_iter()
        .find_map(|event| match event.kind {
            ResourceEventKind::Complete(complete) => Some(complete),
            _ => None,
        })
        .expect("the transfer completes");
    assert_eq!(complete.data, payload);
    assert_eq!(complete.peer_identity_hash, Some(peer.as_identity().address_hash));
}

#[test]
fn a_resource_on_an_unidentified_link_names_no_peer_identity() {
    let (mut sender_link, mut receiver_link) = resource_link_pair();
    let events = transfer(&mut sender_link, &mut receiver_link, vec![0x6c; 300]);
    let complete = events
        .into_iter()
        .find_map(|event| match event.kind {
            ResourceEventKind::Complete(complete) => Some(complete),
            _ => None,
        })
        .expect("the transfer completes");
    assert_eq!(complete.peer_identity_hash, None);
}
