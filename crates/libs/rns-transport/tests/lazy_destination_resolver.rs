use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use rand_core::OsRng;
use rns_transport::destination::link::Link;
use rns_transport::destination::{DestinationDesc, DestinationName, SingleInputDestination};
use rns_transport::hash::{AddressHash, Hash, HASH_SIZE};
use rns_transport::identity::{EmptyIdentity, PrivateIdentity};
use rns_transport::iface::{IfaceRole, RxMessage};
use rns_transport::packet::{
    DestinationType, Header, Packet, PacketContext, PacketDataBuffer, PacketType,
};
use rns_transport::resource::{build_link_packet, ResourceAdvertisement};
use rns_transport::transport::{
    DestinationResolver, LazyDestinationConfig, ResolvedDestination, Transport, TransportConfig,
};
use serde_bytes::ByteBuf;
use tokio::sync::{broadcast, Notify};
use tokio::time::timeout;

fn make_dest(label: &str) -> (PrivateIdentity, DestinationName, SingleInputDestination) {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let name = DestinationName::new("rdo", label);
    let dest = SingleInputDestination::new(identity.clone(), name);
    (identity, name, dest)
}

fn clone_dest(identity: &PrivateIdentity, name: DestinationName) -> SingleInputDestination {
    SingleInputDestination::new(identity.clone(), name)
}

fn path_request_dest_hash() -> AddressHash {
    rns_transport::destination::PlainInputDestination::new(
        EmptyIdentity {},
        DestinationName::new("rnstransport", "path.request"),
    )
    .desc
    .address_hash
}

fn make_path_request(target: AddressHash, tag: &[u8]) -> Packet {
    let mut data = PacketDataBuffer::new();
    data.write(target.as_slice()).expect("target");
    data.write(tag).expect("tag");
    Packet {
        header: Header {
            destination_type: DestinationType::Plain,
            packet_type: PacketType::Data,
            ..Default::default()
        },
        destination: path_request_dest_hash(),
        context: PacketContext::None,
        data,
        ..Packet::default()
    }
}

fn make_link_request(desc: DestinationDesc) -> (Link, Packet) {
    let (tx, _) = broadcast::channel(8);
    let mut out_link = Link::new(desc, tx);
    let req = out_link.request();
    (out_link, req)
}

async fn send_rx(channel: &rns_transport::iface::InterfaceChannel, packet: Packet) {
    channel
        .rx_channel
        .send(RxMessage {
            address: channel.address,
            packet,
            source: rns_transport::iface::IfaceSource::None,
        })
        .await
        .expect("send rx");
}

