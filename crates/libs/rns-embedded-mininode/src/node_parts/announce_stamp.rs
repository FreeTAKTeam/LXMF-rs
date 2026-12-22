//! RNS 1.6.2 announce stamps for the mini node (#821).
//!
//! An announce stamp depends only on the destination (hash, public keys and
//! name hash), so one stamp serves every later announce. A 25.0 search takes
//! seconds on a desktop core and far longer on a microcontroller, so a node
//! is usually given a stamp mined elsewhere ([`MiniNode::set_announce_stamp`])
//! and can also search in bounded slices during idle time
//! ([`MiniNode::search_announce_stamp`]). The stamp is kept in the snapshot.

use alloc::vec::Vec;

use rand_core::CryptoRngCore;
use rns_core::stamp::{
    generate_stamp, stamp_valid, stamp_value, AnnounceStampExtension, StampCost, StampValue,
    STAMP_LENGTH,
};

use super::{MiniNode, MiniNodeError, MiniNodeStore};

/// The value RNS 1.6.2 mines its own announce stamps to (`destination_value`).
pub const ANNOUNCE_STAMP_VALUE: StampCost = StampCost::DESTINATION_VALUE;

impl<S: MiniNodeStore> MiniNode<S> {
    /// What this node's announce stamp is mined over (Python
    /// `Destination.stamp_material()`): destination hash, the 64-byte public
    /// key and the name hash. Hand it to a host-side miner to provision a stamp.
    pub fn announce_stamp_material(&self) -> Vec<u8> {
        let destination = &self.delivery_destination;
        let identity = destination.identity.as_identity();
        [
            destination.desc.address_hash.as_slice(),
            identity.public_key_bytes(),
            identity.verifying_key_bytes(),
            destination.desc.name.as_name_hash_slice(),
        ]
        .concat()
    }

    /// The stamp this node's announces carry, if any.
    pub fn announce_stamp(&self) -> Option<[u8; STAMP_LENGTH]> {
        self.announce_stamp
    }

    /// Takes a stamp mined elsewhere over [`Self::announce_stamp_material`].
    /// It must reach `StampCost::DESTINATION_COST` (23.5), the value an
    /// enforcing RNS 1.6.2 peer requires by default. Returns its value.
    pub fn set_announce_stamp(
        &mut self,
        stamp: [u8; STAMP_LENGTH],
    ) -> Result<StampValue, MiniNodeError> {
        let material = self.announce_stamp_material();
        if !stamp_valid(&stamp, StampCost::DESTINATION_COST, &material) {
            return Err(MiniNodeError::InvalidStamp);
        }
        self.announce_stamp = Some(stamp);
        self.persist_snapshot()?;
        Ok(stamp_value(&material, &stamp))
    }

    /// Searches up to `max_rounds` candidates for a stamp reaching
    /// [`ANNOUNCE_STAMP_VALUE`] and keeps it if found. Each call starts afresh,
    /// which costs nothing on average, so a node can call this in short slices
    /// whenever it is idle. Returns `None` while no stamp is found yet.
    pub fn search_announce_stamp<R: CryptoRngCore>(
        &mut self,
        rng: &mut R,
        max_rounds: u64,
    ) -> Result<Option<StampValue>, MiniNodeError> {
        if self.announce_stamp.is_some() {
            let material = self.announce_stamp_material();
            return Ok(self.announce_stamp.map(|stamp| stamp_value(&material, &stamp)));
        }
        let material = self.announce_stamp_material();
        let search =
            generate_stamp(&material, ANNOUNCE_STAMP_VALUE, rng, Some(max_rounds), || false);
        let Some((stamp, value)) = search.found() else {
            return Ok(None);
        };
        self.announce_stamp = Some(stamp);
        self.persist_snapshot()?;
        Ok(Some(value))
    }

    /// `app_data` with the announce stamp trailer appended, as RNS 1.6.2
    /// signs it, or `None` when the node has no stamp. The trailer announces
    /// the default Link cost: the mini node accepts no Links.
    pub(super) fn stamped_app_data(&self, app_data: Option<&[u8]>) -> Option<Vec<u8>> {
        let stamp = self.announce_stamp?;
        let trailer =
            AnnounceStampExtension { flags: 0, stamp, link_cost: StampCost::LINK_REQUEST_COST };
        Some([app_data.unwrap_or_default(), trailer.to_bytes().as_slice()].concat())
    }

    /// A stored stamp is kept only if it still fits this destination.
    pub(super) fn restored_announce_stamp(
        &self,
        stamp: Option<[u8; STAMP_LENGTH]>,
    ) -> Option<[u8; STAMP_LENGTH]> {
        let material = self.announce_stamp_material();
        stamp.filter(|stamp| stamp_valid(stamp, StampCost::DESTINATION_COST, &material))
    }
}

#[cfg(test)]
mod tests {
    use rand_core::{CryptoRng, RngCore};
    use rns_core::destination::DestinationAnnounce;
    use rns_core::identity::PrivateIdentity;
    use rns_core::packet::Packet;
    use rns_core::stamp::{AnnounceStamp, StampCost, STAMP_LENGTH};

    use super::{MiniNode, MiniNodeError};
    use crate::adapters::MemoryLink;
    use crate::config::MiniNodeConfig;
    use crate::event::NodeEvent;
    use crate::store::{MemoryStore, MiniNodeStore, NodeSnapshot};

