use super::*;
use crate::transport::path_requests::PathRequests;
use rns_core::stamp::{PATH_REQUEST_RELAYED_FLAG, PATH_REQUEST_STAMPED_FLAG};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../test-support/fixtures/rns_1_6_1_path_request_stamps.json"
    ))
    .expect("reference fixture")
}

fn hex_field(value: &Value) -> Option<Vec<u8>> {
    value.as_str().map(|text| hex::decode(text).expect("hex"))
}

fn kind(stamp: &PathRequestStamp) -> &'static str {
    match stamp {
        PathRequestStamp::Valid { .. } => "valid",
        PathRequestStamp::Relayed => "relayed",
        PathRequestStamp::Insufficient { .. } => "insufficient",
        PathRequestStamp::Unrecognized => "unrecognized",
        PathRequestStamp::Unstamped => "unstamped",
    }
}

/// Every reference request decodes, and is judged, as Python 1.6.1 does at
/// each recorded cost.
#[test]
fn decode_and_judgement_match_python_reference() {
    let fixture = fixture();
    let mut checked = 0;
    for case in fixture["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("name");
        let data = hex_field(&case["data"]).expect("data");
        for expected in case["outcomes"].as_array().expect("outcomes") {
            let decoded = PathRequest::decode(&data, "test");
            if expected["accepted"] == false {
                assert!(decoded.is_none(), "{name}: Python rejects it");
                continue;
            }
            let mut request = decoded.unwrap_or_else(|| panic!("{name}: Python accepts it"));
            assert_eq!(
                Some(request.destination.as_slice().to_vec()),
                hex_field(&expected["destination"])
            );
            let requester = request.requesting_transport.map(|id| id.as_slice().to_vec());
            assert_eq!(requester, hex_field(&expected["requester"]), "{name}");
            assert_eq!(Some(request.tag_bytes.clone()), hex_field(&expected["tag"]), "{name}");
            let extension = request.extension.map(|ext| ext.to_vec());
            assert_eq!(extension, hex_field(&expected["extension"]), "{name}");

            let fp = expected["required_fp"].as_u64().expect("fp") as u16;
            let required = StampCost::from_fp(fp).expect("cost");
            request.judge_stamp(&PathRequestStampPolicy { required, enforced: false });

            let relayed = request.extension.map(|ext| ext[1]) == Some(PATH_REQUEST_RELAYED_FLAG);
            let expected_kind = match (expected["marker"] == true, expected["stamp_ok"] == true) {
                (_, true) => "valid",
                (true, false) if relayed => "relayed",
                (true, false) => "insufficient",
                (false, _) if request.extension.is_some() => "unrecognized",
                (false, _) => "unstamped",
            };
            assert_eq!(kind(&request.stamp), expected_kind, "{name} at {fp}");
            if let Some(value) = request.stamp.value() {
                assert_eq!(Some(u64::from(value.fp())), expected["value_fp"].as_u64(), "{name}");
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 9, "every accepted reference outcome was checked");
}

fn requests(emission: Option<StampCost>, enforced: bool) -> PathRequests {
    let mut requests = PathRequests::new("test", Some(AddressHash::new([9; 16])), 16, 16, 30);
    requests.set_stamp_settings(PathRequestStampSettings {
        policy: PathRequestStampPolicy { enforced, ..Default::default() },
        emission,
    });
    requests
}

#[test]
fn own_requests_are_stamped_only_when_stamping_is_on() {
    let destination = AddressHash::new([3; 16]);
    let plain = requests(None, false).generate(&destination, None);
    assert_eq!(plain.data.as_slice().len(), PATH_REQUEST_LENGTH);

    let value = StampCost::PATH_REQUEST_VALUE;
    let stamped = requests(Some(value), false).generate(&destination, None);
    assert_eq!(stamped.data.as_slice().len(), PATH_REQUEST_STAMPED_LENGTH);
    let mut request = PathRequest::decode(stamped.data.as_slice(), "test").expect("decodes");
    assert_eq!(request.extension.expect("extension")[1], PATH_REQUEST_STAMPED_FLAG);
    request.judge_stamp(&PathRequestStampPolicy::default());
    assert!(request.stamp.is_valid(), "mined to 15.8, the default requirement");
}

#[test]
fn enforcement_drops_requests_without_a_valid_stamp() {
    let destination = AddressHash::new([4; 16]);
    let iface = AddressHash::new([1; 16]);
    let mut receiver = requests(None, true);
    let unstamped = requests(None, false).generate(&destination, None);
    assert!(receiver.decode(unstamped.data.as_slice(), iface).is_none());

    let value = StampCost::PATH_REQUEST_VALUE;
    let stamped = requests(Some(value), false).generate(&destination, None);
    let admitted = receiver.decode(stamped.data.as_slice(), iface).expect("admitted");
    assert!(admitted.stamp.is_valid());

    let other = requests(None, false).generate(&AddressHash::new([8; 16]), None);
    let answered = requests(None, false).decode(other.data.as_slice(), iface).expect("answered");
    assert_eq!(answered.stamp, PathRequestStamp::Unstamped);
}

#[test]
fn relays_keep_the_stamp_or_mark_unstamped_requests() {
    let iface = AddressHash::new([1; 16]);
    let value = StampCost::PATH_REQUEST_VALUE;
    let stamped = requests(Some(value), false).generate(&AddressHash::new([5; 16]), None);
    let received = PathRequest::decode(stamped.data.as_slice(), "test").expect("decodes");

    let mut relay = requests(Some(value), false);
    let forwarded = relay.relay(&received, Some(iface)).expect("relayed");
    let mut again = PathRequest::decode(forwarded.data.as_slice(), "test").expect("decodes");
    assert_eq!(again.extension, received.extension, "the origin's stamp travels on");
    assert_eq!(again.tag_bytes, received.tag_bytes);
    again.judge_stamp(&PathRequestStampPolicy::default());
    assert!(again.stamp.is_valid());

    let plain = requests(None, false).generate(&AddressHash::new([6; 16]), None);
    let received = PathRequest::decode(plain.data.as_slice(), "test").expect("decodes");
    let forwarded = relay.relay(&received, Some(iface)).expect("relayed");
    let mut marked = PathRequest::decode(forwarded.data.as_slice(), "test").expect("decodes");
    assert_eq!(marked.extension, Some(RELAYED_PATH_REQUEST_EXTENSION));
    marked.judge_stamp(&PathRequestStampPolicy::default());
    assert_eq!(marked.stamp, PathRequestStamp::Relayed);

    let forwarded = requests(None, false).relay(&received, Some(iface)).expect("relayed");
    assert_eq!(forwarded.data.as_slice().len(), PATH_REQUEST_LENGTH, "no marker when not stamping");
}

#[test]
fn an_interface_pr_cost_replaces_the_transport_requirement() {
    let destination = AddressHash::new([7; 16]);
    let iface = AddressHash::new([1; 16]);
    let value = StampCost::PATH_REQUEST_VALUE;
    let stamped = requests(Some(value), false).generate(&destination, None);
    let above = StampCost::from_cost(30.0).expect("cost");
    let refused =
        requests(None, true).decode_with_cost(stamped.data.as_slice(), iface, Some(above));
    assert!(refused.is_none(), "a 15.8 stamp misses the interface's 30.0");

    let at = StampCost::from_cost(15.0).expect("cost");
    let admitted = requests(None, true)
        .decode_with_cost(stamped.data.as_slice(), iface, Some(at))
        .expect("admitted on an interface asking 15.0");
    assert!(admitted.stamp.is_valid());
}
