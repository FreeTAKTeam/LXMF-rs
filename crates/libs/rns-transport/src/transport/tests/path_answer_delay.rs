//! A relay that knows a path answers as soon as the grace period is over. The
//! clock is paused, so the delays are exact.
use super::*;
use crate::iface::{IfaceRole, InterfaceChannel};

const GRACE: Duration = Duration::from_millis(400);
const ROAMING_GRACE: Duration = Duration::from_millis(1_900);
const TIMER: Duration = Duration::from_millis(5);

fn relay() -> Transport {
    let identity = PrivateIdentity::new_from_name("path-answer-delay");
    let mut config = TransportConfig::new("relay", &identity, true);
    config.set_transport_enabled(true);
    Transport::new(config)
}

async fn interface(relay: &Transport, mode: InterfaceMode) -> InterfaceChannel {
    let manager = relay.iface_manager();
    let mut manager = manager.lock().await;
    manager.new_channel_with_role_and_mode(128, IfaceRole::Unicast, mode)
}

/// Learns a path from an answer, which a relay caches and does not rebroadcast.
async fn learn_path(relay: &Transport, iface: AddressHash) -> AddressHash {
    let mut destination = SingleInputDestination::new(
        PrivateIdentity::new_from_rand(OsRng),
        DestinationName::new("lxmf", "delivery"),
    );
    let mut announce = destination.announce(OsRng, None).expect("announce");
    announce.context = PacketContext::PathResponse;
    announce.header.hops = 2;
    let source = crate::iface::IfaceSource::None;
    handle_announce(&announce, relay.get_handler().lock().await, iface, source).await;
    announce.destination
}

async fn ask(relay: &Transport, destination: AddressHash, iface: AddressHash) {
    let handler = relay.get_handler();
    let mut handler = handler.lock().await;
    let request = handler.path_requests.generate(&destination, None);
    handle_path_request(&request, &mut handler, iface).await;
}

async fn answer(channel: &mut InterfaceChannel) -> AddressHash {
    let message = timeout(Duration::from_secs(10), channel.tx_channel.recv())
        .await
        .expect("answer in time")
        .expect("open interface");
    assert_eq!(message.packet.context, PacketContext::PathResponse);
    assert!(matches!(message.tx_type, TxMessageType::Direct(iface) if iface == channel.address));
    message.packet.destination
}

fn assert_due(asked: Instant, grace: Duration, label: &str) {
    let delay = asked.elapsed();
    assert!(delay > grace, "{label}: answered after {delay:?}, inside the grace period");
    assert!(delay <= grace + TIMER, "{label}: answered after {delay:?} instead of {grace:?}");
}

#[tokio::test(start_paused = true)]
async fn a_known_path_is_answered_when_the_grace_period_ends() {
    for (mode, grace) in [(InterfaceMode::Full, GRACE), (InterfaceMode::Roaming, ROAMING_GRACE)] {
        let relay = relay();
        let learned = interface(&relay, InterfaceMode::Full).await;
        let mut requester = interface(&relay, mode).await;
        let destination = learn_path(&relay, learned.address).await;

        // Any moment between two ticks of the announce timer.
        for step in 0..10 {
            tokio::time::sleep(Duration::from_millis(1_130)).await;
            let asked = Instant::now();
            ask(&relay, destination, requester.address).await;
            assert_eq!(answer(&mut requester).await, destination);
            assert_due(asked, grace, &format!("{mode:?}, request {step}"));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_is_due_first_does_not_wait_for_an_earlier_request() {
    let relay = relay();
    let learned = interface(&relay, InterfaceMode::Full).await;
    let mut roaming = interface(&relay, InterfaceMode::Roaming).await;
    let mut requester = interface(&relay, InterfaceMode::Full).await;
    let first = learn_path(&relay, learned.address).await;
    let second = learn_path(&relay, learned.address).await;

    let asked_first = Instant::now();
    ask(&relay, first, roaming.address).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let asked_second = Instant::now();
    ask(&relay, second, requester.address).await;

    assert_eq!(answer(&mut requester).await, second);
    assert_due(asked_second, GRACE, "second request");
    assert_eq!(answer(&mut roaming).await, first);
    assert_due(asked_first, ROAMING_GRACE, "first request");
}

/// More answers than one batch of file reads, all due at the same time.
#[tokio::test(start_paused = true)]
async fn answers_read_from_disk_are_sent_when_the_grace_period_ends() {
    const PATHS: usize = 80;
    let storage = tempfile::tempdir().expect("storage");
    let relay = relay();
    let learned = interface(&relay, InterfaceMode::Full).await;
    let mut requester = interface(&relay, InterfaceMode::Full).await;
    let mut destinations = Vec::new();
    for _ in 0..PATHS {
        destinations.push(learn_path(&relay, learned.address).await);
    }
    let saved = relay.save_reticulum_path_table(storage.path()).await.expect("save");
    assert_eq!(saved, PATHS);

    let asked = Instant::now();
    for destination in &destinations {
        ask(&relay, *destination, requester.address).await;
    }
    let mut answered = Vec::new();
    for _ in 0..PATHS {
        answered.push(answer(&mut requester).await);
        assert_due(asked, GRACE, "answer from disk");
    }
    answered.sort();
    destinations.sort();
    assert_eq!(answered, destinations);
}
