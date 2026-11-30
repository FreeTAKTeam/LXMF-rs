use super::*;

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