async fn wait_for_stats(
    transport: &Transport,
    label: &str,
    pred: impl Fn(rns_transport::transport::LazyDestinationStats) -> bool,
) -> rns_transport::transport::LazyDestinationStats {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let stats = transport.lazy_destination_stats();
        if pred(stats) {
            return stats;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for stats condition ({label}): last={stats:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

type ResolverEntry = (PrivateIdentity, DestinationName, Option<Vec<u8>>);

struct MapResolver {
    entries: StdMutex<HashMap<AddressHash, ResolverEntry>>,
    calls: AtomicUsize,
}

impl MapResolver {
    fn new() -> Self {
        Self { entries: StdMutex::new(HashMap::new()), calls: AtomicUsize::new(0) }
    }

    fn insert(
        &self,
        id: PrivateIdentity,
        name: DestinationName,
        app_data: Option<Vec<u8>>,
    ) -> AddressHash {
        let dest = SingleInputDestination::new(id.clone(), name);
        let addr = dest.desc.address_hash;
        self.entries.lock().expect("entries mutex poisoned").insert(addr, (id, name, app_data));
        addr
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl DestinationResolver for MapResolver {
    fn resolve(&self, destination: &AddressHash) -> Option<ResolvedDestination> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let (id, name, app_data) =
            self.entries.lock().expect("entries mutex poisoned").get(destination)?.clone();
        Some(ResolvedDestination { destination: clone_dest(&id, name), app_data })
    }
}

struct GatedResolver {
    target: AddressHash,
    id: PrivateIdentity,
    name: DestinationName,
    app_data: Option<Vec<u8>>,
    started: Arc<Notify>,
    release: Arc<(StdMutex<bool>, std::sync::Condvar)>,
    finished: Arc<Notify>,
    calls: AtomicUsize,
}

impl GatedResolver {
    fn new(id: PrivateIdentity, name: DestinationName, app_data: Option<Vec<u8>>) -> Arc<Self> {
        let target = clone_dest(&id, name).desc.address_hash;
        Arc::new(Self {
            target,
            id,
            name,
            app_data,
            started: Arc::new(Notify::new()),
            release: Arc::new((StdMutex::new(false), std::sync::Condvar::new())),
            finished: Arc::new(Notify::new()),
            calls: AtomicUsize::new(0),
        })
    }

    fn unblock(&self) {
        let (lock, cvar) = &*self.release;
        let mut ready = lock.lock().expect("release mutex poisoned");
        *ready = true;
        cvar.notify_all();
    }
}

impl DestinationResolver for GatedResolver {
    fn resolve(&self, destination: &AddressHash) -> Option<ResolvedDestination> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if *destination != self.target {
            return None;
        }
        self.started.notify_waiters();
        let (lock, cvar) = &*self.release;
        let mut ready = lock.lock().expect("release mutex poisoned");
        while !*ready {
            ready = cvar.wait(ready).expect("release condvar poisoned");
        }
        self.finished.notify_waiters();
        Some(ResolvedDestination {
            destination: clone_dest(&self.id, self.name),
            app_data: self.app_data.clone(),
        })
    }
}

#[tokio::test]
async fn blocked_resolver_does_not_stall_pinned_destination_or_active_link() {
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("lazy-progress", &node_id, false));
    let mut iface =
        transport.iface_manager().lock().await.new_channel_with_role(64, IfaceRole::Unicast);
    let iface_addr = iface.address;

    let (id_a, name_a, dest_a) = make_dest("cold-a");
    let addr_a = dest_a.desc.address_hash;
    let resolver = GatedResolver::new(id_a, name_a, Some(b"app-a".to_vec()));
    transport.set_destination_resolver(
        resolver.clone(),
        LazyDestinationConfig { resolve_timeout: Duration::from_secs(5), ..Default::default() },
    );

    // Register pinned destination B and establish an active link on B.
    let (id_b, name_b, dest_b) = make_dest("pinned-b");
    let addr_b = dest_b.desc.address_hash;
    let pinned_b = transport.add_destination(id_b, name_b).await;
    let b_desc = pinned_b.lock().await.desc;

    let (mut out_link_b, lr_b) = make_link_request(b_desc);
    send_rx(&iface, lr_b).await;
    let proof_b = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("pinned B link proof")
        .expect("tx open");
    assert_eq!(proof_b.packet.context, PacketContext::LinkRequestProof);
    out_link_b.handle_packet(&proof_b.packet, iface_addr);

    // Trigger cold PathRequest for A (resolver blocks inside spawn_blocking).
    send_rx(&iface, make_path_request(addr_a, &[0x11; 16])).await;
    timeout(Duration::from_secs(1), resolver.started.notified())
        .await
        .expect("resolver should start on cold A");

    // While A is blocked, pinned B must still answer PathRequests and Link keepalives immediately.
    send_rx(&iface, make_path_request(addr_b, &[0x22; 16])).await;
    let pr_b = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("pinned B must respond while A is blocked")
        .expect("tx open");
    assert_eq!(pr_b.packet.destination, addr_b);
    assert_eq!(pr_b.packet.context, PacketContext::PathResponse);

    send_rx(&iface, out_link_b.keep_alive_packet(0xFF)).await;
    let ka_b = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("active link on B must answer keepalive while A is blocked")
        .expect("tx open");
    assert_eq!(ka_b.packet.context, PacketContext::KeepAlive);
    assert_eq!(ka_b.packet.data.as_slice(), &[0xFE]);

    // Now unblock A and verify its deferred PathRequest completes.
    resolver.unblock();
    let pr_a = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("A path response after unblock")
        .expect("tx open");
    assert_eq!(pr_a.packet.destination, addr_a);
    assert_eq!(pr_a.packet.context, PacketContext::PathResponse);

    let stats = wait_for_stats(&transport, "A active", |s| {
        s.cold_hits == 1 && s.in_flight_resolutions == 0
    })
    .await;
    assert_eq!(stats.lazy_active_destinations, 1);
    assert_eq!(stats.pending_packets, 0);

    // Second request for A is a warm hit without calling the resolver again.
    let calls_before = resolver.calls.load(Ordering::SeqCst);
    send_rx(&iface, make_path_request(addr_a, &[0x33; 16])).await;
    let pr_a2 = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("warm A path response")
        .expect("tx open");
    assert_eq!(pr_a2.packet.destination, addr_a);
    let stats = wait_for_stats(&transport, "A warm hit", |s| s.warm_hits >= 1).await;
    assert_eq!(resolver.calls.load(Ordering::SeqCst), calls_before);
    assert_eq!(stats.cold_hits, 1);
}

#[tokio::test]
async fn hard_capacity_cap_leases_overload_drops_and_release_on_close() {
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("lazy-cap", &node_id, false));
    let mut iface =
        transport.iface_manager().lock().await.new_channel_with_role(64, IfaceRole::Unicast);

    let resolver = Arc::new(MapResolver::new());
    let mut descs = Vec::new();
    for i in 0..7 {
        let (id, name, dest) = make_dest(&format!("cap-{i}"));
        resolver.insert(id, name, None);
        descs.push(dest.desc);
    }

    transport.set_destination_resolver(
        resolver.clone(),
        LazyDestinationConfig {
            max_active_destinations: 2,
            max_in_flight_resolutions: 4,
            max_pending_packets_per_addr: 4,
            max_total_pending_packets: 16,
            ..Default::default()
        },
    );

    // Open 2 inbound links to hold both destination lease slots.
    let (_, lr0) = make_link_request(descs[0]);
    send_rx(&iface, lr0).await;
    let proof0 = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("proof 0")
        .expect("tx open");
    assert_eq!(proof0.packet.context, PacketContext::LinkRequestProof);
    let link0_id = proof0.packet.destination;

    let (_, lr1) = make_link_request(descs[1]);
    send_rx(&iface, lr1).await;
    let proof1 = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("proof 1")
        .expect("tx open");
    assert_eq!(proof1.packet.context, PacketContext::LinkRequestProof);

    let stats = wait_for_stats(&transport, "2 leases", |s| s.live_destination_leases == 2).await;
    assert_eq!(stats.lazy_active_destinations, 2);
    assert_eq!(stats.in_links_len, 2);

    // Send 5 distinct cold requests; none may activate because both slots are leased.
    for desc in &descs[2..7] {
        send_rx(&iface, make_path_request(desc.address_hash, &[0x44; 16])).await;
    }

    let stats = wait_for_stats(&transport, "5 overload drops", |s| s.overload_drops >= 5).await;
    assert!(stats.lazy_active_destinations <= 2);
    assert_eq!(stats.live_destination_leases, 2);
    assert_eq!(stats.pending_packets, 0);
    assert_eq!(stats.in_flight_resolutions, 0);
    assert!(iface.tx_channel.try_recv().is_err(), "no unexpected responses while full");

    // Close 1 link -> lease drops to 1 and a new cold address activates via eviction.
    let link0 = transport.find_in_link(&link0_id).await.expect("link0 present");
    let _ = transport.teardown_link(&link0).await;
    let _ = timeout(Duration::from_secs(1), iface.tx_channel.recv()).await; // optional teardown frame

    let stats = wait_for_stats(&transport, "1 lease", |s| s.live_destination_leases == 1).await;
    assert_eq!(stats.in_links_len, 1);

    send_rx(&iface, make_path_request(descs[2].address_hash, &[0x55; 16])).await;
    let pr2 = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("descs[2] must activate after closing 1 link")
        .expect("tx open");
    assert_eq!(pr2.packet.destination, descs[2].address_hash);
    assert_eq!(pr2.packet.context, PacketContext::PathResponse);

    let stats = wait_for_stats(&transport, "eviction recorded", |s| s.evictions >= 1).await;
    assert_eq!(stats.lazy_active_destinations, 2);
    assert_eq!(stats.live_destination_leases, 1);
}

#[tokio::test]
async fn resolve_vs_register_destination_pinned_wins() {
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("lazy-reg-race", &node_id, false));
    let mut iface =
        transport.iface_manager().lock().await.new_channel_with_role(32, IfaceRole::Unicast);

    let (id, name, dest) = make_dest("race-reg");
    let addr = dest.desc.address_hash;
    let resolver = GatedResolver::new(id.clone(), name, Some(b"lazy-app".to_vec()));
    transport.set_destination_resolver(resolver.clone(), LazyDestinationConfig::default());

    send_rx(&iface, make_path_request(addr, &[0x61; 16])).await;
    timeout(Duration::from_secs(1), resolver.started.notified()).await.expect("started");

    // Register pinned destination while resolve is in flight.
    let pinned = transport.add_destination(id, name).await;
    transport.set_destination_announce_app_data(&pinned, Some(b"pinned-app".to_vec())).await;

    // Complete lazy resolve; pinned must win and pending PathRequest must still be answered.
    resolver.unblock();
    let pr = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("path response dispatched against pinned")
        .expect("tx open");
    assert_eq!(pr.packet.destination, addr);
    assert!(
        pr.packet.data.as_slice().ends_with(b"pinned-app"),
        "expected pinned app_data to win over lazy app_data"
    );

    let stats =
        wait_for_stats(&transport, "reg race settled", |s| s.in_flight_resolutions == 0).await;
    assert_eq!(stats.lazy_active_destinations, 0);
    assert_eq!(stats.cold_hits, 0);
    assert_eq!(stats.pinned_destinations, 1);
}

