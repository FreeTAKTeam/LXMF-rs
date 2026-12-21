//! Issue #649 residual: RNS 1.5.5 copies `recursive_prs`,
//! `announces_from_internal`, `announces_to_internal` and `announce_cap`
//! onto spawned interfaces (Backbone, TCP server and Auto children), and
//! normalizes the announce cap from a percentage to a fraction everywhere.
use super::*;
use crate::packet::{Header, PacketDataBuffer, PacketType};

fn inherited_fields() -> InterfaceSharedConfig {
    InterfaceSharedConfig {
        recursive_prs: Some(true),
        announces_from_internal: Some(false),
        announces_to_internal: Some(true),
        ..Default::default()
    }
}

fn assert_inherited(manager: &InterfaceManager, address: AddressHash, label: &str) {
    let config = manager.shared_config(&address).expect(label);
    assert_eq!(config.recursive_prs, Some(true), "{label} recursive_prs");
    assert_eq!(config.announces_from_internal, Some(false), "{label} announces_from_internal");
    assert_eq!(config.announces_to_internal, Some(true), "{label} announces_to_internal");
    assert_eq!(manager.announce_pacing(&address), Some((9_600, 7)), "{label} announce_cap");
    assert_eq!(
        manager.unknown_path_search(&address),
        Some(UnknownPathSearch::AllInterfaces),
        "{label} searches through its inherited recursive_prs"
    );
}

#[test]
fn rns_1_5_5_spawned_children_inherit_path_and_announce_properties() {
    let mut manager = InterfaceManager::new(16);
    let parent = manager.new_channel(16);
    let root = *parent.address();
    assert!(manager.set_mode(root, InterfaceMode::Full));
    assert!(manager.try_set_shared_config(root, inherited_fields()).expect("plain config"));
    assert!(manager.set_announce_pacing(root, 9_600, 7));

    let virtual_child =
        manager.register_virtual_iface(root, IfaceRole::VirtualUnicast).expect("virtual child");
    let accepted = manager.new_channel(16);
    assert!(manager.inherit_runtime_config(root, *accepted.address()));
    let plaintext = manager.new_channel(16);
    assert!(manager.inherit_runtime_config_with_ifac(root, *plaintext.address(), false));
    let nested = manager
        .register_virtual_iface(*accepted.address(), IfaceRole::VirtualUnicast)
        .expect("nested child");

    assert_inherited(&manager, root, "parent");
    assert_inherited(&manager, virtual_child, "virtual child");
    assert_inherited(&manager, *accepted.address(), "accepted child");
    assert_inherited(&manager, *plaintext.address(), "plaintext accepted child");
    assert_inherited(&manager, nested, "nested child");
}

#[test]
fn rns_1_5_5_live_parent_update_reaches_existing_and_later_children() {
    // Python copies the attributes when it spawns a child. The Rust live
    // child-policy owner additionally republishes a parent's hot-applied
    // policy onto registered children, so both early and late children agree.
    let mut manager = InterfaceManager::new(16);
    let parent = manager.new_channel(16);
    let root = *parent.address();
    let early = manager.new_channel(16);
    assert!(manager.inherit_runtime_config(root, *early.address()));
    assert_eq!(manager.unknown_path_search(early.address()), None);

    assert!(manager.try_set_shared_config(root, inherited_fields()).expect("plain config"));
    assert!(manager.set_announce_pacing(root, 9_600, 7));
    let late = manager.new_channel(16);
    assert!(manager.inherit_runtime_config(root, *late.address()));

    assert_inherited(&manager, *early.address(), "child spawned before the update");
    assert_inherited(&manager, *late.address(), "child spawned after the update");

    assert!(manager
        .try_set_shared_config(root, InterfaceSharedConfig::default())
        .expect("plain config"));
    assert_eq!(manager.unknown_path_search(early.address()), None, "turned off again");
    assert_eq!(manager.unknown_path_search(late.address()), None, "turned off again");
}

#[test]
fn rns_1_5_5_unknown_path_search_follows_reference_precedence() {
    use InterfaceMode::*;
    let all = Some(UnknownPathSearch::AllInterfaces);
    let boundary = Some(UnknownPathSearch::BoundaryAndGateway);
    for (mode, without, with) in [
        (Full, None, all),
        (PointToPoint, None, all),
        (AccessPoint, all, all),
        (Roaming, all, all),
        (Gateway, all, all),
        (Internal, all, all),
        // `recursive_prs` wins before the boundary branch, so no mode filter.
        (Boundary, boundary, all),
    ] {
        assert_eq!(UnknownPathSearch::for_interface(mode, false), without, "{mode:?}");
        assert_eq!(UnknownPathSearch::for_interface(mode, true), with, "{mode:?} recursive");
    }
    assert_eq!(UnknownPathSearch::AllInterfaces.mode_filter(), None);
    assert_eq!(
        UnknownPathSearch::BoundaryAndGateway.mode_filter(),
        Some([Boundary, Gateway].as_slice())
    );

    let manager = InterfaceManager::new(4);
    let absent = AddressHash::new([9; crate::hash::ADDRESS_HASH_SIZE]);
    assert_eq!(manager.unknown_path_search(&absent), None);
}

fn sized_announce(payload: usize) -> Packet {
    let mut data = PacketDataBuffer::new();
    data.safe_write(&vec![0x5A; payload]);
    Packet {
        header: Header { packet_type: PacketType::Announce, ..Default::default() },
        data,
        ..Default::default()
    }
}

#[test]
fn rns_1_5_5_announce_cap_percentage_is_normalized_to_a_fraction() {
    // Python 1.5.5: `announce_cap = ANNOUNCE_CAP/100.0` (2 -> 0.02), and
    // `wait_time = tx_time / announce_cap`. The 1.5.4 fallback used the raw
    // percentage, which made the wait a hundredth of the intended value.
    let packet = sized_announce(150);
    let bits = packet.to_bytes().expect("encodable announce").len() as f64 * 8.0;
    let bitrate = 10_000u64;
    let tx_secs = bits / bitrate as f64;
    for (cap_percent, fraction) in [(1u64, 0.01), (2, 0.02), (50, 0.5), (100, 1.0)] {
        let wait = announce_wait(&packet, bitrate, cap_percent).as_secs_f64();
        let expected = tx_secs / fraction;
        assert!(
            (wait - expected).abs() < 1e-9,
            "cap {cap_percent}% waits {wait}s, reference {expected}s"
        );
        assert!(wait > tx_secs / 100.0, "never the raw-percentage divisor");
    }
    assert_eq!(announce_wait(&packet, bitrate, 0), Duration::ZERO);
    assert_eq!(announce_wait(&packet, 0, 2), Duration::ZERO);

    let mut manager = InterfaceManager::new(4);
    let channel = manager.new_channel(4);
    let child = manager
        .register_virtual_iface(*channel.address(), IfaceRole::VirtualUnicast)
        .expect("virtual child");
    assert_eq!(
        manager.announce_pacing(&child),
        Some((62_500, DEFAULT_ANNOUNCE_CAP_PERCENT)),
        "children start from the parent's default 2% cap, not 2.0"
    );
}
