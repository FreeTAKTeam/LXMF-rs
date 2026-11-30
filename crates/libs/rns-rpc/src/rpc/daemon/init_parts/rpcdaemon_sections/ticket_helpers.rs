impl RpcDaemon {
    pub fn ensure_ticket(
        &self,
        destination: &str,
        ttl_secs: Option<u64>,
    ) -> Result<TicketRecord, std::io::Error> {
        self.issue_ticket(destination, ttl_secs)
    }

    pub fn generate_ticket(
        &self,
        destination: &str,
        ttl_secs: Option<u64>,
    ) -> Result<Option<TicketRecord>, std::io::Error> {
        if self.ticket_interval_active(destination) {
            return Ok(None);
        }
        self.issue_ticket(destination, ttl_secs).map(Some)
    }

    /// Saves the aspect `destination` was announced under (MeshChat's `announces.aspect`).
    pub fn record_announce_aspect(
        &self,
        destination: &str,
        aspect: &str,
        at: i64,
    ) -> Result<(), std::io::Error> {
        self.store.remember_announce_aspect(destination, aspect, at).map_err(std::io::Error::other)
    }

    pub fn announce_aspects(
        &self,
    ) -> Result<std::collections::HashMap<String, String>, std::io::Error> {
        self.store.announce_aspects().map_err(std::io::Error::other)
    }
}
