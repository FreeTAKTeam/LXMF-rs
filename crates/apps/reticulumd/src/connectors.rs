//! Daemon-owned processes for optional external network connectors.

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

use meshchat_api::connectors::{
    ConnectorAccess, ConnectorInfo, ConnectorReplyFuture, ConnectorRequest, ConnectorRequestError,
    ConnectorStatus,
};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::config::ConnectorConfig;

#[cfg(unix)]
mod unix;

#[cfg(all(test, unix))]
mod tests;

#[cfg(unix)]
const CONTRACT_VERSION: u32 = 1;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct ConnectorDescription {
    pub contract_version: u32,
    #[serde(rename = "type")]
    pub kind: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnectorState {
    Starting,
    Available {
        description: ConnectorDescription,
        #[serde(skip)]
        socket: PathBuf,
    },
    Unavailable {
        reason: String,
    },
}

/// Owns the children and their shutdown signal. Dropping the owner also requests shutdown.
pub struct ConnectorHost {
    stop: watch::Sender<bool>,
    entries: BTreeMap<String, ConnectorEntry>,
    #[cfg(unix)]
    workers: Vec<tokio::task::JoinHandle<()>>,
}

impl ConnectorHost {
    pub fn start(configs: &[ConnectorConfig]) -> Self {
        let (stop, _) = watch::channel(false);
        let mut host = Self {
            stop,
            entries: BTreeMap::new(),
            #[cfg(unix)]
            workers: Vec::new(),
        };
        let mut names = HashMap::new();
        for config in configs.iter().filter(|entry| entry.enabled) {
            *names.entry(config.name.as_str()).or_insert(0_usize) += 1;
        }
        for config in configs.iter().filter(|entry| entry.enabled) {
            if host.entries.contains_key(&config.name) {
                continue;
            }
            let problem = if config.name.is_empty()
                || !config
                    .name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            {
                Some("Connector name must contain only letters, digits, hyphens or underscores.")
            } else if names[config.name.as_str()] > 1 {
                Some("Multiple enabled connectors have this name.")
            } else if config.kind.trim().is_empty() {
                Some("Connector type is required.")
            } else if !cfg!(unix) {
                Some("External connectors require Unix sockets.")
            } else {
                None
            };
            let (state, receiver) = watch::channel(ConnectorState::Starting);
            host.entries.insert(
                config.name.clone(),
                ConnectorEntry { kind: config.kind.clone(), status: receiver },
            );
            if let Some(problem) = problem {
                unavailable(&state, config, problem);
                continue;
            }
            #[cfg(unix)]
            host.workers.push(tokio::spawn(unix::supervise(
                config.clone(),
                state,
                host.stop.subscribe(),
            )));
        }
        host
    }

    pub fn state(&self, name: &str) -> Option<ConnectorState> {
        self.entries.get(name).map(|entry| entry.status.borrow().clone())
    }

    pub fn access(&self) -> impl ConnectorAccess + 'static {
        ConnectorClient { entries: self.entries.clone(), stop: self.stop.subscribe() }
    }

    pub async fn shutdown(mut self) {
        self.stop.send_replace(true);
        #[cfg(unix)]
        for worker in self.workers.drain(..) {
            if let Err(error) = worker.await {
                log::error!("[connector] supervisor failed during shutdown: {error}");
            }
        }
        #[cfg(not(unix))]
        let _ = &mut self;
    }
}

impl Drop for ConnectorHost {
    fn drop(&mut self) {
        self.stop.send_replace(true);
    }
}

#[derive(Clone)]
struct ConnectorEntry {
    kind: String,
    status: watch::Receiver<ConnectorState>,
}

struct ConnectorClient {
    entries: BTreeMap<String, ConnectorEntry>,
    stop: watch::Receiver<bool>,
}

impl ConnectorAccess for ConnectorClient {
    fn list(&self) -> Vec<ConnectorInfo> {
        if *self.stop.borrow() {
            return Vec::new();
        }
        self.entries
            .iter()
            .map(|(name, entry)| {
                let (state, capabilities, contract_version, reason) = match &*entry.status.borrow()
                {
                    ConnectorState::Starting => (ConnectorStatus::Starting, Vec::new(), None, None),
                    ConnectorState::Unavailable { reason } => {
                        (ConnectorStatus::Unavailable, Vec::new(), None, Some(reason.clone()))
                    }
                    ConnectorState::Available { description, .. } => (
                        ConnectorStatus::Available,
                        description.capabilities.clone(),
                        Some(description.contract_version),
                        None,
                    ),
                };
                ConnectorInfo {
                    name: name.clone(),
                    kind: entry.kind.clone(),
                    state,
                    capabilities,
                    contract_version,
                    reason,
                }
            })
            .collect()
    }

    fn request<'a>(&'a self, name: &'a str, request: ConnectorRequest) -> ConnectorReplyFuture<'a> {
        Box::pin(async move {
            let Some(entry) = self.entries.get(name) else {
                return Err(ConnectorRequestError::Unknown);
            };
            let mut stop = self.stop.clone();
            if *stop.borrow() {
                return Err(ConnectorRequestError::Unavailable("Daemon is stopping.".to_owned()));
            }
            let state = entry.status.borrow().clone();
            match state {
                ConnectorState::Starting => {
                    Err(ConnectorRequestError::Unavailable("Connector is starting.".to_owned()))
                }
                ConnectorState::Unavailable { reason } => {
                    Err(ConnectorRequestError::Unavailable(reason))
                }
                ConnectorState::Available { socket, .. } => {
                    #[cfg(unix)]
                    {
                        tokio::select! {
                            biased;
                            _ = stop.changed() => Err(ConnectorRequestError::Unavailable("Daemon is stopping.".to_owned())),
                            reply = unix::forward(&socket, request) => reply,
                        }
                    }
                    #[cfg(not(unix))]
                    {
                        let _ = (&mut stop, socket, request);
                        Err(ConnectorRequestError::Unavailable(
                            "External connectors require Unix sockets.".to_owned(),
                        ))
                    }
                }
            }
        })
    }
}

fn unavailable(
    state: &watch::Sender<ConnectorState>,
    config: &ConnectorConfig,
    reason: impl std::fmt::Display,
) {
    log::warn!("[connector] {} ({}) is unavailable: {reason}", config.name, config.kind);
    state.send_replace(ConnectorState::Unavailable { reason: reason.to_string() });
}
