//! Issue #709: a drained per-interface announce queue must give its buffer
//! back. `retain`/`remove`/`clear` never shrink a `VecDeque`, so one burst of
//! `MAX_QUEUED_ANNOUNCES_PER_IFACE` announces otherwise pins the peak buffer
//! for the interface's lifetime (9.1 MB live in the production heap profile).
use super::*;
use crate::packet::{Header, PacketType};

fn announce_for(index: usize) -> Arc<TxMessage> {
    let mut destination = [0u8; crate::hash::ADDRESS_HASH_SIZE];
    destination[..8].copy_from_slice(&(index as u64).to_be_bytes());
    Arc::new(TxMessage {
        tx_type: TxMessageType::Broadcast(None),
        packet: Packet {
            header: Header { packet_type: PacketType::Announce, ..Default::default() },
            destination: AddressHash::new(destination),
            ..Default::default()
        },
    })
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

#[test]
fn queued_announces_expire_after_three_hours_like_python() {
    // Python `Reticulum.QUEUED_ANNOUNCE_LIFE = 60*60*3`; Fabric used 24 h.
    assert_eq!(QUEUED_ANNOUNCE_LIFE, Duration::from_secs(3 * 60 * 60));
    let mut manager = InterfaceManager::new(4);
    let _channel = manager.new_channel(4);
    let start = Instant::now();
    fill_queue(&mut manager, 1, start);
    let still_live = start + Duration::from_secs(3 * 60 * 60 - 1);
    assert!(InterfaceManager::pop_next_announce(&mut manager.ifaces[0], still_live).is_some());

    fill_queue(&mut manager, 1, start);
    let expired = start + Duration::from_secs(3 * 60 * 60 + 1);
    assert!(InterfaceManager::pop_next_announce(&mut manager.ifaces[0], expired).is_none());
}

#[tokio::test]
async fn one_broadcast_announce_is_stored_once_across_interface_queues() {
    const IFACES: usize = 8;
    let mut manager = InterfaceManager::new(4);
    let _channels: Vec<_> = (0..IFACES).map(|_| manager.new_channel(4)).collect();
    let later = Instant::now() + Duration::from_secs(60);
    for iface in &mut manager.ifaces {
        iface.announce_allowed_at = later;
    }
    let mut message = Arc::unwrap_or_clone(announce_for(1));
    message.packet.header.hops = 1;

    let trace = manager.send(message).await;
    assert_eq!(trace.queued_ifaces, IFACES);

    let first = &manager.ifaces[0].announce_queue[0].message;
    assert_eq!(Arc::strong_count(first), IFACES, "one shared allocation, no per-iface copy");
    assert!(manager
        .ifaces
        .iter()
        .all(|iface| Arc::ptr_eq(&iface.announce_queue[0].message, first)));

    let memory = manager.announce_queue_memory();
    assert_eq!(memory.entries, IFACES);
    let message_alloc = std::mem::size_of::<TxMessage>() + 2 * std::mem::size_of::<usize>();
    assert_eq!(
        memory.estimated_bytes,
        memory.capacity * std::mem::size_of::<QueuedAnnounce>() + message_alloc,
        "the shared message counts once, not once per interface"
    );

    let popped = InterfaceManager::pop_next_announce(&mut manager.ifaces[0], Instant::now());
    assert!(popped.is_some());
    assert_eq!(Arc::strong_count(&manager.ifaces[1].announce_queue[0].message), IFACES - 1);
}

/// Wire-sized like a real announce (keys, name/random hash, signature).
fn full_size_announce(index: usize) -> Arc<TxMessage> {
    let mut message = Arc::unwrap_or_clone(announce_for(index));
    message.packet.data = crate::packet::PacketDataBuffer::new_from_slice(&[0xA5; 148]);
    Arc::new(message)
}

/// Queue `count` announces on a fresh interface paced at `bitrate`/2% whose
/// last committed deadline was `idle` ago, run one release tick, and return
/// (released, still queued, upper bound for one tick of credit).
async fn release_after_idle(
    bitrate: u64,
    count: usize,
    tx_cap: usize,
    idle: Duration,
    announce: fn(usize) -> Arc<TxMessage>,
) -> (usize, usize, usize) {
    let mut manager = InterfaceManager::new(4);
    let _channel = manager.new_channel(tx_cap);
    assert!(manager.set_announce_pacing(manager.ifaces[0].address, bitrate, 2));
    let now = Instant::now();
    for index in 0..count {
        assert!(InterfaceManager::queue_announce(&mut manager.ifaces[0], announce(index), now));
    }
    manager.ifaces[0].announce_allowed_at = now.checked_sub(idle).expect("test clock");
    let wait = announce_wait(&announce(0).packet, bitrate, 2);
    let bound =
        (ANNOUNCE_RELEASE_MAX_CREDIT.as_secs_f64() / wait.as_secs_f64()).ceil() as usize + 1;

    let trace = manager.release_queued_announces().await;
    assert_eq!(trace.failed_ifaces, 0, "nothing popped and dropped");
    (trace.sent_ifaces, manager.ifaces[0].announce_queue.len(), bound)
}

#[tokio::test]
async fn one_tick_at_tcp_bitrate_releases_the_rate_allowed_batch_not_one() {
    let (released, queued, bound) =
        release_after_idle(10_000_000, 4_000, 4_096, Duration::from_secs(1), full_size_announce)
            .await;
    assert!(
        released > 100,
        "10 Mbit/s at 2% allows ~150 full announces per second, got {released}"
    );
    assert!(released <= bound, "released {released} > one tick of credit {bound}");
    assert_eq!(released + queued, 4_000, "the rest stay queued");
}

#[tokio::test]
async fn one_tick_at_base_bitrate_still_releases_about_one() {
    let (released, queued, _) =
        release_after_idle(62_500, 10, 128, Duration::from_secs(1), full_size_announce).await;
    assert_eq!(released, 1, "62.5 kbit/s at 2% spends ~1.07 s per full announce");
    assert_eq!(queued, 9);
}

#[tokio::test]
async fn idle_time_does_not_bank_more_than_one_tick_of_credit() {
    let (released, queued, bound) =
        release_after_idle(10_000_000, 4_000, 4_096, Duration::from_secs(3_600), announce_for)
            .await;
    assert!(released > 1);
    assert!(released <= bound, "an hour idle released {released} > one tick {bound}");
    assert_eq!(released + queued, 4_000);
}

#[tokio::test]
async fn release_stops_at_a_full_tx_channel_instead_of_dropping() {
    let (released, queued, _) =
        release_after_idle(10_000_000, 100, 4, Duration::from_secs(1), announce_for).await;
    assert_eq!(released, 4, "only the free tx slots are used");
    assert_eq!(queued, 96, "the rest stay queued for the next tick");
}
