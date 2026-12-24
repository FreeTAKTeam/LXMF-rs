#[derive(Debug)]
pub struct ResourceManager {
    pending_outgoing: HashMap<Hash, ResourceSender>,
    outgoing: HashMap<Hash, ResourceSender>,
    outgoing_segment_chains: HashMap<Hash, SegmentChain>,
    segment_builds_wanted: std::sync::Arc<tokio::sync::Notify>,
    incoming: HashMap<Hash, ResourceReceiver>,
    incoming_segments: HashMap<Hash, InboundSegmentAssembly>,
    events: Vec<ResourceEvent>,
    outbound_completions: HashMap<Hash, tokio::sync::watch::Sender<Option<ResourceOutcome>>>,
    retry_interval: Duration,
    retry_limit: u8,
    link_stats: HashMap<AddressHash, LinkStats>,
    link_admission: HashMap<AddressHash, LinkResourceAdmission>,
    link_sinks: HashMap<AddressHash, inbound_sink::LinkSink>,
}

impl ResourceManager {
    pub fn drain_events(&mut self) -> Vec<ResourceEvent> {
        let events = std::mem::take(&mut self.events);
        self.publish_outbound_completions(&events);
        events
    }

    pub(crate) fn pending_event_link_id(&self) -> Option<AddressHash> {
        self.events.first().map(|event| event.link_id)
    }

    /// Keep events manager-owned until the native Link owner is locked. Draining,
    /// applying native outcomes and legacy publication must not yield.
    pub(crate) fn drain_link_events(&mut self, link_id: AddressHash) -> Vec<ResourceEvent> {
        let (selected, remaining): (Vec<_>, Vec<_>) = std::mem::take(&mut self.events)
            .into_iter()
            .partition(|event| event.link_id == link_id);
        self.events = remaining;
        self.publish_outbound_completions(&selected);
        selected
    }

    #[cfg(test)]
    pub(crate) fn has_no_outbound_state(&self) -> bool {
        self.pending_outgoing.is_empty() && self.outgoing.is_empty()
    }

    pub fn handle_packet(&mut self, packet: &Packet, link: &mut Link) -> Vec<Packet> {
        let mut responses = Vec::new();
        self.handle_packet_into(packet, link, &mut responses);
        responses
    }

    pub fn handle_packet_into(
        &mut self,
        packet: &Packet,
        link: &mut Link,
        responses: &mut Vec<Packet>,
    ) {
        self.handle_packet_into_with_mtu(packet, link, responses, DEFAULT_RESOURCE_INTERFACE_MTU);
    }

    pub fn handle_packet_into_with_mtu(
        &mut self,
        packet: &Packet,
        link: &mut Link,
        responses: &mut Vec<Packet>,
        interface_mtu: usize,
    ) {
        self.process_packet_into(packet, link, responses, interface_mtu);
        while let Some(build) = self.take_overdue_segment_build() {
            responses.extend(self.finish_segment_build(build.run(), link.status()));
        }
    }

    /// [`Self::handle_packet_into_with_mtu`] without building segments: the
    /// caller runs what [`Self::take_segment_builds`] hands out, off its locks.
    pub(crate) fn process_packet_into(
        &mut self,
        packet: &Packet,
        link: &mut Link,
        responses: &mut Vec<Packet>,
        interface_mtu: usize,
    ) {
        responses.clear();
        match packet.context {
            PacketContext::ResourceAdvrtisement => {
                self.handle_advertisement_into(packet, link, responses, interface_mtu)
            }
            PacketContext::ResourceRequest => self.handle_request_into(packet, link, responses),
            PacketContext::ResourceHashUpdate => {
                self.handle_hash_update_into(packet, link, responses)
            }
            PacketContext::Resource => self.handle_resource_part_into(packet, link, responses),
            PacketContext::ResourceProof => self.handle_proof_into(packet, link, responses),
            PacketContext::ResourceInitiatorCancel | PacketContext::ResourceReceiverCancel => {
                self.cancel_into(packet, responses)
            }
            _ => {}
        }
    }

    fn handle_request_into(
        &mut self,
        packet: &Packet,
        link: &mut Link,
        responses: &mut Vec<Packet>,
    ) {
        let Ok(request) = ResourceRequest::decode(packet.data.as_slice()) else {
            log::debug!("[resource-diag] request_decode_failed link={}", link.id());
            return;
        };
        log::debug!(
            "[resource-diag] request_received link={} hash={} requested={} exhausted={} sender_present={}",
            link.id(),
            request.resource_hash,
            request.requested_hashes.len(),
            request.hashmap_exhausted,
            self.outgoing.contains_key(&request.resource_hash)
        );
        if let Some(sender) = self
            .outgoing
            .get_mut(&request.resource_hash)
            .filter(|sender| sender.status != ResourceStatus::Complete)
        {
            sender.handle_request_into(&request, link, responses);
            log::debug!(
                "[resource-diag] request_responses link={} hash={} responses={}",
                link.id(),
                request.resource_hash,
                responses.len()
            );
        }
    }

