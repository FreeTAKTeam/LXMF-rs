use super::*;
use crate::iface::{InterfaceChannel, TxMessageType};
use crate::packet::{Packet, PacketDataBuffer};
use tokio::time::Instant;

fn direct(address: AddressHash, value: u8) -> TxMessage {
    TxMessage {
        tx_type: TxMessageType::Direct(address),
        packet: Packet { data: PacketDataBuffer::new_from_slice(&[value]), ..Default::default() },
    }
}

fn full_interface() -> (InterfaceManager, InterfaceChannel, AddressHash) {
    let mut manager = InterfaceManager::new(8);
    let channel = manager.new_channel(1);
    let address = *channel.address();
    (manager, channel, address)
}

#[tokio::test]
async fn direct_packets_to_a_full_queue_are_parked_in_order_without_waiting() {
    let (mut manager, mut channel, address) = full_interface();
    let started = Instant::now();
    for value in 0..8 {
        assert_eq!(manager.send(direct(address, value)).await.sent_ifaces, 1);
    }
    assert!(started.elapsed() < TX_ENQUEUE_TIMEOUT / 2, "dispatch waited for a full queue");

    for value in 0..8 {
        let sent = channel.tx_channel.recv().await.expect("parked packet");
        assert_eq!(sent.packet.data.as_slice(), &[value], "parked packets keep their order");
    }
}

#[tokio::test]
async fn parked_packets_are_bounded_and_expire() {
    let (mut manager, mut channel, address) = full_interface();
    for _ in 0..=MAX_PARKED_DIRECT_PACKETS {
        assert_eq!(manager.send(direct(address, 1)).await.sent_ifaces, 1);
    }
    let refused = manager.send(direct(address, 2)).await;
    assert_eq!((refused.sent_ifaces, refused.failed_ifaces), (0, 1));

    tokio::time::sleep(TX_ENQUEUE_TIMEOUT * 2).await;
    assert!(channel.tx_channel.try_recv().is_ok(), "the queued packet is still there");
    assert!(channel.tx_channel.try_recv().is_err(), "parked packets expired");
    assert_eq!(manager.send(direct(address, 3)).await.sent_ifaces, 1);
    assert_eq!(manager.send(direct(address, 4)).await.sent_ifaces, 1, "slots were released");
}

#[tokio::test]
async fn a_stalled_queue_costs_a_local_sender_one_wait() {
    let (mut manager, mut channel, address) = full_interface();
    assert!(manager.full_tx_queue(&address).is_none(), "an empty queue has room");
    manager.send(direct(address, 1)).await;

    assert!(!manager.full_tx_queue(&address).expect("full").wait_for_room().await);
    let started = Instant::now();
    assert!(!manager.full_tx_queue(&address).expect("full").wait_for_room().await);
    assert!(started.elapsed() < TX_ENQUEUE_TIMEOUT / 2, "the stall is remembered");

    channel.tx_channel.recv().await.expect("the peer reads again");
    assert!(manager.full_tx_queue(&address).is_none());
    manager.send(direct(address, 2)).await;
    let waiting = manager.full_tx_queue(&address).expect("full");
    let (room, _) = tokio::join!(waiting.wait_for_room(), channel.tx_channel.recv());
    assert!(room, "progress clears the stall, so senders wait for a slow peer again");
}
