//! The configuration of a stock Reticulum 1.6.2 transport node.

use std::fmt::Write;
use std::path::Path;

use super::Options;
use crate::node::Limits;
use crate::Res;

/// Writes `config` for `rnsd --config`. The stamps section stays away: RNS
/// 1.6.2 enforces and generates stamps whatever it says.
pub fn configure(dir: &Path, listen: u16, connect: Option<u16>, options: &Options) -> Res<()> {
    std::fs::create_dir_all(dir)?;
    let mut shared = String::from("    enabled = yes\n    recursive_prs = yes\n");
    if options.limits == Limits::Open {
        shared.push_str(
            "    announce_cap = 100\n    bitrate = 1000000000\n    ic_pr_burst_freq = 1000000\n    \
             ic_pr_burst_freq_new = 1000000\n",
        );
    }
    if let Some(cost) = options.python_cost {
        writeln!(shared, "    destination_cost = {cost}")?;
    }
    let mut text = format!(
        "[reticulum]\n  enable_transport = yes\n  share_instance = no\n  \
         panic_on_interface_error = yes\n\n[logging]\n  loglevel = 7\n\n[interfaces]\n  \
         [[listen]]\n    type = TCPServerInterface\n    listen_ip = 127.0.0.1\n    \
         listen_port = {listen}\n{shared}"
    );
    if let Some(port) = connect {
        write!(
            text,
            "  [[uplink]]\n    type = TCPClientInterface\n    target_host = 127.0.0.1\n    \
             target_port = {port}\n{shared}"
        )?;
    }
    Ok(std::fs::write(dir.join("config"), text)?)
}
