impl ResourceManager {
    /// Concludes a segment and advertises the next one if it is already built.
    /// If not, the proved sender waits in `outgoing` for the build to finish.
    fn handle_proof_into(&mut self, packet: &Packet, link: &Link, responses: &mut Vec<Packet>) {
        let Ok(proof) = ResourceProof::decode(packet.data.as_slice()) else {
            return;
        };
        let Some(sender) = self.outgoing.get_mut(&proof.resource_hash) else {
            return;
        };
        if !sender.handle_proof(&proof) {
            return;
        }
        let original_hash = sender.original_hash;
        if sender.segment_index < sender.total_segments {
            responses.extend(self.advertise_next_segment(original_hash, link.status()));
            return;
        }

        self.outgoing.remove(&proof.resource_hash);
        self.outgoing_segment_chains.remove(&original_hash);
        self.events.push(ResourceEvent {
            hash: original_hash,
            link_id: packet.destination,
            kind: ResourceEventKind::OutboundComplete,
        });
    }
}
