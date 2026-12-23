//! End-to-end network stamp policy (#827): transports configured from the
//! daemon's `[stamps]` section, wired back to back, exchanging real
//! announces, path requests and Link requests.
//!
//! Node roles used throughout:
//! - legacy: generates no stamps and enforces nothing, as Fabric before
//!   0.19, RNS 1.6.1 and earlier, the Rust tools and embedded nodes behave.
//! - default: this build without a `[stamps]` section (generate, accept all).
//! - strict: `enforce_stamps = true`, as stock RNS 1.6.2 behaves.
//! - closed: `enforce_stamps = true` with generation off.
//!
//! Announce costs are lowered to 8 here so mining stays quick; the same
//! code paths run at the 23.5 / 25.0 defaults.

use rand_core::OsRng;
use reticulum_daemon::config::{DaemonConfig, StampPolicyConfig};
use rns_core::stamp::{AnnounceStamp, StampCost};
use rns_transport::destination::link::{Link, LinkStatus};
use rns_transport::destination::{DestinationName, SingleInputDestination};
use rns_transport::hash::AddressHash;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::{
    IfaceRole, IfaceSource, InterfaceChannel, InterfaceRxSender, InterfaceSharedConfig, RxMessage,
};
use rns_transport::transport::{Transport, TransportConfig};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

const LOW_COSTS: &str = "destination_cost = 8\ndestination_value = 8\n";
/// Time a dropped packet gets to show up anyway before the test calls it dropped.
const QUIET: Duration = Duration::from_millis(1500);
const ARRIVAL: Duration = Duration::from_secs(20);

fn legacy() -> String {
    format!(
        "[stamps]\n{LOW_COSTS}stamp_destinations = false\nstamp_prs = false\nstamp_lrs = false\n"
    )
}
fn default_node() -> String {
    format!("[stamps]\n{LOW_COSTS}")
}
fn strict() -> String {
    format!("[stamps]\n{LOW_COSTS}enforce_stamps = true\n")
}
fn closed() -> String {
    format!(
        "[stamps]\n{LOW_COSTS}enforce_stamps = true\nstamp_destinations = false\nstamp_prs = false\nstamp_lrs = false\n"
    )
}

fn policy(toml: &str) -> StampPolicyConfig {
    DaemonConfig::from_toml(toml).expect("daemon config").stamps
}

fn node(name: &str, toml: &str, store: Option<&Path>) -> Transport {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new(name, &identity, true);
    policy(toml).apply_to_transport(&mut config, store.map(Path::to_path_buf));
    Transport::new(config)
}

/// Two transports joined by one point-to-point interface each.
struct Wire {
    pumps: [JoinHandle<()>; 2],
    /// The interface each side receives on: `a`'s, then `b`'s.
    ends: [AddressHash; 2],
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.pumps.iter().for_each(JoinHandle::abort);
    }
}

async fn wire(a: &Transport, b: &Transport) -> Wire {
    let left = a.iface_manager().lock().await.new_channel_with_role(64, IfaceRole::Unicast);
    let right = b.iface_manager().lock().await.new_channel_with_role(64, IfaceRole::Unicast);
    fn pump(
        mut from: InterfaceChannel,
        to: AddressHash,
        ingress: InterfaceRxSender,
    ) -> JoinHandle<()> {
        tokio::spawn(async move {
            while let Some(message) = from.tx_channel.recv().await {
                let rx =
                    RxMessage { address: to, packet: message.packet, source: IfaceSource::None };
                if ingress.send(rx).await.is_err() {
                    break;
                }
            }
        })
    }
    let (left_at, left_in) = (left.address, left.rx_channel.clone());
    let (right_at, right_in) = (right.address, right.rx_channel.clone());
    let pumps = [pump(left, right_at, right_in), pump(right, left_at, left_in)];
    Wire { pumps, ends: [left_at, right_at] }
}

async fn destination(transport: &Transport, label: &str) -> Arc<Mutex<SingleInputDestination>> {
    transport
        .add_destination(
            PrivateIdentity::new_from_rand(OsRng),
            DestinationName::new("stamps", label),
        )
        .await
}

