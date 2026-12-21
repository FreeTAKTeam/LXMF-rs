//! Issue #649 residual: per-interface `recursive_prs` (`Transport.path_request`)
//! makes an unknown path request search recursively from any mode, ahead of
//! the boundary mode filter, and reaches accepted children by inheritance.
use super::*;
use crate::iface::{IfaceRole, InterfaceSharedConfig};

fn recursive() -> InterfaceSharedConfig {
    InterfaceSharedConfig { recursive_prs: Some(true), ..Default::default() }
}

async fn request_unknown(handler: &Arc<Mutex<TransportHandler>>, iface: AddressHash, tag: &[u8]) {
    let destination = AddressHash::new_from_hash(&Hash::new_from_slice(tag));
    let path_request = {
        let mut guard = handler.lock().await;
        guard.path_requests.generate(&destination, Some(vec![0xC3; crate::hash::ADDRESS_HASH_SIZE]))
    };
    handle_path_request(&path_request, &mut handler.lock().await, iface).await;
}

fn assert_silent(channel: &mut crate::iface::InterfaceChannel, label: &str) {
    assert!(
        matches!(channel.tx_channel.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)),
        "{label}"
    );
}

#[tokio::test]
async fn rns_1_5_5_recursive_prs_searches_from_full_and_accepted_children() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("recursive-prs", &identity, true);
    config.set_retransmit(true);
    let transport = Transport::new(config);
    let handler = transport.get_handler();
    let (mut learned, parent, mut child) = {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        let learned = manager.new_channel(16);
        let parent =
            manager.new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Full);
        let child = manager.new_channel(16);
        (learned, *parent.address(), child)
    };

    request_unknown(&handler, parent, b"recursive-prs-off").await;
    assert_silent(&mut learned, "a full-mode interface without recursive_prs does not search");

    {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        assert!(manager.try_set_shared_config(parent, recursive()).expect("plain config"));
        assert!(manager.inherit_runtime_config(parent, *child.address()));
    }
    request_unknown(&handler, parent, b"recursive-prs-parent").await;
    let relayed = timeout(Duration::from_millis(200), learned.tx_channel.recv())
        .await
        .expect("recursive_prs forwards the unknown path request")
        .expect("recursive request");
    assert!(matches!(relayed.tx_type, TxMessageType::Broadcast(Some(iface)) if iface == parent));
    // The child inherited the flag; its own request is relayed on the others.
    let _ = child.tx_channel.try_recv();
    request_unknown(&handler, *child.address(), b"recursive-prs-child").await;
    timeout(Duration::from_millis(200), learned.tx_channel.recv())
        .await
        .expect("inherited recursive_prs forwards the child's request")
        .expect("child recursive request");
}

#[tokio::test]
async fn rns_1_5_5_recursive_prs_on_boundary_drops_the_boundary_mode_filter() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("recursive-boundary", &identity, true);
    config.set_retransmit(true);
    let transport = Transport::new(config);
    let handler = transport.get_handler();
    let (mut full, requester) = {
        let manager = transport.iface_manager();
        let mut manager = manager.lock().await;
        let full =
            manager.new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Full);
        let requester =
            manager.new_channel_with_role_and_mode(16, IfaceRole::Unicast, InterfaceMode::Boundary);
        let requester = *requester.address();
        assert!(manager.try_set_shared_config(requester, recursive()).expect("plain config"));
        (full, requester)
    };

    request_unknown(&handler, requester, b"recursive-boundary").await;
    timeout(Duration::from_millis(200), full.tx_channel.recv())
        .await
        .expect("recursive_prs is checked before the boundary-only search filter")
        .expect("unfiltered recursive request");
}
