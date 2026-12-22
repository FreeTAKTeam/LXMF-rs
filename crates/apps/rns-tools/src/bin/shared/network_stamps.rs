//! Network stamps for the Rust tools (#821), as RNS 1.6.2 tools send them by
//! default: own announces stamped to 25.0, path requests to 15.8 and every
//! Link request to the destination's announced Link cost, else 12.5. Without
//! them a stamp-enforcing RNS 1.6.2 peer drops the tool's traffic.
//!
//! Python keeps mined announce stamps under `<storage>/stamps`, so a
//! destination mines once and every later start is warm. The tools have no
//! Reticulum storage directory; they keep the stamps beside the identity
//! file that makes the destination stable (`<identity dir>/stamps`), or in
//! `--stamp-store` when given. A tool started without either mines in
//! memory for that run: a random identity is a new destination every run, so
//! a stored stamp would never be used again.
//!
//! `--no-stamps` sends everything unstamped, as RNS before 1.6 did. Peers
//! that enforce stamps (RNS 1.6.2 by default) then drop the tool's traffic,
//! but a peer on an older release loses nothing and the tool skips the
//! 25.0 search, which takes seconds of every core it may use.

use rns_transport::transport::TransportConfig;
use std::path::{Path, PathBuf};

/// The stamp options every stamping tool takes.
#[derive(Debug, Clone, Default, clap::Args)]
pub(crate) struct StampArgs {
    /// Send announces, path requests and Link requests unstamped; peers
    /// that enforce stamps (RNS 1.6.2 by default) drop them
    #[arg(long)]
    pub(crate) no_stamps: bool,
    /// Keep mined announce stamps in this directory (default: `stamps`
    /// beside --identity; none with --identity-seed or a random identity)
    #[arg(long, value_name = "DIRECTORY", conflicts_with = "no_stamps")]
    pub(crate) stamp_store: Option<PathBuf>,
}

/// Turns on network stamping for a tool unless `--no-stamps` was given.
pub(crate) fn apply(config: &mut TransportConfig, args: &StampArgs, identity_file: Option<&Path>) {
    if !args.no_stamps {
        enable(config, stamp_store(args.stamp_store.as_deref(), identity_file));
    }
}

/// Where mined announce stamps are kept: `explicit` when given, else a
/// `stamps` directory beside the identity file, else nowhere.
pub(crate) fn stamp_store(
    explicit: Option<&Path>,
    identity_file: Option<&Path>,
) -> Option<PathBuf> {
    explicit.map(Path::to_path_buf).or_else(|| {
        identity_file.map(|file| {
            file.parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .join("stamps")
        })
    })
}

/// Turns on announce, path request and Link request stamping with mined
/// stamps kept in `store`.
fn enable(config: &mut TransportConfig, store: Option<PathBuf>) {
    config.enable_network_stamp_emission(store);
}

#[cfg(test)]
mod tests {
    use super::stamp_store;
    use std::path::{Path, PathBuf};

    #[test]
    fn stamps_live_beside_the_identity_file_unless_a_store_is_given() {
        assert_eq!(
            stamp_store(None, Some(Path::new("/var/lib/rncp/identity"))),
            Some(PathBuf::from("/var/lib/rncp/stamps"))
        );
        assert_eq!(stamp_store(None, Some(Path::new("identity"))), Some(PathBuf::from("./stamps")));
        assert_eq!(
            stamp_store(Some(Path::new("/srv/stamps")), Some(Path::new("/var/lib/rncp/identity"))),
            Some(PathBuf::from("/srv/stamps"))
        );
        assert_eq!(stamp_store(None, None), None);
    }
}
