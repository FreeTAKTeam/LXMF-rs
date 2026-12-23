//! The `[stamps]` section: network stamp generation and inbound enforcement
//! for announces, path requests and Link requests (#827, #821).
//!
//! Key names follow RNS 1.6.2 `Reticulum.py`. Two things differ on purpose:
//!
//! - Generation (`stamp_*`) and inbound enforcement (`enforce_stamps`) are
//!   separate settings that can each be turned off. Upstream only turns
//!   options on, so a 1.6.2 node always generates and always enforces.
//! - Inbound enforcement is off unless `enforce_stamps = true`, so Fabric
//!   keeps accepting older Fabric releases, RNS 1.6.1 and earlier, and the
//!   Rust tools and embedded nodes that do not stamp yet. Generation is on,
//!   so enforcing RNS 1.6.2 peers accept this node.
//!
//! Upstream keys Fabric does not implement are accepted and reported in
//! [`StampPolicyConfig::ignored`], so one config can serve both stacks.
//! Any other key is an error, since a misspelt `enforce_stamps` would
//! otherwise leave a node open without a word.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use rns_core::stamp::{AnnounceStampPolicy, PathRequestStampPolicy, StampCost};
use rns_transport::destination_stamp::AnnounceStampEmission;
use rns_transport::transport::{LinkRequestStampSettings, TransportConfig};
use serde::Deserialize;

/// `Transport.LINK_STAMP_TIMEOUT`.
const DEFAULT_LR_STAMP_TIMEOUT: Duration = Duration::from_secs(15);
/// Upstream floor for `lr_stamp_timeout` (20 ms).
const MIN_LR_STAMP_TIMEOUT_SECS: f64 = 0.020;

/// Upstream `[stamps]` keys this build accepts but does not apply.
pub const IGNORED_STAMP_KEYS: [&str; 4] =
    ["lr_cost", "pr_stamp_timeout", "max_workers", "worker_niceness"];

/// Effective network stamp policy of one `reticulumd` process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StampPolicyConfig {
    /// Drop announces and path requests without a valid stamp, and refuse
    /// Link requests whose key misses the destination's Link cost
    /// (`STAMPS_ENFORCED` and `LR_STAMPS_ENFORCED`). Default `false`.
    pub enforce_stamps: bool,
    /// Stamp own announces (`STAMP_DESTINATIONS`). Default `true`.
    pub stamp_destinations: bool,
    /// Stamp own path requests (`STAMP_PRS`). Default `true`.
    pub stamp_prs: bool,
    /// Stamp own Link requests to destinations that announced a Link cost
    /// (`STAMP_LRS`). Default `true`.
    pub stamp_lrs: bool,
    /// Also stamp Link requests to destinations that announced none, to
    /// 12.5 (`ALWAYS_STAMP_LRS`). Needs `stamp_lrs`. Default `true`.
    pub always_stamp_lrs: bool,
    /// Value an inbound announce stamp must reach (`destination_cost`, 23.5).
    pub destination_cost: StampCost,
    /// Value own announce stamps are mined to (`destination_value`, 25.0).
    pub destination_value: StampCost,
    /// Value an inbound path request stamp must reach (`pr_cost`, 15.8).
    pub pr_cost: StampCost,
    /// Value own path request stamps are mined to (`pr_value`, 15.8).
    pub pr_value: StampCost,
    /// How long a Link request key search may run (`lr_stamp_timeout`, 15 s).
    pub lr_stamp_timeout: Duration,
    /// Upstream keys present in the file that this build does not apply.
    pub ignored: Vec<&'static str>,
}

impl Default for StampPolicyConfig {
    fn default() -> Self {
        Self {
            enforce_stamps: false,
            stamp_destinations: true,
            stamp_prs: true,
            stamp_lrs: true,
            always_stamp_lrs: true,
            destination_cost: StampCost::DESTINATION_COST,
            destination_value: StampCost::DESTINATION_VALUE,
            pr_cost: StampCost::PATH_REQUEST_COST,
            pr_value: StampCost::PATH_REQUEST_VALUE,
            lr_stamp_timeout: DEFAULT_LR_STAMP_TIMEOUT,
            ignored: Vec::new(),
        }
    }
}

/// `[stamps]` as written. Costs are floats, as upstream reads them.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StampsConfigRaw {
    enforce_stamps: Option<bool>,
    stamp_destinations: Option<bool>,
    stamp_prs: Option<bool>,
    stamp_lrs: Option<bool>,
    always_stamp_lrs: Option<bool>,
    destination_cost: Option<f64>,
    destination_value: Option<f64>,
    pr_cost: Option<f64>,
    pr_value: Option<f64>,
    lr_stamp_timeout: Option<f64>,
    lr_cost: Option<toml::Value>,
    pr_stamp_timeout: Option<toml::Value>,
    max_workers: Option<toml::Value>,
    worker_niceness: Option<toml::Value>,
}