#[tokio::test]
async fn resolve_vs_deregister_destination_stale_result_not_published() {
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("lazy-dereg-race", &node_id, false));
    let mut iface =
        transport.iface_manager().lock().await.new_channel_with_role(32, IfaceRole::Unicast);

    let (id, name, dest) = make_dest("race-dereg");
    let addr = dest.desc.address_hash;
    let resolver = GatedResolver::new(id, name, None);
    transport.set_destination_resolver(resolver.clone(), LazyDestinationConfig::default());

    send_rx(&iface, make_path_request(addr, &[0x71; 16])).await;
    timeout(Duration::from_secs(1), resolver.started.notified()).await.expect("started");

    // Deregister while resolve is in flight.
    transport.deregister_destination(&addr).await;

    resolver.unblock();
    timeout(Duration::from_secs(1), resolver.finished.notified()).await.expect("finished");
    let stats =
        wait_for_stats(&transport, "dereg race settled", |s| s.in_flight_resolutions == 0).await;
    assert_eq!(stats.lazy_active_destinations, 0);
    assert_eq!(stats.cold_hits, 0);
    assert_eq!(stats.pending_packets, 0);
    assert!(iface.tx_channel.try_recv().is_err(), "stale resolve must not send response");
}

#[tokio::test]
async fn resolve_timeout_drops_pending_and_releases_permit_when_blocking_exits() {
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("lazy-timeout", &node_id, false));
    let mut iface =
        transport.iface_manager().lock().await.new_channel_with_role(32, IfaceRole::Unicast);

    let (id, name, dest) = make_dest("timeout-a");
    let addr = dest.desc.address_hash;
    let resolver = GatedResolver::new(id, name, None);
    transport.set_destination_resolver(
        resolver.clone(),
        LazyDestinationConfig { resolve_timeout: Duration::from_millis(80), ..Default::default() },
    );

    send_rx(&iface, make_path_request(addr, &[0x81; 16])).await;
    timeout(Duration::from_secs(1), resolver.started.notified()).await.expect("started");

    // Wait for timeout to fire while blocking thread is still gated:
    // pending packets drop immediately, permit stays held!
    let stats =
        wait_for_stats(&transport, "timeout pending cleared", |s| s.pending_packets == 0).await;
    assert_eq!(stats.in_flight_resolutions, 1, "permit must stay held until spawn_blocking exits");

    // Release blocking thread: late result must NOT publish, permit releases cleanly.
    resolver.unblock();
    timeout(Duration::from_secs(1), resolver.finished.notified()).await.expect("finished");

    let stats =
        wait_for_stats(&transport, "permit released", |s| s.in_flight_resolutions == 0).await;
    assert_eq!(stats.lazy_active_destinations, 0);
    assert_eq!(stats.cold_hits, 0);
    assert!(iface.tx_channel.try_recv().is_err(), "timed-out resolve must not reply");
}

