use crate::{ApiError, AppState};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc};

/// Our profile icon as LXMF field 4, `[name, fg rgb, bg rgb]`, sent like MeshChat does.
pub(crate) fn own_icon_field(config: &serde_json::Map<String, Value>) -> Option<Value> {
    let name = config.get("lxmf_user_icon_name")?.as_str().filter(|name| !name.is_empty())?;
    let rgb = |key: &str| {
        let hex = config.get(key)?.as_str()?.strip_prefix('#')?;
        hex::decode(hex).ok().filter(|bytes| bytes.len() == 3)
    };
    Some(json!([
        name,
        rgb("lxmf_user_icon_foreground_colour")?,
        rgb("lxmf_user_icon_background_colour")?
    ]))
}

/// The aspect each destination was announced under, keyed by destination hash.
pub(crate) async fn announce_aspects(
    state: &AppState,
) -> Result<HashMap<String, String>, ApiError> {
    let daemon = Arc::clone(&state.daemon);
    tokio::task::spawn_blocking(move || daemon.announce_aspects())
        .await
        .map_err(|error| ApiError::unavailable(error.to_string()))?
        .map_err(|error| ApiError::unavailable(error.to_string()))
}

/// Peer icons the daemon saved from inbound field 4, keyed by destination hash.
pub(crate) async fn peer_icons(
    state: &AppState,
) -> Result<HashMap<String, rns_rpc::UserIcon>, ApiError> {
    let daemon = Arc::clone(&state.daemon);
    tokio::task::spawn_blocking(move || daemon.lxmf_user_icons())
        .await
        .map_err(|error| ApiError::unavailable(error.to_string()))?
        .map_err(|error| ApiError::unavailable(error.to_string()))
}