/// The stamp of the first announce for `hash` that `receiver` accepts
/// within `wait`, if any.
async fn heard_stamp(
    receiver: &mut tokio::sync::broadcast::Receiver<rns_transport::transport::AnnounceEvent>,
    hash: AddressHash,
    wait: Duration,
) -> Option<AnnounceStamp> {
    tokio::time::timeout(wait, async {
        loop {
            match receiver.recv().await {
                Ok(event) if event.destination.lock().await.desc.address_hash == hash => {
                    return Some(event.stamp)
                }
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten()
}

async fn hears(
    receiver: &mut tokio::sync::broadcast::Receiver<rns_transport::transport::AnnounceEvent>,
    hash: AddressHash,
    wait: Duration,
) -> bool {
    heard_stamp(receiver, hash, wait).await.is_some()
}

/// Announces from `sender_toml` to `receiver_toml`: whether it is accepted.
async fn announce_accepted(sender_toml: &str, receiver_toml: &str) -> bool {
    let sender = node("sender", sender_toml, None);
    let receiver = node("receiver", receiver_toml, None);
    let _wire = wire(&sender, &receiver).await;
    let mut heard = receiver.recv_announces().await;
    let local = destination(&sender, "announce").await;
    let hash = local.lock().await.desc.address_hash;
    sender.send_announce(&local, None).await;
    // A stamping sender announces unstamped at once and stamped once mined.
    let wait = if policy(sender_toml).stamp_destinations { ARRIVAL } else { QUIET };
    hears(&mut heard, hash, wait).await
}

#[tokio::test]
async fn announces_follow_each_side_of_the_policy() {
    // Inbound acceptance is decided by the receiver alone ...
    assert!(announce_accepted(&legacy(), &default_node()).await, "default accepts legacy");
    assert!(!announce_accepted(&legacy(), &strict()).await, "strict drops unstamped");
    // ... and whether a strict peer accepts us by the sender alone.
    assert!(announce_accepted(&default_node(), &strict()).await, "strict accepts default");
    assert!(!announce_accepted(&closed(), &strict()).await, "closed node is not accepted");
}

/// RNS 1.6.2 per-interface costs: a strict receiver whose `[stamps]` cost
/// the sender's 8.0 stamp misses still accepts it on an interface that asks
/// 8.0, and only there.
#[tokio::test]
async fn an_interface_cost_replaces_the_section_cost_on_that_interface() {
    let sender = node("sender", &default_node(), None);
    let receiver =
        node("receiver", "[stamps]\nenforce_stamps = true\ndestination_cost = 30\n", None);
    let relaxed = wire(&sender, &receiver).await;
    let own = InterfaceSharedConfig {
        destination_cost: Some(StampCost::from_cost(8.0).expect("cost")),
        ..Default::default()
    };
    let manager = receiver.iface_manager();
    assert!(manager.lock().await.try_set_shared_config(relaxed.ends[1], own).expect("config"));
    let mut heard = receiver.recv_announces().await;
    let local = destination(&sender, "relaxed").await;
    let hash = local.lock().await.desc.address_hash;
    sender.send_announce(&local, None).await;
    assert!(hears(&mut heard, hash, ARRIVAL).await, "accepted on the 8.0 interface");
    drop(relaxed);

    let other = node("other", &default_node(), None);
    let _plain = wire(&other, &receiver).await;
    let local = destination(&other, "plain").await;
    let hash = local.lock().await.desc.address_hash;
    other.send_announce(&local, None).await;
    // The stamped announce follows within a second at 8.0.
    let dropped = !hears(&mut heard, hash, QUIET * 4).await;
    assert!(dropped, "dropped on an interface without its own cost");
}

#[tokio::test]
async fn local_acceptance_changes_independently_of_outbound_compatibility() {
    // Same generation, different enforcement: both still reach a strict peer,
    // only the enforcing one turns legacy announces away.
    for (node_toml, accepts_legacy) in [(default_node(), true), (strict(), false)] {
        assert_eq!(announce_accepted(&legacy(), &node_toml).await, accepts_legacy, "{node_toml}");
        assert!(announce_accepted(&node_toml, &strict()).await, "{node_toml}");
    }
    // Same enforcement, generation off: inbound unchanged, outbound refused.
    assert!(!announce_accepted(&legacy(), &closed()).await);
    assert!(!announce_accepted(&closed(), &strict()).await);
}

/// A path request from `requester_toml` for a destination owned by a strict
/// node: whether the requester learns a path.
async fn path_answered_by_strict(requester_toml: &str) -> bool {
    let owner = node("owner", &strict(), None);
    let requester = node("requester", requester_toml, None);
    let local = destination(&owner, "path").await;
    let hash = local.lock().await.desc.address_hash;
    // Mine the owner's announce stamp before the request arrives.
    owner.send_announce(&local, None).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _wire = wire(&requester, &owner).await;
    requester.request_path(&hash, None, None).await;
    tokio::time::timeout(QUIET * 4, async {
        while !requester.has_path(&hash).await {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .is_ok()
}

#[tokio::test]
async fn a_strict_node_answers_only_stamped_path_requests() {
    assert!(path_answered_by_strict(&default_node()).await, "stamped request answered");
    assert!(!path_answered_by_strict(&legacy()).await, "unstamped request dropped");
}

/// A Link from `initiator_toml` to a destination owned by `responder_toml`:
/// whether it becomes active.
async fn link_established(initiator_toml: &str, responder_toml: &str) -> bool {
    let responder = node("responder", responder_toml, None);
    let initiator = node("initiator", initiator_toml, None);
    let local = destination(&responder, "link").await;
    let desc = local.lock().await.desc;
    let _wire = wire(&initiator, &responder).await;
    let link: Arc<Mutex<Link>> = initiator.link(desc).await;
    tokio::time::timeout(ARRIVAL, async {
        loop {
            match link.lock().await.status() {
                LinkStatus::Active => return true,
                LinkStatus::Closed => return false,
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or(false)
}

#[tokio::test]
async fn a_strict_responder_refuses_unstamped_link_requests_without_fallback() {
    assert!(link_established(&default_node(), &strict()).await, "stamped request accepted");
    // No silent fallback: an unstamped request to an enforcing peer does not
    // come up, it is refused and the Link never activates.
    let refused = {
        let responder = node("responder", &strict(), None);
        let initiator = node("initiator", &legacy(), None);
        let local = destination(&responder, "link").await;
        let desc = local.lock().await.desc;
        let _wire = wire(&initiator, &responder).await;
        let link = initiator.link(desc).await;
        tokio::time::sleep(QUIET).await;
        let status = link.lock().await.status();
        status != LinkStatus::Active
    };
    assert!(refused, "unstamped Link request must not activate against a strict responder");
    assert!(link_established(&legacy(), &default_node()).await, "lenient responder accepts it");
}

#[tokio::test]
async fn settings_and_mined_stamps_survive_a_restart() {
    let root = tempfile::tempdir().expect("storage");
    let config_path = root.path().join("reticulumd.toml");
    std::fs::write(&config_path, strict()).expect("write config");
    let store = root.path().join("stamps");
    let identity = PrivateIdentity::new_from_rand(OsRng);

    let mut kept: Option<Vec<u8>> = None;
    for run in ["cold", "warm"] {
        // Read the file again, as a restarted daemon does.
        let toml = std::fs::read_to_string(&config_path).expect("read config");
        let effective = policy(&toml);
        assert!(effective.enforce_stamps, "{run}: enforcement persists");

        let owner = node("owner", &toml, Some(&store));
        let peer = node("peer", &strict(), None);
        let _wire = wire(&owner, &peer).await;
        let mut heard = peer.recv_announces().await;
        let local = owner
            .add_destination(identity.clone(), DestinationName::new("stamps", "restart"))
            .await;
        let hash = local.lock().await.desc.address_hash;
        owner.send_announce(&local, None).await;
        assert!(hears(&mut heard, hash, ARRIVAL).await, "{run}: strict peer accepts");
        let entry = std::fs::read_dir(&store)
            .expect("stamp store")
            .next()
            .expect("stamp kept on disk")
            .expect("store entry");
        let bytes = std::fs::read(entry.path()).expect("stored stamp");
        match &kept {
            None => kept = Some(bytes),
            // The stored entry carries its mining time, so a second search
            // would have rewritten it.
            Some(cold) => assert_eq!(cold, &bytes, "warm start reuses the mined stamp"),
        }
    }
}

/// Cold and warm timings at the default costs (25.0 announce stamps, 12.5
/// Link request stamps), for `docs/network-stamps.md`. Run with
/// `cargo test --release -p reticulumd --test stamp_policy_e2e -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "timing measurement, minutes in debug builds"]
async fn measure_default_cost_timings() {
    let root = tempfile::tempdir().expect("storage");
    let store = root.path().join("stamps");
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let enforcing = "[stamps]\nenforce_stamps = true\n";
    for run in ["cold", "warm"] {
        let owner = node("owner", "", Some(&store));
        let peer = node("peer", enforcing, None);
        let _wire = wire(&owner, &peer).await;
        let mut heard = peer.recv_announces().await;
        let local =
            owner.add_destination(identity.clone(), DestinationName::new("stamps", "timing")).await;
        let hash = local.lock().await.desc.address_hash;
        let started = Instant::now();
        owner.send_announce(&local, None).await;
        let stamp = heard_stamp(&mut heard, hash, Duration::from_secs(1800)).await;
        eprintln!(
            "{run} announce accepted by an enforcing peer after {:?}: {stamp:?}",
            started.elapsed()
        );
    }
    for (label, initiator) in [("stamped", ""), ("unstamped", "[stamps]\nstamp_lrs = false\n")] {
        let responder = node("responder", "", None);
        let initiator = node("initiator", initiator, None);
        let local = destination(&responder, "timing").await;
        let desc = local.lock().await.desc;
        let _wire = wire(&initiator, &responder).await;
        let started = Instant::now();
        let link = initiator.link(desc).await;
        while link.lock().await.status() != LinkStatus::Active {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        eprintln!("{label} Link to a lenient responder active after {:?}", started.elapsed());
    }
}