#[tokio::test]
async fn negative_cache_hit_and_ttl_expiry() {
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("lazy-neg", &node_id, false));
    let iface =
        transport.iface_manager().lock().await.new_channel_with_role(32, IfaceRole::Unicast);

    let resolver = Arc::new(MapResolver::new());
    transport.set_destination_resolver(
        resolver.clone(),
        LazyDestinationConfig {
            negative_cache_ttl: Duration::from_millis(120),
            ..Default::default()
        },
    );

    let missing = AddressHash::new_from_rand(OsRng);
    send_rx(&iface, make_path_request(missing, &[0x91; 16])).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while resolver.calls() < 1 {
        assert!(tokio::time::Instant::now() < deadline, "resolver not called for first miss");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    wait_for_stats(&transport, "first miss", |s| {
        s.in_flight_resolutions == 0 && s.pending_packets == 0
    })
    .await;
    assert_eq!(resolver.calls(), 1);

    // Second request within TTL hits negative cache without calling resolver.
    send_rx(&iface, make_path_request(missing, &[0x92; 16])).await;
    wait_for_stats(&transport, "negative hit", |s| s.negative_hits == 1).await;
    assert_eq!(resolver.calls(), 1);

    // Wait past TTL and confirm resolver is queried again.
    tokio::time::sleep(Duration::from_millis(180)).await;
    send_rx(&iface, make_path_request(missing, &[0x93; 16])).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while resolver.calls() < 2 {
        assert!(tokio::time::Instant::now() < deadline, "resolver not called after TTL expiry");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn link_max_request_size_snapshot_enforces_limit_after_deregister() {
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("lazy-req-limit", &node_id, false));
    let mut iface =
        transport.iface_manager().lock().await.new_channel_with_role(32, IfaceRole::Unicast);
    let iface_addr = iface.address;

    let (id, name, mut dest) = make_dest("limit-dest");
    let addr = dest.desc.address_hash;
    dest.set_max_request_size(100).expect("set limit");
    let desc = dest.desc;
    transport.register_destination(dest).await;

    let (mut out_link, lr) = make_link_request(desc);
    send_rx(&iface, lr).await;
    let proof = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("proof")
        .expect("tx open");
    out_link.handle_packet(&proof.packet, iface_addr);
    let link_id = proof.packet.destination;

    let in_link = transport.find_in_link(&link_id).await.expect("in_link");
    assert_eq!(in_link.lock().await.max_request_size(), Some(100));

    // Deregister destination completely; snapshot on Link must still reject oversized Resource request!
    let _ = (id, name);
    assert!(transport.deregister_destination(&addr).await);
    assert!(!transport.has_destination(&addr).await);

    let adv = ResourceAdvertisement {
        transfer_size: 200,
        data_size: 200,
        parts: 1,
        hash: Hash::new([0xAA; HASH_SIZE]),
        random_hash: [0x01; 4],
        original_hash: Hash::new([0xAA; HASH_SIZE]),
        segment_index: 1,
        total_segments: 1,
        request_id: Some(ByteBuf::from(vec![0x02; 16])),
        flags: 0x08, // FLAG_REQUEST
        hashmap: vec![0x03; 4],
    };
    let adv_bytes = adv.pack().expect("pack adv");
    let adv_packet = build_link_packet(
        &out_link,
        PacketType::Data,
        PacketContext::ResourceAdvrtisement,
        &adv_bytes,
    )
    .expect("build adv packet");
    send_rx(&iface, adv_packet).await;

    let reject = timeout(Duration::from_secs(1), iface.tx_channel.recv())
        .await
        .expect("oversized request must be rejected using Link snapshot")
        .expect("tx open");
    assert_eq!(reject.packet.context, PacketContext::ResourceReceiverCancel);
}

/// A transit node must still answer for a remote destination that it knows,
/// whatever became of the local lookup.
async fn assert_transit_answers(
    resolver: Arc<dyn DestinationResolver>,
    config: LazyDestinationConfig,
    remote: &mut SingleInputDestination,
) -> rns_transport::transport::LazyDestinationStats {
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let mut cfg = TransportConfig::new("lazy-transit", &node_id, false);
    cfg.set_retransmit(true);
    let transport = Transport::new(cfg);
    let mut iface =
        transport.iface_manager().lock().await.new_channel_with_role(32, IfaceRole::Unicast);
    let other_iface =
        transport.iface_manager().lock().await.new_channel_with_role(32, IfaceRole::Unicast);

    // Announce the remote destination over `other_iface` so the path table knows it.
    let remote_addr = remote.desc.address_hash;
    let announce = remote.announce(OsRng, Some(b"remote-app")).expect("announce");
    send_rx(&other_iface, announce).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while !transport.has_path(&remote_addr).await {
        assert!(tokio::time::Instant::now() < deadline, "path not learned from announce");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    transport.set_destination_resolver(resolver, config);
    send_rx(&iface, make_path_request(remote_addr, &[0xB1; 16])).await;

    let resp = timeout(Duration::from_secs(3), iface.tx_channel.recv())
        .await
        .expect("transit path response")
        .expect("tx open");
    assert_eq!(resp.packet.header.packet_type, PacketType::Announce);
    assert_eq!(resp.packet.destination, remote_addr);
    transport.lazy_destination_stats()
}

#[tokio::test]
async fn transit_survives_a_miss_an_overload_and_a_timeout() {
    let (id, name, mut remote) = make_dest("remote");

    let resolver = Arc::new(MapResolver::new());
    let config = LazyDestinationConfig::default();
    assert_transit_answers(resolver.clone(), config, &mut remote).await;
    assert_eq!(resolver.calls(), 1);

    let config = LazyDestinationConfig { max_active_destinations: 0, ..Default::default() };
    let stats = assert_transit_answers(resolver.clone(), config, &mut remote).await;
    assert_eq!(stats.overload_drops, 1);
    assert_eq!(resolver.calls(), 1, "no lookup without capacity");

    let gated = GatedResolver::new(id, name, None);
    let config =
        LazyDestinationConfig { resolve_timeout: Duration::from_millis(50), ..Default::default() };
    let stats = assert_transit_answers(gated.clone(), config, &mut remote).await;
    gated.unblock();
    assert_eq!(stats.cold_hits, 0);
    assert_eq!(stats.pending_packets, 0);
}

#[tokio::test]
async fn lookups_of_unknown_addresses_do_not_flush_the_active_set() {
    let node_id = PrivateIdentity::new_from_rand(OsRng);
    let transport = Transport::new(TransportConfig::new("lazy-flush", &node_id, false));
    let mut iface =
        transport.iface_manager().lock().await.new_channel_with_role(32, IfaceRole::Unicast);
    let resolver = Arc::new(MapResolver::new());
    let (id, name, _) = make_dest("resident");
    let resident = resolver.insert(id, name, None);
    transport.set_destination_resolver(
        resolver.clone(),
        LazyDestinationConfig { max_active_destinations: 1, ..Default::default() },
    );

    send_rx(&iface, make_path_request(resident, &[0xD0; 16])).await;
    timeout(Duration::from_secs(1), iface.tx_channel.recv()).await.expect("resident answers");

    for seed in 1..=5u8 {
        send_rx(&iface, make_path_request(AddressHash::new_from_rand(OsRng), &[seed; 16])).await;
        let calls = 1 + usize::from(seed);
        wait_for_stats(&transport, "unknown address looked up", |s| {
            resolver.calls() == calls && s.in_flight_resolutions == 0
        })
        .await;
    }

    let stats = transport.lazy_destination_stats();
    assert_eq!(stats.evictions, 0);
    assert_eq!(stats.lazy_active_destinations, 1);
}

struct BadResolver {
    mode: &'static str,
}

impl DestinationResolver for BadResolver {
    fn resolve(&self, destination: &AddressHash) -> Option<ResolvedDestination> {
        let (_id, _name, mut dest) = make_dest("bad");
        match self.mode {
            "mismatch" => {
                // `dest.desc.address_hash != *destination`
            }
            "deferred_proofs" => {
                dest.desc.address_hash = *destination;
                dest.set_deferred_proofs(true);
            }
            "ratchets" => {
                dest.desc.address_hash = *destination;
                let dir = tempfile::tempdir().expect("tempdir");
                dest.enable_ratchets(dir.path().join("r.ratchets")).expect("ratchets");
            }
            _ => {}
        }
        Some(ResolvedDestination { destination: dest, app_data: None })
    }
}

#[tokio::test]
async fn rejects_mismatched_and_stateful_resolved_destinations() {
    for mode in ["mismatch", "deferred_proofs", "ratchets"] {
        let node_id = PrivateIdentity::new_from_rand(OsRng);
        let transport =
            Transport::new(TransportConfig::new(format!("lazy-bad-{mode}"), &node_id, false));
        let iface =
            transport.iface_manager().lock().await.new_channel_with_role(16, IfaceRole::Unicast);
        transport.set_destination_resolver(
            Arc::new(BadResolver { mode }),
            LazyDestinationConfig::default(),
        );
        let target = AddressHash::new_from_rand(OsRng);
        send_rx(&iface, make_path_request(target, &[0xC1; 16])).await;
        let stats = wait_for_stats(&transport, mode, |s| {
            s.in_flight_resolutions == 0 && s.pending_packets == 0
        })
        .await;
        assert_eq!(stats.lazy_active_destinations, 0, "mode={mode} must be rejected");
        assert_eq!(stats.cold_hits, 0, "mode={mode} must not count as cold hit");
    }
}
