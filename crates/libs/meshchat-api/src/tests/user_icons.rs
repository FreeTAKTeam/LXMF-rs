use super::*;

#[tokio::test]
async fn peer_icon_from_inbound_field_is_listed_for_conversations_and_announces() {
    let daemon = Arc::new(RpcDaemon::test_instance());
    let source = "52118fa6f1240342cb730dabdf1d4ca1";
    let quiet = "0123456789abcdef0123456789abcdef";
    daemon.accept_announce(source.into(), 1).expect("announce");
    daemon.accept_announce(quiet.into(), 1).expect("announce");
    daemon
        .accept_inbound(rns_rpc::MessageRecord {
            id: "with-icon".into(),
            source: source.into(),
            destination: "19abf5a03e0beb386ed605dbcca1ea75".into(),
            title: String::new(),
            content: "hello".into(),
            timestamp: 2,
            direction: "in".into(),
            fields: Some(json!({"4":["account",[255,0,16],[0,0,0]]})),
            receipt_status: None,
        })
        .expect("store inbound message");
    let expected =
        json!({"icon_name":"account","foreground_colour":"#ff0010","background_colour":"#000000"});
    let app = router(daemon, None);
    let (status, response) = call(app.clone(), "GET", "/api/v1/lxmf/conversations", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["conversations"][0]["lxmf_user_icon"], expected);
    let (status, response) = call(app, "GET", "/api/v1/announces", None).await;
    assert_eq!(status, StatusCode::OK);
    let announces = response["announces"].as_array().expect("announces");
    let icon_of = |peer: &str| {
        announces.iter().find(|entry| entry["destination_hash"] == peer).expect("peer")
            ["lxmf_user_icon"]
            .clone()
    };
    assert_eq!(icon_of(source), expected);
    assert_eq!(icon_of(quiet), Value::Null);
}

#[test]
fn own_icon_is_sent_as_field_4_only_when_fully_configured() {
    let config = |value: Value| value.as_object().expect("config").clone();
    let full = config(json!({
        "lxmf_user_icon_name":"account",
        "lxmf_user_icon_foreground_colour":"#FF0010",
        "lxmf_user_icon_background_colour":"#000000"
    }));
    assert_eq!(chat::own_icon_field(&full), Some(json!(["account", [255, 0, 16], [0, 0, 0]])));
    let mut missing_colour = full.clone();
    missing_colour.insert("lxmf_user_icon_background_colour".into(), Value::Null);
    assert_eq!(chat::own_icon_field(&missing_colour), None);
    let mut bad_colour = full.clone();
    bad_colour.insert("lxmf_user_icon_foreground_colour".into(), json!("#12345"));
    assert_eq!(chat::own_icon_field(&bad_colour), None);
    let mut no_name = full;
    no_name.insert("lxmf_user_icon_name".into(), json!(""));
    assert_eq!(chat::own_icon_field(&no_name), None);
}

#[tokio::test]
async fn announces_say_their_aspect_and_filter_by_it() {
    let daemon = Arc::new(RpcDaemon::test_instance());
    let (peer, node, unnamed) = (
        "aaaa0000aaaa0000aaaa0000aaaa0000",
        "bbbb0000bbbb0000bbbb0000bbbb0000",
        "cccc0000cccc0000cccc0000cccc0000",
    );
    for destination in [peer, node, unnamed] {
        daemon.accept_announce(destination.into(), 1).expect("announce");
    }
    daemon.record_announce_aspect(peer, "lxmf.delivery", 1).expect("aspect");
    daemon.record_announce_aspect(node, "nomadnetwork.node", 1).expect("aspect");
    let app = router(daemon, None);
    let aspects = |response: &Value| {
        let mut out: Vec<(String, Value)> = response["announces"]
            .as_array()
            .expect("announces")
            .iter()
            .map(|entry| {
                (
                    entry["destination_hash"].as_str().expect("hash").to_owned(),
                    entry["aspect"].clone(),
                )
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    };
    let (status, all) = call(app.clone(), "GET", "/api/v1/announces", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        aspects(&all),
        [
            (peer.into(), json!("lxmf.delivery")),
            (node.into(), json!("nomadnetwork.node")),
            (unnamed.into(), Value::Null)
        ]
    );
    let (_, nodes) = call(app, "GET", "/api/v1/announces?aspect=nomadnetwork.node", None).await;
    assert_eq!(aspects(&nodes), [(node.into(), json!("nomadnetwork.node"))]);
}
