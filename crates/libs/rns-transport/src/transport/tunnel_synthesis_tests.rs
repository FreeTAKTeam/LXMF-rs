use super::*;

fn local_info() -> LocalSynthesisInfo {
    LocalSynthesisInfo {
        transport_enabled: true,
        destination_cost: StampCost::DESTINATION_COST,
        path_request_cost: StampCost::PATH_REQUEST_COST,
    }
}

/// Body built as Python 1.6.2 `synthesize_tunnel` builds it.
fn python_body(identity: &PrivateIdentity, interface_hash: Hash, ext: &[u8]) -> Vec<u8> {
    let public = identity.as_identity();
    let mut signed = Vec::new();
    signed.extend_from_slice(public.public_key_bytes());
    signed.extend_from_slice(public.verifying_key_bytes());
    signed.extend_from_slice(interface_hash.as_slice());
    signed.extend_from_slice(&[7u8; ADDRESS_HASH_SIZE]);
    signed.extend_from_slice(ext);
    let signature = identity.sign(&signed);
    let mut body = signed[..LEGACY_LEN - SIGNATURE_LENGTH].to_vec();
    body.extend_from_slice(&signature.to_bytes());
    body.extend_from_slice(ext);
    body
}

fn ext(entries: Vec<(u64, RmpValue)>) -> Vec<u8> {
    let map = RmpValue::Map(entries.into_iter().map(|(k, v)| (RmpValue::from(k), v)).collect());
    let mut out = Vec::new();
    rmpv::encode::write_value(&mut out, &map).unwrap();
    out
}

fn rns_ext() -> Vec<(u64, RmpValue)> {
    vec![
        (TRANSPORT_IMPL, RmpValue::from("RNS")),
        (TRANSPORT_VERS, RmpValue::from("1.6.2")),
        (TRANSPORT, RmpValue::Boolean(true)),
        (DST_COST, RmpValue::F64(23.5)),
        (PR_COST, RmpValue::F64(15.8)),
    ]
}

#[test]
fn legacy_and_extended_forms_name_the_same_tunnel() {
    let identity = PrivateIdentity::new_from_name("tunnel-synthesis");
    let interface_hash = Hash::new_from_slice(b"iface");
    let legacy = synthesis_packet(&identity, interface_hash, None);
    let extended = synthesis_packet(&identity, interface_hash, Some(local_info()));
    assert_eq!(legacy.data.len(), LEGACY_LEN);
    assert!(extended.data.len() > LEGACY_LEN);

    let legacy = parse_synthesis(legacy.data.as_slice()).unwrap();
    let extended = parse_synthesis(extended.data.as_slice()).unwrap();
    assert_eq!(legacy.tunnel_id, extended.tunnel_id);
    assert!(legacy.remote.is_none());
    let remote = extended.remote.unwrap();
    assert_eq!(remote.implementation, IMPLEMENTATION_NAME);
    assert!(remote.transport_enabled);
    assert_eq!(remote.destination_cost, StampCost::DESTINATION_COST);
    assert_eq!(remote.path_request_cost, StampCost::PATH_REQUEST_COST);
}

#[test]
fn python_1_6_extended_synthesis_is_accepted() {
    let identity = PrivateIdentity::new_from_name("python-node");
    let body = python_body(&identity, Hash::new_from_slice(b"py-iface"), &ext(rns_ext()));
    let parsed = parse_synthesis(&body).unwrap();
    let remote = parsed.remote.unwrap();
    assert_eq!(remote.implementation, "RNS");
    assert_eq!(remote.version, vec![1, 6, 2]);
    assert_eq!(remote.destination_cost, StampCost::DESTINATION_COST);
    assert_eq!(remote.path_request_cost, StampCost::PATH_REQUEST_COST);
}

#[test]
fn extension_is_covered_by_the_signature() {
    let identity = PrivateIdentity::new_from_name("python-node");
    let mut body = python_body(&identity, Hash::new_from_slice(b"py-iface"), &ext(rns_ext()));
    let last = body.len() - 1;
    body[last] ^= 0x01;
    assert!(matches!(parse_synthesis(&body), Err(RnsError::IncorrectSignature)));
}

#[test]
fn extension_is_validated_as_python_does() {
    let identity = PrivateIdentity::new_from_name("python-node");
    let iface = Hash::new_from_slice(b"py-iface");
    let mutate = |key: u64, value: Option<RmpValue>| {
        let mut entries = rns_ext();
        entries.retain(|(k, _)| *k != key);
        if let Some(value) = value {
            entries.push((key, value));
        }
        parse_synthesis(&python_body(&identity, iface, &ext(entries)))
    };
    assert!(mutate(TRANSPORT_IMPL, None).is_err());
    assert!(mutate(TRANSPORT_IMPL, Some(RmpValue::from(" RNS"))).is_err());
    assert!(mutate(TRANSPORT_VERS, Some(RmpValue::from("beta"))).is_err());
    assert!(mutate(TRANSPORT, Some(RmpValue::from(1))).is_err());
    assert!(mutate(DST_COST, Some(RmpValue::from(23))).is_err());
    assert!(mutate(PR_COST, None).is_err());
    assert!(mutate(TRANSPORT_VERS, Some(RmpValue::from("1.6.2rc1"))).is_ok());
    assert!(parse_synthesis(&python_body(&identity, iface, &[0xc0])).is_err());
}

#[test]
fn oversized_and_short_bodies_are_refused() {
    let identity = PrivateIdentity::new_from_name("python-node");
    let iface = Hash::new_from_slice(b"py-iface");
    let mut entries = rns_ext();
    entries.push((0x10, RmpValue::Binary(vec![0; PACKET_MDU])));
    assert!(parse_synthesis(&python_body(&identity, iface, &ext(entries))).is_err());
    assert!(parse_synthesis(&[0u8; LEGACY_LEN - 1]).is_err());
}

#[test]
fn name_and_version_helpers_match_python() {
    assert_eq!(sanitize_name("  -LXMF-rs  "), "LXMF-rs");
    assert_eq!(sanitize_name("Node  (Test)"), "Node (Test)");
    assert_eq!(sanitize_name("x.."), "x");
    assert_eq!(version_tuple("1.6.2"), Some(vec![1, 6, 2]));
    assert_eq!(version_tuple("0.19.0-dev"), Some(vec![0, 19, 0]));
    assert_eq!(version_tuple("2.x.1"), Some(vec![2]));
    assert_eq!(version_tuple("v1"), None);
}