impl StampsConfigRaw {
    /// Resolves the section against the defaults, clamping costs to
    /// `0..=100` as upstream does and refusing values that are not finite.
    pub(crate) fn resolve(&self) -> Result<StampPolicyConfig, String> {
        let defaults = StampPolicyConfig::default();
        let cost = |key: &str, value: Option<f64>, default: StampCost| match value {
            None => Ok(default),
            Some(value) => StampCost::from_cost(value)
                .map_err(|_| format!("[stamps] {key} must be a finite number, got {value}")),
        };
        const MAX_LR_STAMP_TIMEOUT_SECS: f64 = 86_400.0;
        let lr_stamp_timeout = match self.lr_stamp_timeout {
            None => defaults.lr_stamp_timeout,
            Some(secs) if secs.is_finite() && secs <= MAX_LR_STAMP_TIMEOUT_SECS => {
                Duration::try_from_secs_f64(secs.max(MIN_LR_STAMP_TIMEOUT_SECS)).map_err(|_| {
                    format!("[stamps] lr_stamp_timeout is out of range, got {secs}")
                })?
            }
            Some(secs) => {
                return Err(format!(
                    "[stamps] lr_stamp_timeout must be a finite number <= {MAX_LR_STAMP_TIMEOUT_SECS}, got {secs}"
                ))
            }
        };
        let present = [
            self.lr_cost.is_some(),
            self.pr_stamp_timeout.is_some(),
            self.max_workers.is_some(),
            self.worker_niceness.is_some(),
        ];
        let ignored = IGNORED_STAMP_KEYS
            .iter()
            .zip(present)
            .filter_map(|(key, present)| present.then_some(*key))
            .collect();
        Ok(StampPolicyConfig {
            enforce_stamps: self.enforce_stamps.unwrap_or(defaults.enforce_stamps),
            stamp_destinations: self.stamp_destinations.unwrap_or(defaults.stamp_destinations),
            stamp_prs: self.stamp_prs.unwrap_or(defaults.stamp_prs),
            stamp_lrs: self.stamp_lrs.unwrap_or(defaults.stamp_lrs),
            always_stamp_lrs: self.always_stamp_lrs.unwrap_or(defaults.always_stamp_lrs),
            destination_cost: cost(
                "destination_cost",
                self.destination_cost,
                defaults.destination_cost,
            )?,
            destination_value: cost(
                "destination_value",
                self.destination_value,
                defaults.destination_value,
            )?,
            pr_cost: cost("pr_cost", self.pr_cost, defaults.pr_cost)?,
            pr_value: cost("pr_value", self.pr_value, defaults.pr_value)?,
            lr_stamp_timeout,
            ignored,
        })
    }
}

impl StampPolicyConfig {
    /// Parses only the `[stamps]` section of a daemon config.
    pub fn from_toml(input: &str) -> Result<Self, toml::de::Error> {
        #[derive(Deserialize)]
        struct Document {
            #[serde(default)]
            stamps: Option<StampsConfigRaw>,
        }
        let document: Document = toml::from_str(input)?;
        document
            .stamps
            .unwrap_or_default()
            .resolve()
            .map_err(<toml::de::Error as serde::de::Error>::custom)
    }

    /// Whether Link requests are stamped even without an announced cost.
    pub fn always_stamps_link_requests(&self) -> bool {
        self.stamp_lrs && self.always_stamp_lrs
    }

    /// Applies generation and enforcement to a transport about to start.
    /// Mined announce stamps are kept under `stamp_store`
    /// (`<storage>/stamps`, as upstream), so a restart reuses them.
    pub fn apply_to_transport(&self, config: &mut TransportConfig, stamp_store: Option<PathBuf>) {
        config.set_announce_stamp_policy(AnnounceStampPolicy {
            required: self.destination_cost,
            enforced: self.enforce_stamps,
        });
        config.set_path_request_stamp_policy(PathRequestStampPolicy {
            required: self.pr_cost,
            enforced: self.enforce_stamps,
        });
        let emission = self.stamp_destinations.then(|| AnnounceStampEmission {
            value: self.destination_value,
            ..AnnounceStampEmission::default()
        });
        config.set_announce_stamp_emission(emission);
        config.set_destination_stamp_store_path(stamp_store);
        config.set_path_request_stamp_emission(self.stamp_prs.then_some(self.pr_value));
        config.set_link_request_stamps(LinkRequestStampSettings {
            stamp_requests: self.stamp_lrs,
            always: self.always_stamps_link_requests(),
            enforced: self.enforce_stamps,
            timeout: self.lr_stamp_timeout,
        });
    }
}

/// One line for the startup log and status output, for example
/// `inbound enforcement off (announce 23.5, path request 15.8, link request
/// destination cost); outbound announces 25.0, path requests 15.8, link
/// requests always (12.5 without an announced cost) (15 s key search)`.
impl fmt::Display for StampPolicyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let on_off = |on: bool| if on { "on" } else { "off" };
        write!(
            f,
            "inbound enforcement {} (announce {}, path request {}, link request destination cost); ",
            on_off(self.enforce_stamps),
            cost_text(self.destination_cost),
            cost_text(self.pr_cost),
        )?;
        let announces = if self.stamp_destinations {
            cost_text(self.destination_value)
        } else {
            "unstamped".to_string()
        };
        let path_requests =
            if self.stamp_prs { cost_text(self.pr_value) } else { "unstamped".to_string() };
        let link_requests = match (self.stamp_lrs, self.always_stamps_link_requests()) {
            (false, _) => "unstamped".to_string(),
            (true, false) => "to announced costs only".to_string(),
            (true, true) => format!(
                "always ({} without an announced cost)",
                cost_text(StampCost::LINK_REQUEST_COST)
            ),
        };
        write!(
            f,
            "outbound announces {announces}, path requests {path_requests}, link requests \
             {link_requests} ({} s key search)",
            self.lr_stamp_timeout.as_secs_f64()
        )
    }
}

fn cost_text(cost: StampCost) -> String {
    let text = format!("{:.2}", cost.as_f64());
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.contains('.') {
        trimmed.to_string()
    } else {
        format!("{trimmed}.0")
    }
}

#[cfg(test)]
#[path = "stamp_policy_tests.rs"]
mod tests;