    fn handle_hash_update_into(
        &mut self,
        packet: &Packet,
        link: &mut Link,
        responses: &mut Vec<Packet>,
    ) {
        let Ok(update) = ResourceHashUpdate::decode(packet.data.as_slice()) else {
            return;
        };
        if let Some(receiver) = self.incoming.get_mut(&update.resource_hash) {
            receiver.handle_hash_update(&update);
            let update_now = Instant::now();
            let stats =
                self.link_stats.get(&receiver.link_id).copied().unwrap_or_else(LinkStats::new);
            let request = receiver.build_request(
                update_now,
                stats.rtt,
                stats.arrival_interval,
                RequestTrigger::Immediate,
            );
            match build_link_packet(
                link,
                PacketType::Data,
                PacketContext::ResourceRequest,
                &request.encode(),
            ) {
                Ok(packet) => {
                    receiver.mark_active_request();
                    // This request is a send like any other, so it has to
                    // refresh the timestamp the exhaustion gate measures
                    // against. A hashmap update can arrive and still leave the
                    // next fragments unmapped — small hashmap segments, or a
                    // window that has grown past one segment — in which case
                    // this dispatches *another* hashmap request. Leaving
                    // `last_request` pointing at the previous one makes the
                    // wait look already expired, so the very next part to
                    // arrive emits a duplicate, which walks a reference
                    // sender's serving window forward: exactly the stall this
                    // gate exists to prevent.
                    responses.push(packet)
                }
                Err(_) => {
                    log::warn!("failed to build request packet");
                }
            };
        }
    }

