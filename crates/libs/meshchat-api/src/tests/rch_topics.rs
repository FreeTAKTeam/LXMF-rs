use super::*;
use rns_rpc::MessageRecord;
use std::collections::HashSet;

const HUB: &str = "0123456789abcdef0123456789abcdef";

fn announce(daemon: &RpcDaemon, peer: &str, name: &str, capabilities: &[&str]) {
    daemon
        .accept_announce_with_metadata(
            peer.into(),
            1_700_000_000,
            Some(name.into()),
            None,
            None,
            Some(capabilities.iter().map(|cap| (*cap).to_owned()).collect()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("announce");
}

fn reply(daemon: &RpcDaemon, id: String, fields: Value) {
    daemon
        .accept_inbound(MessageRecord {
            id,
            source: HUB.into(),
            destination: "local".into(),
            title: String::new(),
            content: "mission-sync".into(),
            timestamp: 1_700_000_100,
            direction: "in".into(),
            fields: Some(fields),
            receipt_status: None,
        })
        .expect("hub reply");
}

/// Stands in for an RCH hub: answers each field 9 command the daemon sends to HUB with an
/// acknowledgement and then a result, as RCH does. `refuse` rejects every command instead.
fn spawn_hub(daemon: Arc<RpcDaemon>, refuse: bool) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut answered = HashSet::new();
        loop {
            let listed = daemon
                .handle_rpc(RpcRequest {
                    id: 1,
                    method: "list_messages".into(),
                    params: Some(json!({"peer_id":HUB,"limit":500})),
                })
                .expect("list messages")
                .result
                .unwrap_or_default();
            for message in listed["messages"].as_array().cloned().unwrap_or_default() {
                let command = &message["fields"]["9"][0];
                let Some(id) = command["command_id"].as_str() else { continue };
                if !answered.insert(id.to_owned()) {
                    continue;
                }
                let result = |status: &str| json!({"command_id":"hub-side","correlation_id":id,"status":status});
                reply(&daemon, format!("ack-{id}"), json!({"10":result("accepted")}));
                if refuse {
                    let mut rejected = result("rejected");
                    rejected["reason"] = json!("Only registered members may use this hub");
                    reply(&daemon, format!("res-{id}"), json!({"10":rejected}));
                    continue;
                }
                let payload = match command["command_type"].as_str() {
                    Some("topic.list") => json!({"topics":[
                        {"TopicID":"general","TopicName":"General","TopicDescription":"Everyone","SubscriberCount":3},
                        {"topic_id":"weather","topic_name":"Weather","subscriber_count":1}
                    ]}),
                    _ => json!({"TopicID":command["args"]["TopicID"]}),
                };
                // The event arrives as JSON text here, to cover hubs that send it that way.
                let event =
                    json!({"event_type":"mission.topic","correlation_id":id,"payload":payload});
                reply(
                    &daemon,
                    format!("res-{id}"),
                    json!({"10":result("result"),"13":event.to_string()}),
                );
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
}

#[tokio::test]
async fn hubs_lists_only_topic_brokers() {
    let daemon = Arc::new(RpcDaemon::test_instance());
    announce(&daemon, HUB, "Halifax RCH", &["topic_broker", "telemetry_relay"]);
    announce(&daemon, "fedcba9876543210fedcba9876543210", "Plain peer", &["propagation"]);
    let app = router(daemon, None);
    let (status, body) = call(app, "GET", "/api/v1/rch/hubs", None).await;
    assert_eq!(status, StatusCode::OK);
    let hubs = body["hubs"].as_array().expect("hubs");
    assert_eq!(hubs.len(), 1);
    assert_eq!(hubs[0]["destination_hash"], HUB);
    assert_eq!(hubs[0]["display_name"], "Halifax RCH");
}

#[tokio::test]
async fn topics_subscribe_and_unsubscribe_round_trip_through_the_hub() {
    let daemon = Arc::new(RpcDaemon::test_instance());
    let hub = spawn_hub(Arc::clone(&daemon), false);
    let app = router(daemon, None);
    let topics = format!("/api/v1/rch/{HUB}/topics");

    let (status, body) = call(app.clone(), "GET", &topics, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["topics"][0]["topic_id"], "general");
    assert_eq!(body["topics"][0]["name"], "General");
    assert_eq!(body["topics"][0]["description"], "Everyone");
    assert_eq!(body["topics"][0]["subscriber_count"], 3);
    assert_eq!(body["topics"][1]["topic_id"], "weather");
    assert_eq!(body["topics"][0]["subscribed"], false);

    let (status, body) =
        call(app.clone(), "POST", &format!("{topics}/general/subscribe"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["subscribed"], true);
    let (_, body) = call(app.clone(), "GET", &topics, None).await;
    assert_eq!(body["topics"][0]["subscribed"], true);
    assert_eq!(body["topics"][1]["subscribed"], false);

    let (status, _) =
        call(app.clone(), "POST", &format!("{topics}/general/unsubscribe"), None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = call(app, "GET", &topics, None).await;
    assert_eq!(body["topics"][0]["subscribed"], false);
    hub.abort();
}

#[tokio::test]
async fn hub_refusal_is_returned_with_its_reason() {
    let daemon = Arc::new(RpcDaemon::test_instance());
    let hub = spawn_hub(Arc::clone(&daemon), true);
    let app = router(daemon, None);
    let (status, body) = call(app, "GET", &format!("/api/v1/rch/{HUB}/topics"), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["message"], "Only registered members may use this hub");
    hub.abort();
}

#[tokio::test]
async fn topic_routes_reject_a_bad_hub_hash() {
    let app = router(Arc::new(RpcDaemon::test_instance()), None);
    let (status, _) = call(app, "GET", "/api/v1/rch/not-a-hash/topics", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn topic_posts_carry_topic_id_on_the_wire_and_back() {
    let daemon = Arc::new(RpcDaemon::test_instance());
    let app = router(Arc::clone(&daemon), None);
    let (status, sent) = call(
        app.clone(),
        "POST",
        "/api/v1/lxmf-messages/send",
        Some(json!({"lxmf_message":{"destination_hash":HUB,"content":"hello",
            "fields":{"topic_id":"general"}}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    assert_eq!(sent["lxmf_message"]["fields"]["topic_id"], "general");
    reply(
        &daemon,
        "relayed-1".into(),
        json!({"TopicID":"general","SenderID":"fedcba9876543210fedcba9876543210"}),
    );
    let (_, history) =
        call(app.clone(), "GET", &format!("/api/v1/lxmf-messages/conversation/{HUB}"), None).await;
    let messages = history["lxmf_messages"].as_array().expect("history");
    assert!(messages.iter().all(|message| message["fields"]["topic_id"] == "general"));
    assert!(messages
        .iter()
        .any(|message| message["fields"]["sender_id"] == "fedcba9876543210fedcba9876543210"));
    let (status, _) = call(
        app,
        "POST",
        "/api/v1/lxmf-messages/send",
        Some(
            json!({"lxmf_message":{"destination_hash":HUB,"content":"x","fields":{"topic_id":7}}}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn topic_hub_config_validates_and_saves() {
    let app = router(Arc::new(RpcDaemon::test_instance()), None);
    let key = "rch_hub_destination_hash";
    let (status, _) =
        call(app.clone(), "PATCH", "/api/v1/config", Some(json!({"config":{key:"nope"}}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) =
        call(app, "PATCH", "/api/v1/config", Some(json!({"config":{key:HUB.to_uppercase()}})))
            .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["config"][key], HUB);
}
