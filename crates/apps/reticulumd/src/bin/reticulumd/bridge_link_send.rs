use super::*;
use rns_transport::destination::ProofStrategy;

impl DeliveryTask {
    pub(super) async fn identify_link_for_backchannel(
        &self,
        link: &Arc<tokio::sync::Mutex<Link>>,
    ) -> Result<(), std::io::Error> {
        // The peer may answer over this Link from now on, and expects the
        // delivery proofs it would get from our delivery destination, as
        // `LXMRouter` arranges when it identifies on a direct Link.
        let link_id = {
            let mut link = link.lock().await;
            link.set_proof_strategy(ProofStrategy::All);
            *link.id()
        };
        let identify_payload =
            remote_control_link::build_link_identify_payload(&self.signer, &link_id);
        remote_control_link::send_link_context_packet(
            self.transport.as_ref(),
            link,
            PacketContext::LinkIdentify,
            identify_payload.as_slice(),
        )
        .await?;
        log_delivery_trace(
            &self.message_id,
            &self.destination_hex,
            "link",
            &format!("identified local delivery destination on link={link_id}"),
        );
        Ok(())
    }
}
