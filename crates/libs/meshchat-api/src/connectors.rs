//! HTTP surface for external connectors owned by the daemon.

use std::{future::Future, pin::Pin, sync::Arc};

use axum::{
    body::to_bytes,
    extract::{Path, Request, State},
    http::{uri::PathAndQuery, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::Value;

use super::{ApiError, AppState};

const MAX_CONNECTOR_REQUEST: usize = 8192;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorStatus {
    Starting,
    Available,
    Unavailable,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConnectorInfo {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub state: ConnectorStatus,
    pub capabilities: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contract_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

pub struct ConnectorRequest {
    pub method: Method,
    pub path: PathAndQuery,
    pub body: Option<Value>,
}

pub enum ConnectorRequestError {
    Unknown,
    Unavailable(String),
    InvalidReply(String),
}

pub type ConnectorReply = Result<(StatusCode, Value), ConnectorRequestError>;
pub type ConnectorReplyFuture<'a> = Pin<Box<dyn Future<Output = ConnectorReply> + Send + 'a>>;

/// The caller retains process ownership. HTTP only gets list and request access.
pub trait ConnectorAccess: Send + Sync {
    fn list(&self) -> Vec<ConnectorInfo>;
    fn request<'a>(&'a self, name: &'a str, request: ConnectorRequest) -> ConnectorReplyFuture<'a>;
}

pub(super) async fn list(State(state): State<Arc<AppState>>) -> Json<Vec<ConnectorInfo>> {
    Json(state.connectors.as_ref().map_or_else(Vec::new, |host| host.list()))
}

pub(super) async fn forward(
    State(state): State<Arc<AppState>>,
    Path((name, path)): Path<(String, String)>,
    request: Request,
) -> Result<Response, ApiError> {
    if !path.split('/').all(|part| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    }) {
        return Err(ApiError::bad("Invalid connector operation path"));
    }
    let Some(host) = &state.connectors else {
        return Err(ApiError(StatusCode::NOT_FOUND, format!("Unknown connector {name}")));
    };
    let method = request.method().clone();
    if !matches!(method, Method::GET | Method::POST) || path == "events" {
        return Err(ApiError(
            StatusCode::METHOD_NOT_ALLOWED,
            "Unsupported connector operation".into(),
        ));
    }
    let mut target = format!("/api/v1/{path}");
    if let Some(query) = request.uri().query() {
        target.push('?');
        target.push_str(query);
    }
    let path =
        target.parse::<PathAndQuery>().map_err(|_| ApiError::bad("Invalid connector URI"))?;
    let body = if method == Method::POST {
        let bytes = to_bytes(request.into_body(), MAX_CONNECTOR_REQUEST).await.map_err(|_| {
            ApiError(
                StatusCode::PAYLOAD_TOO_LARGE,
                "Connector request body exceeds 8192 bytes".into(),
            )
        })?;
        Some(if bytes.is_empty() {
            Value::Object(Default::default())
        } else {
            serde_json::from_slice(&bytes)
                .map_err(|_| ApiError::bad("Expected a JSON connector request"))?
        })
    } else {
        None
    };

    let response = host.request(&name, ConnectorRequest { method, path, body }).await;
    match response {
        Ok((status, body)) => Ok((status, Json(body)).into_response()),
        Err(ConnectorRequestError::Unknown) => {
            Err(ApiError(StatusCode::NOT_FOUND, format!("Unknown connector {name}")))
        }
        Err(ConnectorRequestError::Unavailable(reason)) => {
            Err(ApiError::unavailable(format!("Connector {name} is unavailable. {reason}")))
        }
        Err(ConnectorRequestError::InvalidReply(reason)) => Err(ApiError(
            StatusCode::BAD_GATEWAY,
            format!("Invalid reply from connector {name}. {reason}"),
        )),
    }
}