    /// An identity whose `lxmf.delivery` destination has a stamp mined ahead
    /// of time (value 27.1), from the strict-stamp interop fixture.
    const IDENTITY: &str = "d1cad49beacbb41e4354e058b7811ef612949c7117d2e3d0e399375f8f4a83f3\
                            fc0876415703448ed70f8c1556ec86395a845f9c45189f7d5a684edfc40bfc58";
    const DESTINATION: &str = "d1f9c8c8b556b164197bc9ef354de97d";
    const STAMP: &str = "5c6f988ba861711e2472c14d6a0a";

    #[derive(Clone, Copy)]
    struct TestRng(u64);

    impl RngCore for TestRng {
        fn next_u32(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
            (self.0 >> 32) as u32
        }

        fn next_u64(&mut self) -> u64 {
            (u64::from(self.next_u32()) << 32) | u64::from(self.next_u32())
        }

        fn fill_bytes(&mut self, dest: &mut [u8]) {
            rand_core::impls::fill_bytes_via_next(self, dest);
        }

        fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
            self.fill_bytes(dest);
            Ok(())
        }
    }

    impl CryptoRng for TestRng {}

    fn stamp() -> [u8; STAMP_LENGTH] {
        hex::decode(STAMP).expect("hex").try_into().expect("stamp length")
    }

    fn node(store: MemoryStore, snapshot: NodeSnapshot) -> MiniNode<MemoryStore> {
        let bytes: [u8; 64] = hex::decode(IDENTITY).expect("hex").try_into().expect("key");
        let identity = PrivateIdentity::from_private_key_bytes(&bytes).expect("identity");
        MiniNode::new_with_identity(identity, MiniNodeConfig::default(), store, snapshot)
    }

    fn announced(node: &mut MiniNode<MemoryStore>, app_data: &[u8]) -> Vec<u8> {
        let mut link = MemoryLink::new(512);
        node.queue_announce(0, TestRng(7), Some(app_data)).expect("queued");
        node.flush_outbound(&mut link).expect("flushed");
        link.drain_outbound().pop().expect("announce frame")
    }

    #[test]
    fn a_provisioned_stamp_rides_every_announce_and_survives_a_restart() {
        let mut node = node(MemoryStore::new(), NodeSnapshot::default());
        assert_eq!(hex::encode(node.destination_hash()), DESTINATION);
        let value = node.set_announce_stamp(stamp()).expect("stamp fits this destination");
        assert!(value.fp() >= u32::from(StampCost::DESTINATION_VALUE.fp()));

        let frame = announced(&mut node, b"mini");
        let packet = Packet::from_bytes(&frame).expect("packet");
        let info = DestinationAnnounce::validate(&packet).expect("valid announce");
        assert!(info.stamp.is_valid(), "judged against 23.5: {:?}", info.stamp);
        assert_eq!(info.app_data, b"mini", "the trailer is stripped once judged");

        let snapshot = node.store.load_snapshot().expect("load").expect("saved");
        assert_eq!(snapshot.announce_stamp, Some(stamp()));
        let mut restarted = super::tests::node(MemoryStore::new(), snapshot);
        assert_eq!(restarted.announce_stamp(), Some(stamp()));
        let packet = Packet::from_bytes(&announced(&mut restarted, b"")).expect("packet");
        assert!(DestinationAnnounce::validate(&packet).expect("valid").stamp.is_valid());
    }

    #[test]
    fn a_stamp_that_misses_the_destination_is_refused_and_not_restored() {
        let mut node = node(MemoryStore::new(), NodeSnapshot::default());
        let wrong = [0u8; STAMP_LENGTH];
        assert!(matches!(node.set_announce_stamp(wrong), Err(MiniNodeError::InvalidStamp)));
        assert_eq!(node.announce_stamp(), None);
        let packet = Packet::from_bytes(&announced(&mut node, b"mini")).expect("packet");
        let info = DestinationAnnounce::validate(&packet).expect("valid announce");
        assert_eq!(info.stamp, AnnounceStamp::Unstamped, "no stamp, no trailer");

        let snapshot = NodeSnapshot { announce_stamp: Some(wrong), ..NodeSnapshot::default() };
        assert_eq!(super::tests::node(MemoryStore::new(), snapshot).announce_stamp(), None);
    }

    #[test]
    fn a_bounded_search_returns_without_a_stamp_and_a_peer_sees_plain_app_data() {
        let mut node = node(MemoryStore::new(), NodeSnapshot::default());
        // 25.0 needs about 2^25 candidates; 1,000 are almost never enough.
        assert_eq!(node.search_announce_stamp(&mut TestRng(3), 1_000).expect("search"), None);
        node.set_announce_stamp(stamp()).expect("stamp");
        let kept = node.search_announce_stamp(&mut TestRng(3), 1).expect("search");
        assert!(kept.is_some(), "a held stamp is reported, not searched again");

        let mut peer =
            MiniNode::load_or_create(TestRng(9), MiniNodeConfig::default(), MemoryStore::new())
                .expect("peer");
        let mut link = MemoryLink::new(512);
        link.push_inbound(announced(&mut node, b"mini"));
        peer.tick(0, TestRng(11), &mut link).expect("tick");
        let heard = core::iter::from_fn(|| peer.poll_event()).find_map(|event| match event {
            NodeEvent::AnnounceReceived { app_data, .. } => Some(app_data),
            _ => None,
        });
        assert_eq!(heard.as_deref(), Some(b"mini".as_slice()));
    }
}
