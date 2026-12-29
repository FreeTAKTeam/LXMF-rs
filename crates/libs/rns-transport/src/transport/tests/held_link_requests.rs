//! A relay keeps a Link request whose path ends at a closed connection until it
//! has found the destination again (#889).
use super::*;
use crate::iface::{IfaceRole, IfaceSource, InterfaceChannel};
use crate::transport::path::handle_link_request;

struct Net {
    relay: Transport,
    client: InterfaceChannel,
    /// The owner's connection before and after its restart.
    old: InterfaceChannel,
    new: InterfaceChannel,
    owner: SingleInputDestination,
}

async fn net(client_mode: InterfaceMode) -> Net {
    let identity = PrivateIdentity::new_from_name("held-link-requests");
    let mut config = TransportConfig::new("relay", &identity, true);
    config.set_transport_enabled(true);
    let relay = Transport::new(config);
    let manager = relay.iface_manager();
    let mut manager = manager.lock().await;
    let mut channel = |mode| manager.new_channel_with_role_and_mode(16, IfaceRole::Unicast, mode);
    let client = channel(client_mode);
    let (old, new) = (channel(InterfaceMode::Full), channel(InterfaceMode::Full));
    drop(manager);
    let owner = SingleInputDestination::new(
        PrivateIdentity::new_from_rand(OsRng),
        DestinationName::new("lxmf", "delivery"),
    );
    let mut net = Net { relay, client, old, new, owner };
    let old = net.old.address;
    net.answer_on(old).await;
    net
}

impl Net {
    /// The owner answers a path request over `iface`.
    async fn answer_on(&mut self, iface: AddressHash) {
        let mut answer = self.owner.announce(OsRng, None).expect("announce");
        answer.context = PacketContext::PathResponse;
        answer.header.hops = 1;
        let handler = self.relay.get_handler();
        handle_announce(&answer, handler.lock().await, iface, IfaceSource::None).await;
    }

    fn request(&self) -> Packet {
        let (events, _) = tokio::sync::broadcast::channel(4);
        let mut request = Link::new(self.owner.desc, events).request();
        request.header.header_type = HeaderType::Type2;
        request.header.hops = 2;
        request.transport =
            Some(*PrivateIdentity::new_from_name("held-link-requests").address_hash());
        request
    }

    async fn receive(&self, request: &Packet) {
        let handler = self.relay.get_handler();
        handle_link_request(request, self.client.address, handler.lock().await).await;
    }
}

/// What was sent on `channel` since the last call.
fn sent(channel: &mut InterfaceChannel) -> (usize, Vec<Packet>) {
    let mut packets = Vec::new();
    while let Ok(message) = channel.tx_channel.try_recv() {
        packets.push(message.packet.clone());
    }
    let all = packets.len();
    packets.retain(|packet| packet.header.packet_type == PacketType::LinkRequest);
    (all - packets.len(), packets)
}

#[tokio::test(start_paused = true)]
async fn a_link_request_follows_an_owner_that_restarted() {
    for path_already_removed in [false, true] {
        let mut net = net(InterfaceMode::Gateway).await;
        net.old.stop.cancel();
        if path_already_removed {
            super::jobs::handle_cleanup(net.relay.get_handler().lock().await).await;
        }
        let (first, second) = (net.request(), net.request());
        net.receive(&first).await;
        net.receive(&second).await;
        assert_eq!(sent(&mut net.new), (1, vec![]), "one lookup for both, and nothing lost");

        let new = net.new.address;
        net.answer_on(new).await;
        let (_, forwarded) = sent(&mut net.new);
        let ids: Vec<_> = forwarded.iter().map(LinkId::from).collect();
        assert_eq!(ids, [LinkId::from(&first), LinkId::from(&second)]);
        assert!(forwarded.iter().all(|packet| packet.transport.is_none()), "last hop is direct");
        let handler = net.relay.get_handler();
        assert!(ids.iter().all(|id| handler.try_lock().expect("idle").link_table.knows(id)));

        net.answer_on(new).await;
        assert!(sent(&mut net.new).1.is_empty(), "sent on once");
    }
}

