//! Issue #709: a drained per-interface announce queue must give its buffer
//! back. `retain`/`remove`/`clear` never shrink a `VecDeque`, so one burst of
//! `MAX_QUEUED_ANNOUNCES_PER_IFACE` announces otherwise pins the peak buffer
//! for the interface's lifetime (9.1 MB live in the production heap profile).
use super::*;
use crate::packet::{Header, PacketType};

fn announce_for(index: usize) -> TxMessage {
    let mut destination = [0u8; crate::hash::ADDRESS_HASH_SIZE];
    destination[..8].copy_from_slice(&(index as u64).to_be_bytes());
    TxMessage {
        tx_type: TxMessageType::Broadcast(None),
        packet: Packet {
            header: Header { packet_type: PacketType::Announce, ..Default::default() },
            destination: AddressHash::new(destination),
            ..Default::default()
        },
    }
}

fn fill_queue(manager: &mut InterfaceManager, count: usize, now: Instant) {
    for index in 0..count {
        assert!(InterfaceManager::queue_announce(&mut manager.ifaces[0], announce_for(index), now));
    }
}

#[test]
fn expired_burst_releases_announce_queue_capacity() {
    let mut manager = InterfaceManager::new(4);
    let _channel = manager.new_channel(4);
    let start = Instant::now();
    fill_queue(&mut manager, MAX_QUEUED_ANNOUNCES_PER_IFACE, start);
    assert!(manager.ifaces[0].announce_queue.capacity() >= MAX_QUEUED_ANNOUNCES_PER_IFACE);

    let expired = start + QUEUED_ANNOUNCE_LIFE + Duration::from_secs(1);
    assert!(InterfaceManager::pop_next_announce(&mut manager.ifaces[0], expired).is_none());
    assert!(manager.ifaces[0].announce_queue.is_empty());
    assert!(
        manager.ifaces[0].announce_queue.capacity() <= ANNOUNCE_QUEUE_RETAINED_CAPACITY,
        "expired burst still pins {} slots",
        manager.ifaces[0].announce_queue.capacity()
    );
}

#[test]
fn draining_by_pop_shrinks_with_hysteresis_not_per_pop() {
    let mut manager = InterfaceManager::new(4);
    let _channel = manager.new_channel(4);
    let now = Instant::now();
    fill_queue(&mut manager, 1_024, now);
    let full_capacity = manager.ifaces[0].announce_queue.capacity();

    // Popping a few entries from a busy queue must not reallocate.
    for _ in 0..10 {
        assert!(InterfaceManager::pop_next_announce(&mut manager.ifaces[0], now).is_some());
    }
    assert_eq!(manager.ifaces[0].announce_queue.capacity(), full_capacity);

    let mut reallocations = 0;
    let mut last_capacity = full_capacity;
    while InterfaceManager::pop_next_announce(&mut manager.ifaces[0], now).is_some() {
        let queue = &manager.ifaces[0].announce_queue;
        if queue.capacity() != last_capacity {
            reallocations += 1;
            last_capacity = queue.capacity();
        }
        assert!(
            queue.len() * ANNOUNCE_QUEUE_SHRINK_FACTOR >= queue.capacity()
                || queue.capacity() <= ANNOUNCE_QUEUE_RETAINED_CAPACITY,
            "len {} cap {}",
            queue.len(),
            queue.capacity()
        );
    }
    assert!(reallocations <= 6, "shrinking must be geometric, saw {reallocations}");
    assert!(last_capacity <= ANNOUNCE_QUEUE_RETAINED_CAPACITY);
}

#[test]
fn dropping_announce_queues_releases_their_buffers() {
    let mut manager = InterfaceManager::new(4);
    let _channel = manager.new_channel(4);
    fill_queue(&mut manager, 2_000, Instant::now());
    let before = manager.announce_queue_memory();
    assert_eq!(before.entries, 2_000);
    assert!(before.capacity >= 2_000);
    assert!(
        before.estimated_bytes >= before.capacity * std::mem::size_of::<QueuedAnnounce>(),
        "estimate covers the ring buffer"
    );

    assert_eq!(manager.drop_announce_queues(), 2_000);
    let after = manager.announce_queue_memory();
    assert_eq!(after.entries, 0);
    assert!(after.capacity <= ANNOUNCE_QUEUE_RETAINED_CAPACITY);
}

#[test]
fn announce_queue_memory_sums_every_interface() {
    let mut manager = InterfaceManager::new(4);
    let _first = manager.new_channel(4);
    let _second = manager.new_channel(4);
    let now = Instant::now();
    for index in 0..3 {
        assert!(InterfaceManager::queue_announce(&mut manager.ifaces[0], announce_for(index), now));
    }
    assert!(InterfaceManager::queue_announce(&mut manager.ifaces[1], announce_for(9), now));
    let memory = manager.announce_queue_memory();
    assert_eq!(memory.entries, 4);
    let capacity: usize = manager.ifaces.iter().map(|iface| iface.announce_queue.capacity()).sum();
    assert_eq!(memory.capacity, capacity);
}
