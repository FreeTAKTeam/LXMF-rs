impl InterfaceManager {
    pub async fn release_queued_announces(&mut self) -> TxDispatchTrace {
        self.cleanup();
        let mut trace = TxDispatchTrace::default();
        let now = Instant::now();
        let mut saw_closed_queue = false;

        for iface in &mut self.ifaces {
            if iface.stop.is_cancelled()
                || !iface.outgoing
                || iface.is_shared_instance
                || iface.announce_queue.is_empty()
                || now < iface.announce_allowed_at
            {
                continue;
            }

            // Python re-arms a timer for exactly `wait_time` after each announce;
            // a 1 s tick instead releases what the rate allowed since the last
            // deadline, with idle credit capped at one tick so it never bursts.
            let mut deadline =
                iface.announce_allowed_at.max(now.checked_sub(ANNOUNCE_RELEASE_MAX_CREDIT).unwrap_or(now));
            // One expiry sweep per tick, not one per released announce.
            Self::expire_queued_announces(iface, now);
            // Stop before the tx channel is full: a full channel drops broadcasts.
            while deadline <= now && iface.tx_send.capacity() > 0 {
                let Some(message) = Self::take_next_announce(iface) else {
                    break;
                };
                let wire_len = packet_wire_len_for_dispatch(&message);

                trace.matched_ifaces += 1;
                deadline += announce_wait(
                    &message.packet,
                    iface.announce_bitrate_bps,
                    iface.announce_cap_percent,
                );
                iface.announce_allowed_at = deadline;
                match Self::send_to_iface(iface, message).await {
                    TxIfaceSendResult::Sent => {
                        trace.sent_ifaces += 1;
                        if let Some(wire_len) = wire_len {
                            Self::record_outbound_traffic(
                                iface,
                                PacketType::Announce,
                                false,
                                wire_len,
                                now,
                            );
                        }
                    }
                    TxIfaceSendResult::Failed => {
                        trace.failed_ifaces += 1;
                        break;
                    }
                    TxIfaceSendResult::Closed => {
                        trace.failed_ifaces += 1;
                        saw_closed_queue = true;
                        break;
                    }
                }
            }
        }

        if saw_closed_queue {
            self.cleanup_closed_tx_queues();
        }
        self.cleanup();
        trace
    }
}