    fn handle_resource_part_into(
        &mut self,
        packet: &Packet,
        link: &mut Link,
        responses: &mut Vec<Packet>,
    ) {
        let mut completed: Option<Hash> = None;
        let mut proof_packet: Option<Packet> = None;
        let mut request_packet: Option<Packet> = None;
        let mut payload: Option<ResourcePayload> = None;
        let mut failed: Option<(Hash, Hash, AddressHash, ResourceProgress, &'static str)> = None;
        for (hash, receiver) in self.incoming.iter_mut() {
            let before_received = receiver.received;
            match receiver.handle_part(packet.data.as_slice(), link) {
                PartOutcome::NoMatch => continue,
                PartOutcome::Failed(reason) => {
                    failed = Some((
                        *hash,
                        receiver.original_hash,
                        receiver.link_id,
                        receiver.progress(),
                        reason,
                    ));
                    break;
                }
                PartOutcome::Complete(packet, data_payload) => {
                    log::debug!(
                        "[resource-diag] complete hash={} len={} metadata={}",
                        hash,
                        data_payload.data.len(),
                        data_payload.metadata.as_ref().map(|data| data.len()).unwrap_or(0)
                    );
                    completed = Some(*hash);
                    proof_packet = Some(packet);
                    payload = Some(data_payload);
                    break;
                }
                PartOutcome::Incomplete => {
                    let now = Instant::now();
                    let stats =
                        self.link_stats.entry(receiver.link_id).or_insert_with(LinkStats::new);

                    // Collect RTT sample measured during handle_part (if any).
                    if let Some(rtt) = receiver.last_rtt_sample.take() {
                        stats.update_rtt(rtt);
                    }

                    if receiver.received > before_received {
                        stats.record_arrival(now);
                        log::debug!(
                            "[resource-diag] progress hash={} received={}/{} bytes={}/{}",
                            hash,
                            receiver.received,
                            receiver.parts.len(),
                            receiver.received_bytes,
                            receiver.total_bytes
                        );
                        self.events.push(ResourceEvent {
                            hash: *hash,
                            link_id: receiver.link_id,
                            kind: ResourceEventKind::Progress(receiver.progress()),
                        });
                    }

                    // Only ask again once the round has drained — the
                    // reference's `elif self.outstanding_parts == 0:` on the
                    // receive path (`RNS/Resource.py`). Rebuilding on every
                    // arriving part sends one request per fragment, since
                    // there is only ever the one slot just vacated to fill.
                    //
                    // `build_request` still runs, because it also owns the
                    // idle-timeout check and the hashmap-exhaustion signal,
                    // and both must keep working while a round is in flight.
                    // It simply finds no room in the window and returns
                    // nothing to send.
                    let (rtt, arrival_interval) = (stats.rtt, stats.arrival_interval);
                    let request = receiver.build_request(
                        now,
                        rtt,
                        arrival_interval,
                        RequestTrigger::PartReceived,
                    );
                    if !request.requested_hashes.is_empty() || request.hashmap_exhausted {
                        request_packet = match build_link_packet(
                            link,
                            PacketType::Data,
                            PacketContext::ResourceRequest,
                            &request.encode(),
                        ) {
                            Ok(packet) => Some(packet),
                            Err(_) => {
                                log::warn!("failed to build request packet");
                                None
                            }
                        };
                    }
                    break;
                }
            }
        }
        if let Some((hash, original_hash, link_id, progress, reason)) = failed {
            log::warn!("resource transfer failed link={link_id} hash={hash} reason={reason}");
            self.incoming.remove(&hash);
            if !self.fail_inbound_segments(original_hash, reason) {
                self.events.push(ResourceEvent {
                    hash: original_hash,
                    link_id,
                    kind: ResourceEventKind::InboundFailed(ResourceFailure {
                        reason: reason.to_string(),
                        progress,
                    }),
                });
            }
            // Reset so the inter-resource gap doesn't skew the arrival EWMA.
            // TODO: a better approach is to schedule a delayed reset — wait
            // arrival_interval * 2, and only reset if no new part has arrived by
            // then. This preserves the estimate when the next resource starts
            // immediately after this one finishes.
            if let Some(stats) = self.link_stats.get_mut(link.id()) {
                stats.last_arrival = None;
            }
            return;
        }
        if let Some(hash) = completed {
            let concluded_window = self.incoming.remove(&hash).map(|receiver| receiver.window);
            // Same TODO as the failed path above.
            if let Some(stats) = self.link_stats.get_mut(link.id()) {
                stats.last_arrival = None;
                // Hand the window this resource earned to the next one on the
                // same link, as `Link.resource_concluded` does in the
                // reference. Only on success: a window that ended in failure
                // is not evidence of what the link can carry.
                stats.last_window = concluded_window;
            }
            if let Some(payload) = payload {
                let completed_on = CompletedOn {
                    signal: link.last_signal(),
                    peer_identity_hash: link.identified_peer_identity().map(|identity| identity.address_hash),
                };
                self.finish_inbound_payload(hash, *link.id(), payload, completed_on);
            }
        }
        if let Some(packet) = proof_packet {
            responses.push(packet);
        } else if let Some(packet) = request_packet {
            responses.push(packet);
        }
    }

    /// A cancel names the *segment* that is in flight, not the split resource
    /// it belongs to — `cancel_outgoing` builds the packet from the active
    /// segment's own hash, and so does the reference. Dropping the sender is
    /// therefore not enough: the unbuilt tail is keyed by `original_hash`, so
    /// it would go on holding the caller's whole payload until the link closed.
    fn cancel_into(&mut self, packet: &Packet, _responses: &mut Vec<Packet>) {
        let Ok(hash_bytes) = copy_hash(packet.data.as_slice()) else {
            return;
        };
        let hash = Hash::new(hash_bytes);
        match packet.context {
            PacketContext::ResourceInitiatorCancel => {
                if let Some(receiver) = self.incoming.remove(&hash) {
                    // A split receiver keeps completed segments in an assembly
                    // keyed by the original hash. The initiator cancel names
                    // the in-flight segment, so remove and report that assembly.
                    let original_hash = receiver.original_hash;
                    if !self.fail_inbound_segments(original_hash, "remote_cancelled") {
                        self.events.push(ResourceEvent {
                            hash: original_hash,
                            link_id: receiver.link_id,
                            kind: ResourceEventKind::InboundFailed(ResourceFailure {
                                reason: "remote_cancelled".to_string(),
                                progress: receiver.progress(),
                            }),
                        });
                    }
                } else if let Some(original_hash) =
                    self.incoming_segments.iter().find_map(|(original_hash, assembly)| {
                        (assembly.link_id == packet.destination
                            && assembly.last_segment_hash == hash)
                            .then_some(*original_hash)
                    })
                {
                    self.fail_inbound_segments(original_hash, "remote_cancelled");
                }
            }
            PacketContext::ResourceReceiverCancel => {
                // Python Reticulum routes RCL only to outgoing resources and
                // reports Resource.REJECTED. Keep rejection distinct from a
                // local cancel and from ICL, which terminates an inbound one.
                let pending = self.pending_outgoing.remove(&hash);
                if let Some(sender) = self.outgoing.remove(&hash).or(pending) {
                    self.outgoing_segment_chains.remove(&sender.original_hash);
                    self.events.push(ResourceEvent {
                        hash: sender.original_hash,
                        link_id: sender.link_id,
                        kind: ResourceEventKind::OutboundRejected,
                    });
                }
            }
            _ => {}
        }
    }
}

impl Default for ResourceManager {
    fn default() -> Self {
        Self::new()
    }
}