#[tokio::test(start_paused = true)]
async fn an_owner_that_is_still_starting_is_asked_for_again() {
    let mut net = net(InterfaceMode::Gateway).await;
    net.old.stop.cancel();
    net.receive(&net.request()).await;
    net.receive(&net.request()).await;
    assert_eq!(sent(&mut net.new).0, 1);
    // The worker of the relay runs by itself.
    tokio::time::sleep(Duration::from_millis(5_900)).await;
    assert_eq!(sent(&mut net.new), (2, vec![]), "again after 2 and 4 seconds");
    let new = net.new.address;
    net.answer_on(new).await;
    assert_eq!(sent(&mut net.new).1.len(), 2);
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(sent(&mut net.new).0, 0, "found, so not asked for any more");
}

#[tokio::test(start_paused = true)]
async fn a_held_link_request_expires_and_the_next_one_searches_again() {
    let mut net = net(InterfaceMode::Gateway).await;
    net.old.stop.cancel();
    net.receive(&net.request()).await;
    assert_eq!(sent(&mut net.new).0, 1);
    tokio::time::sleep(Duration::from_secs(6)).await;
    sent(&mut net.new);
    let late = net.request();
    net.receive(&late).await;
    assert_eq!(sent(&mut net.new).0, 1);
    let new = net.new.address;
    net.answer_on(new).await;
    let (_, forwarded) = sent(&mut net.new);
    assert_eq!(forwarded.iter().map(LinkId::from).collect::<Vec<_>>(), [LinkId::from(&late)]);
}

#[tokio::test(start_paused = true)]
async fn a_search_goes_on_when_the_request_that_began_it_expires() {
    let mut net = net(InterfaceMode::Gateway).await;
    net.old.stop.cancel();
    net.receive(&net.request()).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    net.receive(&net.request()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    sent(&mut net.new);
    net.receive(&net.request()).await;
    assert_eq!(sent(&mut net.new).0, 1);
}

#[tokio::test(start_paused = true)]
async fn only_requests_for_this_relay_from_searching_interfaces_are_held() {
    let other = AddressHash::new_from_rand(OsRng);
    let relay = *PrivateIdentity::new_from_name("held-link-requests").address_hash();
    for (mode, next_hop) in [
        (InterfaceMode::Gateway, None),
        (InterfaceMode::Gateway, Some(other)),
        // Its path requests for unknown destinations are not relayed either.
        (InterfaceMode::Full, Some(relay)),
    ] {
        let mut net = net(mode).await;
        net.old.stop.cancel();
        let mut request = net.request();
        request.transport = next_hop;
        net.receive(&request).await;
        assert_eq!(sent(&mut net.new), (0, vec![]), "{mode:?} {next_hop:?}");
        let new = net.new.address;
        net.answer_on(new).await;
        assert!(sent(&mut net.new).1.is_empty(), "{mode:?} {next_hop:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_live_path_is_used_without_a_lookup() {
    let mut net = net(InterfaceMode::Gateway).await;
    net.receive(&net.request()).await;
    assert_eq!(sent(&mut net.new), (0, vec![]));
    assert_eq!(sent(&mut net.old).1.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_number_of_held_link_requests_is_bounded() {
    let mut net = net(InterfaceMode::Gateway).await;
    net.old.stop.cancel();
    let request = net.request();
    for _ in 0..1_025 {
        net.receive(&request).await;
    }
    let new = net.new.address;
    let handler = net.relay.get_handler();
    assert_eq!(handler.lock().await.link_table.held.len(), 1_024);
    net.answer_on(new).await;
    assert_eq!(handler.lock().await.link_table.held.len(), 0);
}
