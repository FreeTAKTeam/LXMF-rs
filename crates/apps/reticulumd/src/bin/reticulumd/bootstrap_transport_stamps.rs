//! Applies the `[stamps]` section to the daemon transport and reports the
//! effective policy at startup, so an operator can confirm what a restart
//! picked up (#827).

use reticulum_daemon::config::{DaemonConfig, StampPolicyConfig};
use rns_transport::transport::TransportConfig;
use std::path::Path;

/// Who applies this policy to traffic from the network: this process always
/// owns its transport, and with `share_instance` on, local programs attached
/// to it send and receive through that same transport.
pub(super) fn shared_instance_role(daemon_config: Option<&DaemonConfig>) -> &'static str {
    let shared = daemon_config.is_some_and(|config| {
        config.interfaces.iter().any(|iface| iface.synthetic_shared_instance && iface.enabled())
    });
    if shared {
        "shared instance owner: applies to every attached local program"
    } else {
        "standalone transport: applies to this daemon only"
    }
}

/// Sets generation and enforcement from `[stamps]` (defaults without a
/// config file) and logs the effective settings. Mined announce stamps are
/// kept under `<storage>/stamps`, as upstream keeps them.
pub(super) fn apply_stamp_policy(
    config: &mut TransportConfig,
    daemon_config: Option<&DaemonConfig>,
    reticulum_storage_path: &Path,
) -> StampPolicyConfig {
    let policy = daemon_config.map(|config| config.stamps.clone()).unwrap_or_default();
    policy.apply_to_transport(config, Some(reticulum_storage_path.join("stamps")));
    log::info!(
        "{}",
        super::pretty_daemon_line(&format!(
            "network stamps: {policy}; {}",
            shared_instance_role(daemon_config)
        ))
    );
    if !policy.ignored.is_empty() {
        log::warn!(
            "{}",
            super::pretty_warn_line(&format!(
                "[stamps] {} not supported by this build and ignored",
                policy.ignored.join(", ")
            ))
        );
    }
    policy
}
