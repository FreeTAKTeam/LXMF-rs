use std::sync::Arc;

use rand_core::OsRng;
use rdo_core::lookup;
use rns_transport::destination::SingleInputDestination;
use tokio::sync::Mutex;

use super::{lock, ShareNode, SharedPackage};
use crate::error::{Result, RppError};

pub(super) type Endpoint = Arc<Mutex<SingleInputDestination>>;

impl ShareNode {
    /// Advertise the registered inbox after interfaces come up. Relays need
    /// a route to this destination independently of LXMF delivery.
    pub async fn announce_inbox(&self) -> Result<()> {
        self.announce_endpoint(&self.inbox, None).await
    }

    /// Refresh a served package route without replacing the destination,
    /// regenerating the publication or changing any reader grants.
    pub async fn announce_package(&self, shared: &SharedPackage) -> Result<()> {
        let address = self.package_destination(shared);
        let endpoint = lock(&self.packages).get(&address).cloned().ok_or(RppError::NotFound)?;
        let data = lookup::announce_app_data(&shared.package_token);
        self.announce_endpoint(&endpoint, Some(&data)).await
    }

    async fn announce_endpoint(&self, endpoint: &Endpoint, data: Option<&[u8]>) -> Result<()> {
        let packet = endpoint
            .lock()
            .await
            .announce(OsRng, data)
            .map_err(|err| RppError::Transport(format!("announce: {err:?}")))?;
        let destination = packet.destination;
        let trace = self.transport.send_packet_with_trace(packet).await;
        log::info!(
            "rpp: announce {destination} {:?} sent={}",
            trace.outcome,
            trace.dispatch.sent_ifaces
        );
        Ok(())
    }
}
