//! Reticulum Community Hub (RCH) topics: the hubs this node has heard, each hub's topic list,
//! and topic subscriptions. The daemon sends the hub's field `9` mission command and waits for
//! its reply (field `10` result, field `13` event), so a client only calls REST.

use crate::{control, ApiError, ApiResult, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use rand_core::{OsRng, RngCore};
use serde_json::{json, Value};
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::sync::broadcast::error::RecvError;

/// RCH announces this capability on its LXMF delivery destination.
const HUB_CAPABILITY: &str = "topic_broker";
/// Hub replies cross the mesh (often LoRa), so allow a slow round trip.
const REPLY_TIMEOUT: Duration = Duration::from_secs(60);
/// Local config key: `{hub hash: [topic ids]}` this node subscribed to.
const SUBSCRIPTIONS_KEY: &str = "rch_subscribed_topics";
pub(super) const HUB_KEY: &str = "rch_hub_destination_hash";

/// Every announced destination with the `topic_broker` capability, newest announce first.
pub(super) async fn hubs(State(state): State<Arc<AppState>>) -> ApiResult {
    let value = state.rpc("list_announces", Some(json!({"limit":5000}))).await?;
    let entries = value
        .get("announces")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::unavailable("daemon announce list is malformed"))?;
    let mut seen = HashSet::new();
    let hubs: Vec<Value> = entries
        .iter()
        .filter(|entry| {
            entry
                .get("capabilities")
                .and_then(Value::as_array)
                .is_some_and(|caps| caps.iter().any(|cap| cap.as_str() == Some(HUB_CAPABILITY)))
        })
        .filter_map(|entry| {
            let hash = entry.get("peer").and_then(Value::as_str)?.to_ascii_lowercase();
            seen.insert(hash.clone()).then(|| {
                json!({
                    "destination_hash":hash,"display_name":entry.get("name"),
                    "capabilities":entry.get("capabilities"),
                    "updated_at":entry.get("timestamp").and_then(Value::as_i64).unwrap_or_default().to_string()
                })
            })
        })
        .collect();
    Ok(Json(json!({"hubs":hubs})))
}

/// Asks the hub for all its topics (`topic.list`) and marks the ones this node subscribed to.
pub(super) async fn topics(
    State(state): State<Arc<AppState>>,
    Path(hub): Path<String>,
) -> ApiResult {
    let hub = hub_hash(&hub)?;
    let reply = command(&state, &hub, "topic.list", json!({})).await?;
    let listed = reply
        .pointer("/event/payload/topics")
        .or_else(|| reply.pointer("/result/result/topics"))
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError(StatusCode::BAD_GATEWAY, "The hub sent no topic list".into()))?;
    let subscribed = subscribed_topics(&state, &hub).await;
    let topics: Vec<Value> = listed
        .iter()
        .filter_map(|topic| {
            let id = text(topic, "topic_id", "TopicID")?;
            Some(json!({
                "topic_id":id,"name":text(topic, "topic_name", "TopicName").unwrap_or(id),
                "path":text(topic, "topic_path", "TopicPath"),
                "description":text(topic, "topic_description", "TopicDescription"),
                "subscriber_count":topic.get("subscriber_count").or_else(|| topic.get("SubscriberCount")),
                "subscribed":subscribed.contains(id)
            }))
        })
        .collect();
    Ok(Json(json!({"hub":hub,"topics":topics})))
}

pub(super) async fn subscribe(
    State(state): State<Arc<AppState>>,
    Path((hub, topic)): Path<(String, String)>,
) -> ApiResult {
    change_subscription(&state, &hub, &topic, true).await
}

pub(super) async fn unsubscribe(
    State(state): State<Arc<AppState>>,
    Path((hub, topic)): Path<(String, String)>,
) -> ApiResult {
    change_subscription(&state, &hub, &topic, false).await
}

async fn change_subscription(state: &AppState, hub: &str, topic: &str, join: bool) -> ApiResult {
    let hub = hub_hash(hub)?;
    if topic.trim().is_empty() {
        return Err(ApiError::bad("topic id is required"));
    }
    let name = if join { "topic.subscribe" } else { "topic.unsubscribe" };
    let Json(reply) = command(state, &hub, name, json!({"TopicID":topic})).await?;
    let mut local = state.local.write().await;
    let all = local.config.entry(SUBSCRIPTIONS_KEY).or_insert_with(|| json!({}));
    if !all.is_object() {
        *all = json!({});
    }
    let ids = all[hub.as_str()].as_array().cloned().unwrap_or_default();
    let mut ids: Vec<Value> = ids.into_iter().filter(|id| id.as_str() != Some(topic)).collect();
    if join {
        ids.push(json!(topic));
    }
    all[hub.as_str()] = json!(ids);
    let persisted = state.queue_persist(&local)?;
    drop(local);
    AppState::wait_persist(persisted).await?;
    Ok(Json(json!({"hub":hub,"topic_id":topic,"subscribed":join,"event":reply["event"]})))
}

async fn subscribed_topics(state: &AppState, hub: &str) -> HashSet<String> {
    let local = state.local.read().await;
    local
        .config
        .get(SUBSCRIPTIONS_KEY)
        .and_then(|all| all.get(hub))
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

fn hub_hash(hub: &str) -> Result<String, ApiError> {
    control::preferred_propagation_node(&json!(hub))
        .ok()
        .flatten()
        .ok_or_else(|| ApiError::bad("hub must be a 32 hex character destination hash"))
}

fn text<'a>(value: &'a Value, snake: &str, pascal: &str) -> Option<&'a str> {
    value.get(snake).or_else(|| value.get(pascal)).and_then(Value::as_str)
}

