//! Relayed lookups over an interface's announce budget wait for it (#858).

use super::*;
use crate::hash::ADDRESS_HASH_SIZE;
use crate::packet::Header;

const LIFETIME: Duration = Duration::from_secs(30);

fn hash(byte: u8) -> AddressHash {
    AddressHash::new([byte; ADDRESS_HASH_SIZE])
}

/// 67 bytes on the wire, as an unstamped request with a transport id.
fn lookup(byte: u8) -> Packet {
    Packet {
        header: Header { packet_type: PacketType::Data, ..Default::default() },
        data: crate::packet::PacketDataBuffer::new_from_slice(&[byte; 3 * ADDRESS_HASH_SIZE]),
        ..Packet::default()
    }
}

/// One outgoing interface at `bitrate` and 2%, which has just spent its budget.
struct Relay {
    manager: InterfaceManager,
    out: InterfaceChannel,
    wait: Duration,
}

impl Relay {
    fn new(bitrate: u64) -> Self {
        let mut manager = InterfaceManager::new(16);
        let out = manager.new_channel(4_096);
        assert!(manager.set_announce_pacing(out.address, bitrate, 2));
        let wait = announce_wait(&lookup(0), bitrate, 2);
        manager.ifaces[0].announce_allowed_at = Instant::now() + wait;
        Self { manager, out, wait }
    }

    async fn relay(&mut self, requester: u8, destination: u8) -> TxDispatchTrace {
        let message = TxMessage {
            tx_type: TxMessageType::Broadcast(Some(hash(requester))),
            packet: lookup(destination),
        };
        self.manager.relay_path_request(message, None, LIFETIME).await
    }

    fn queue_announce(&mut self, byte: u8) {
        let mut packet = lookup(byte);
        packet.header.packet_type = PacketType::Announce;
        packet.destination = hash(byte);
        let message = Arc::new(TxMessage { tx_type: TxMessageType::Broadcast(None), packet });
        assert!(InterfaceManager::queue_announce(
            &mut self.manager.ifaces[0],
            message,
            Instant::now()
        ));
    }

    /// The first byte of each packet sent in the next `turns` turns.
    async fn sent_in(&mut self, turns: u32) -> Vec<u8> {
        for _ in 0..turns {
            tokio::time::advance(self.wait).await;
            self.manager.release_queued_announces().await;
        }
        std::iter::from_fn(|| self.out.tx_channel.try_recv().ok())
            .map(|message| message.packet.data.as_slice()[0])
            .collect()
    }
}

#[tokio::test(start_paused = true)]
async fn a_lookup_over_budget_waits_and_the_budget_stays_the_same() {
    let mut relay = Relay::new(10_000_000);
    for destination in 1..=20 {
        let trace = relay.relay(100, destination).await;
        assert_eq!((trace.sent_ifaces, trace.queued_ifaces, trace.failed_ifaces), (0, 1, 0));
    }
    assert!(relay.out.tx_channel.try_recv().is_err(), "nothing leaves over budget");
    assert_eq!(relay.sent_in(1).await, [1], "one per 2.7 ms at 10 Mbit/s and 2%");
    assert_eq!(relay.sent_in(4).await, [2, 3, 4, 5]);
    assert_eq!(relay.sent_in(100).await, (6..=20).collect::<Vec<_>>());
    assert_eq!(relay.manager.path_request_releases().count(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_slow_interface_takes_only_what_it_can_send_in_time() {
    // 22 seconds of budget for each lookup.
    let mut relay = Relay::new(1_200);
    assert_eq!(relay.relay(100, 1).await.queued_ifaces, 1);
    let refused = relay.relay(100, 2).await;
    assert_eq!((refused.queued_ifaces, refused.failed_ifaces), (0, 1));
    assert_eq!(relay.sent_in(1).await, [1]);
    assert_eq!(relay.relay(100, 2).await.queued_ifaces, 1, "there is room again");
}

#[tokio::test(start_paused = true)]
async fn one_requester_cannot_keep_the_others_waiting() {
    let mut relay = Relay::new(62_500);
    let mut flood = 0;
    while relay.relay(100, 1).await.queued_ifaces == 1 {
        flood += 1;
    }
    assert!((60..=70).contains(&flood), "30 seconds at 2.3 per second, got {flood}");
    assert_eq!(relay.relay(101, 2).await.queued_ifaces, 1, "another requester still has room");
    assert_eq!(relay.relay(101, 3).await.queued_ifaces, 1);
    assert_eq!(relay.sent_in(5).await, [1, 2, 1, 3, 1]);
}

#[tokio::test(start_paused = true)]
async fn one_requester_has_at_most_1024_lookups_waiting() {
    let mut relay = Relay::new(1_000_000_000);
    for _ in 0..1_024 {
        assert_eq!(relay.relay(100, 1).await.queued_ifaces, 1);
    }
    assert_eq!(relay.relay(100, 1).await.failed_ifaces, 1);
}

#[tokio::test(start_paused = true)]
async fn waiting_announces_and_lookups_take_turns() {
    let mut relay = Relay::new(62_500);
    for announce in [201, 202, 203] {
        relay.queue_announce(announce);
    }
    for destination in [1, 2] {
        assert_eq!(relay.relay(100, destination).await.queued_ifaces, 1);
    }
    assert_eq!(relay.sent_in(6).await, [1, 201, 2, 202, 203]);
}

#[tokio::test(start_paused = true)]
async fn an_answered_or_expired_lookup_never_leaves() {
    let mut relay = Relay::new(10_000_000);
    for destination in [1, 2] {
        assert_eq!(relay.relay(100, destination).await.queued_ifaces, 1);
    }
    relay.manager.forget_queued_path_requests(&hash(1));
    assert_eq!(relay.sent_in(3).await, [2]);

    relay.manager.ifaces[0].announce_allowed_at = Instant::now() + relay.wait;
    assert_eq!(relay.relay(100, 3).await.queued_ifaces, 1);
    tokio::time::advance(LIFETIME).await;
    assert!(relay.sent_in(3).await.is_empty(), "its requester stopped waiting");
}

#[tokio::test(start_paused = true)]
async fn egress_control_also_holds_for_waiting_lookups() {
    let mut relay = Relay::new(10_000_000);
    let limited = InterfaceSharedConfig {
        egress_control: Some(true),
        ec_pr_freq: Some(0.5),
        ..Default::default()
    };
    assert!(relay.manager.set_shared_config(relay.out.address, limited));
    for destination in 1..=20 {
        assert_eq!(relay.relay(100, destination).await.queued_ifaces, 1);
    }
    assert_eq!(relay.sent_in(20).await.len(), OUTGOING_PR_MIN_LIMIT_SAMPLES);
}
