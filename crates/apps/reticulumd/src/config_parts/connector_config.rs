use serde::Deserialize;

/// One command owned by the daemon. Connector processes are opt-in.
#[derive(Clone, Debug, Deserialize)]
pub struct ConnectorConfig {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub command: String,
}
