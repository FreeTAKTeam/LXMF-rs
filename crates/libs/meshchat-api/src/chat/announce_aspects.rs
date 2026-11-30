use crate::{ApiError, AppState};
use std::{collections::HashMap, sync::Arc};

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
