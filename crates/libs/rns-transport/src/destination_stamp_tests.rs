use super::*;
use crate::destination::{DestinationAnnounce, DestinationName};
use crate::identity::PrivateIdentity;

fn destination() -> Arc<Mutex<SingleInputDestination>> {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    Arc::new(Mutex::new(SingleInputDestination::new(
        identity,
        DestinationName::new("fabric", "stampemit"),
    )))
}

fn cheap(value: f64, link_cost: f64) -> AnnounceStampEmission {
    AnnounceStampEmission {
        value: StampCost::from_cost(value).expect("value"),
        link_cost: StampCost::from_cost(link_cost).expect("link cost"),
    }
}

fn live() -> CancellationToken {
    CancellationToken::new()
}

#[tokio::test]
async fn mining_stops_when_cancelled() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = ensure_destination_stamp(&destination(), cheap(90.0, 1.0), None, &cancel).await;
    assert_eq!(result, Err(StampMiningError::Cancelled));
}

#[tokio::test]
async fn a_second_call_while_mining_reports_pending_instead_of_mining_again() {
    let destination = destination();
    let hash = destination.lock().await.desc.address_hash;
    let gate = mining_gate(&hash);
    let held = gate.lock().await;
    let result = ensure_destination_stamp(&destination, cheap(6.0, 1.0), None, &live()).await;
    assert_eq!(result, Err(StampMiningError::Pending));
    drop(held);
    assert!(ensure_destination_stamp(&destination, cheap(6.0, 1.0), None, &live()).await.is_ok());
}

#[test]
fn defaults_match_upstream_and_link_cost_is_capped() {
    let defaults = AnnounceStampEmission::default();
    assert_eq!(defaults.value, StampCost::DESTINATION_VALUE);
    assert_eq!(defaults.capped_link_cost(), StampCost::LINK_REQUEST_COST);
    assert_eq!(cheap(1.0, 99.0).capped_link_cost().fp(), (LINK_COST_CAP * COST_FP) as u16);
}

#[tokio::test]
async fn stamped_announces_validate_and_strip_with_the_announced_link_cost() {
    let destination = destination();
    let value = ensure_destination_stamp(&destination, cheap(7.0, 9.25), None, &live())
        .await
        .expect("mined");
    assert!(value.fp() >= 7 * COST_FP);

    let packet = destination.lock().await.announce(OsRng, Some(b"\x91\xa4data")).expect("announce");
    let required = StampCost::from_cost(7.0).expect("cost");
    let info = DestinationAnnounce::validate_with_stamp_cost(&packet, required).expect("valid");
    assert_eq!(info.app_data, b"\x91\xa4data");
    assert_eq!(info.stamp.link_cost(), StampCost::from_cost(9.25).ok());
    assert_eq!(info.stamp.value(), Some(value));

    let bare = destination.lock().await.announce(OsRng, None).expect("announce");
    let info = DestinationAnnounce::validate_with_stamp_cost(&bare, required).expect("valid");
    assert!(info.app_data.is_empty() && info.stamp.is_valid());
}

#[tokio::test]
async fn stamps_are_stored_reused_and_remined_only_when_too_low() {
    let store = tempfile::tempdir().expect("tempdir");
    let first = destination();
    let value =
        ensure_destination_stamp(&first, cheap(6.0, 12.5), Some(store.path()), &live()).await;
    let value = value.expect("mined");
    let (hash, material, stamp) = {
        let destination = first.lock().await;
        let stamp = destination.announce_stamp().expect("stamp").stamp;
        (destination.desc.address_hash, destination.announce_stamp_material(), stamp)
    };
    assert!(destination_stamp_file(store.path(), &hash).is_file());

    let required = StampCost::from_cost(6.0).expect("cost");
    let loaded = load_destination_stamp(store.path(), &hash, &material, required);
    assert_eq!(loaded, Some((stamp, value)));
    // A stamp meets a 6-bit target for other material once in 64 draws, so
    // pick material it really fails.
    let other = (0u8..)
        .map(|n| [b"other material ".as_slice(), &[n]].concat())
        .find(|other| !stamp_valid(&stamp, required, other))
        .expect("material the stamp fails");
    assert_eq!(load_destination_stamp(store.path(), &hash, &other, required), None);
    let higher = StampCost::from_fp_saturating(value.fp() + 1);
    assert_eq!(load_destination_stamp(store.path(), &hash, &material, higher), None);

    // A link cost change keeps the stamp; a higher target replaces it.
    let again =
        ensure_destination_stamp(&first, cheap(6.0, 3.0), Some(store.path()), &live()).await;
    assert_eq!(again.expect("kept"), value);
    let kept = *first.lock().await.announce_stamp().expect("stamp");
    assert_eq!((kept.stamp, kept.link_cost), (stamp, StampCost::from_cost(3.0).expect("cost")));
}

#[test]
fn malformed_or_foreign_stamp_files_are_ignored() {
    let store = tempfile::tempdir().expect("tempdir");
    let hash = AddressHash::new([7; 16]);
    let material = b"material";
    let required = StampCost::ZERO;
    let path = destination_stamp_file(store.path(), &hash);
    assert!(path.ends_with("07070707070707070707070707070707.dstamp"));
    for bytes in [vec![0xC1], vec![0x80], b"not msgpack at all".to_vec()] {
        fs::write(&path, bytes).expect("write");
        assert_eq!(load_destination_stamp(store.path(), &hash, material, required), None);
    }
    store_destination_stamp(store.path(), &hash, &[1; 14], StampValue::default()).expect("store");
    assert!(load_destination_stamp(store.path(), &hash, material, required).is_some());
    let mut entry =
        rmpv::decode::read_value(&mut fs::read(&path).expect("read").as_slice()).expect("decode");
    if let Value::Map(fields) = &mut entry {
        fields[0].1 = Value::from(2u64);
    }
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &entry).expect("encode");
    fs::write(&path, bytes).expect("write");
    assert_eq!(load_destination_stamp(store.path(), &hash, material, required), None, "version");
}

#[cfg(target_os = "linux")]
#[test]
fn search_thread_priority_is_lowered_for_that_thread_only() {
    let before = rustix::process::getpriority_process(None).expect("own priority");
    let lowered = std::thread::spawn(|| {
        lower_thread_priority();
        rustix::process::getpriority_process(None).expect("thread priority")
    })
    .join()
    .expect("search thread");
    assert_eq!(lowered, (before + MINER_NICENESS).min(19));
    assert_eq!(rustix::process::getpriority_process(None).expect("own priority"), before);
}