/// Sends one mission command to the hub and waits for its final reply: `{result, event}`.
/// The hub first acknowledges (`accepted`) and then answers (`result` or `rejected`).
async fn command(state: &AppState, hub: &str, name: &str, args: Value) -> ApiResult {
    // Subscribe before sending, so a fast reply can't be missed.
    let mut events = state.daemon.subscribe_events();
    let mut id = [0u8; 16];
    OsRng.fill_bytes(&mut id);
    let command_id = hex::encode(id);
    let source = state
        .rpc("status", None)
        .await?
        .get("delivery_destination_hash")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ApiError::unavailable("local LXMF delivery destination is unavailable"))?;
    let mut message_id = [0u8; 32];
    OsRng.fill_bytes(&mut message_id);
    state
        .rpc(
            "send_message_v2",
            Some(json!({
                "id":hex::encode(message_id),"source":source,"destination":hub,"title":"","content":"",
                "fields":{"9":[{"command_type":name,"args":args,"command_id":command_id}]}
            })),
        )
        .await?;
    let deadline = tokio::time::Instant::now() + REPLY_TIMEOUT;
    let mut event = None;
    loop {
        let received = tokio::time::timeout_at(deadline, events.recv()).await.map_err(|_| {
            ApiError(StatusCode::GATEWAY_TIMEOUT, "The hub did not answer in time".into())
        })?;
        let received = match received {
            Ok(received) => received,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return Err(ApiError::unavailable("daemon events stopped")),
        };
        if received.event_type != "inbound"
            || received.payload.pointer("/message/source").and_then(Value::as_str) != Some(hub)
        {
            continue;
        }
        let Some(id) = received.payload.pointer("/message/id").and_then(Value::as_str) else {
            continue;
        };
        let Some(stored) = stored_fields(state, hub, id).await? else { continue };
        let fields = &stored;
        let reply_event = field(fields, "13").filter(|value| answers(value, &command_id));
        let result = field(fields, "10").filter(|value| answers(value, &command_id));
        if reply_event.is_some() {
            event = reply_event;
        }
        match result.as_ref().and_then(|result| result.get("status")).and_then(Value::as_str) {
            Some("rejected") => {
                let result = result.unwrap_or_default();
                let reason =
                    text(&result, "reason", "detail").unwrap_or("The hub refused the request");
                return Err(ApiError(StatusCode::FORBIDDEN, reason.to_owned()));
            }
            Some("result") => return Ok(Json(json!({"result":result,"event":event}))),
            _ => {}
        }
    }
}

/// The stored fields of a hub message. Daemon events hash `correlation_id`, so a reply is
/// matched against the stored copy, which keeps it.
async fn stored_fields(
    state: &AppState,
    hub: &str,
    id: &str,
) -> Result<Option<serde_json::Map<String, Value>>, ApiError> {
    let daemon = Arc::clone(&state.daemon);
    let (hub, id) = (hub.to_owned(), id.to_owned());
    tokio::task::spawn_blocking(move || {
        let recent = daemon
            .list_meshchat_conversation(&hub, None, true, 50)
            .map_err(|error| ApiError::unavailable(error.to_string()))?;
        Ok(recent
            .into_iter()
            .find(|(_, record)| record.id == id)
            .and_then(|(_, record)| record.fields)
            .and_then(|fields| fields.as_object().cloned()))
    })
    .await
    .map_err(|error| ApiError::unavailable(error.to_string()))?
}

/// A reply field, as a JSON object or as JSON text.
fn field(fields: &serde_json::Map<String, Value>, key: &str) -> Option<Value> {
    match fields.get(key)? {
        Value::String(text) => serde_json::from_str(text).ok(),
        value @ Value::Object(_) => Some(value.clone()),
        _ => None,
    }
}

fn answers(reply: &Value, command_id: &str) -> bool {
    ["correlation_id", "command_id"]
        .iter()
        .any(|key| reply.get(*key).and_then(Value::as_str) == Some(command_id))
}

/// Topic fields of a stored message, for the MeshChat JSON: the topic it was posted to, its
/// original sender (hub relays), and a hub's command result and event.
pub(super) fn read_fields(
    raw: &serde_json::Map<String, Value>,
    out: &mut serde_json::Map<String, Value>,
) {
    for (from, to) in [("TopicID", "topic_id"), ("SenderID", "sender_id")] {
        if let Some(value) = raw.get(from).and_then(Value::as_str) {
            out.insert(to.into(), json!(value));
        }
    }
    for (from, to) in [("10", "command_result"), ("13", "event")] {
        if let Some(value) = field(raw, from) {
            out.insert(to.into(), value);
        }
    }
}

/// Splits `topic_id` off a send's fields: returns the remaining fields and its wire field.
pub(super) fn split_send_fields(
    fields: &serde_json::Map<String, Value>,
) -> Result<(serde_json::Map<String, Value>, Option<String>), ApiError> {
    let mut rest = fields.clone();
    let topic = match rest.remove("topic_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(topic)) if !topic.trim().is_empty() => Some(topic),
        Some(_) => return Err(ApiError::bad("topic_id must be a nonempty string")),
    };
    Ok((rest, topic))
}
