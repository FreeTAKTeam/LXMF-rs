//! A relay gives up on a path as soon as Python does when a Link request it
//! forwarded gets no proof, for example because the destination restarted and
//! is now connected elsewhere.
use super::*;
use crate::iface::InterfaceChannel;
use crate::transport::path_timing::routed_link_proof_wait;

struct Relay {
    transport: Transport,
    requester: InterfaceChannel,
    next: InterfaceChannel,
    destination: AddressHash,
}

/// A relay that has just forwarded a Link request to a destination two hops
/// away, over an interface that needs one second for a full packet.
async fn relay_with_a_pending_link(configure: impl FnOnce(&mut TransportConfig)) -> Relay {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("routed-link-wait", &identity, true);
    config.set_retransmit(true);
    configure(&mut config);
    let transport = Transport::new(config);
    let (requester, mut next) = {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        let channels = (manager.new_channel(16), manager.new_channel(16));
        assert!(manager.set_announce_pacing(*channels.1.address(), 4_000, 2));
        channels
    };
    let owner = PrivateIdentity::new_from_rand(OsRng);
    let owner = SingleInputDestination::new(owner, DestinationName::new("rdo", "object")).desc;
    let next_hop = AddressHash::new_from_rand(OsRng);
    let handler = transport.get_handler();
    assert!(handler.lock().await.path_table.restore_tunnel_path(
        owner.address_hash,
        next_hop,
        2,
        *next.address(),
        Hash::new_from_slice(b"packet"),
        std::time::Instant::now(),
    ));
    let (events, _) = tokio::sync::broadcast::channel(4);
    let mut request = Link::new(owner, events).request();
    request.header.hops = 1;
    handle_link_request_as_intermediate(
        *requester.address(),
        next_hop,
        *next.address(),
        &request,
        &mut handler.lock().await,
    )
    .await;
    let forwarded = next.tx_channel.try_recv().expect("the request is forwarded");
    assert_eq!(forwarded.packet.header.packet_type, PacketType::LinkRequest);
    Relay { transport, requester, next, destination: owner.address_hash }
}

impl Relay {
    async fn gave_up(&self) -> bool {
        let handler = self.transport.get_handler();
        let guard = handler.lock().await;
        guard.path_table.path_is_unresponsive(&self.destination)
    }
}

#[test]
fn the_wait_is_python_s_time_per_hop_and_one_packet() {
    assert_eq!(routed_link_proof_wait(1, 0), Duration::from_secs(6));
    assert_eq!(routed_link_proof_wait(0, 0), Duration::from_secs(6));
    assert_eq!(routed_link_proof_wait(3, 4_000), Duration::from_secs(19));
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_link_request_soon_asks_for_a_new_path() {
    let mut relay = relay_with_a_pending_link(|_| {}).await;
    tokio::time::sleep(Duration::from_millis(12_500)).await;
    assert!(!relay.gave_up().await, "two hops at six seconds, and one for the packet");
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    assert!(relay.gave_up().await);
    let lookup = relay.next.tx_channel.try_recv().expect("a new path is asked for");
    assert_eq!(&lookup.packet.data.as_slice()[..16], relay.destination.as_slice());
    assert!(relay.requester.tx_channel.try_recv().is_err(), "but not from the requester");
}

#[tokio::test(start_paused = true)]
async fn a_configured_wait_replaces_the_default() {
    let relay = relay_with_a_pending_link(|config| config.set_link_proof_timeout_secs(60)).await;
    tokio::time::sleep(Duration::from_secs(58)).await;
    assert!(!relay.gave_up().await);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(relay.gave_up().await);
}
