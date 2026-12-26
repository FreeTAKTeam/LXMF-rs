//! A client accepted by the TCP server gets each announce once: the first copy,
//! or the repeat if it connected in between. Everyone else keeps the
//! reference's repeat after `PATHFINDER_RETRY_GRACE`.
use super::super::announce::announce_retransmit_tick;
use super::super::announce_table::AnnounceTable;
use super::*;
use crate::iface::tcp_client::TcpClient;
use crate::iface::tcp_server::TcpServer;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

/// HDLC frames that arrive before the stream has been quiet for a while.
async fn frames_until_quiet(stream: &mut TcpStream) -> usize {
    let mut bytes = Vec::new();
    while let Ok(read) = timeout(Duration::from_millis(300), stream.read_buf(&mut bytes)).await {
        assert_ne!(read.expect("read from server"), 0, "server closed the client");
    }
    bytes.split(|byte| *byte == 0x7e).filter(|frame| !frame.is_empty()).count()
}

async fn accept_client(transport: &Transport) -> TcpStream {
    let probe = TcpListener::bind("127.0.0.1:0").await.expect("bind probe");
    let addr = probe.local_addr().expect("probe addr");
    drop(probe);
    let manager = transport.iface_manager();
    let server = TcpServer::new(addr.to_string(), manager.clone());
    let status = server.runtime_status_handle();
    manager.lock().await.spawn(server, TcpServer::spawn);
    timeout(Duration::from_secs(5), async {
        let stream = loop {
            match TcpStream::connect(addr).await {
                Ok(stream) => break stream,
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        };
        while status.to_json()["accepted_connections"].as_u64() != Some(1) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        stream
    })
    .await
    .expect("client accepted")
}

#[tokio::test]
async fn an_accepted_tcp_client_gets_an_announce_once_and_other_interfaces_twice() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("relay", &identity, true);
    config.set_retransmit(true);
    let transport = Transport::new(config);
    let uplink = transport.iface_manager().lock().await.new_channel(16);
    let mut other = transport.iface_manager().lock().await.new_channel(16);
    let mut client = accept_client(&transport).await;

    // An outgoing TCP connection is a peer, not an accepted client.
    let peer_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind peer");
    let peer_addr = peer_listener.local_addr().expect("peer addr").to_string();
    transport.iface_manager().lock().await.spawn(TcpClient::new(peer_addr), TcpClient::spawn);
    let (mut peer, _) = peer_listener.accept().await.expect("outgoing connection");

    let mut destination = SingleInputDestination::new(
        PrivateIdentity::new_from_rand(OsRng),
        DestinationName::new("lxmf", "delivery"),
    );
    let announce = destination.announce(OsRng, None).expect("announce");
    handle_announce(
        &announce,
        transport.get_handler().lock().await,
        *uplink.address(),
        crate::iface::IfaceSource::None,
    )
    .await;

    let handler = transport.get_handler();
    let now = Instant::now();
    announce_retransmit_tick(&handler, now + Duration::from_secs(1)).await;
    assert_eq!(frames_until_quiet(&mut client).await, 1, "the first copy reaches the client");
    assert_eq!(frames_until_quiet(&mut peer).await, 1);

    announce_retransmit_tick(&handler, now + Duration::from_secs(8)).await;
    assert_eq!(frames_until_quiet(&mut client).await, 0, "the repeat does not");
    assert_eq!(frames_until_quiet(&mut peer).await, 1, "an uplink still gets the repeat");
    for copy in ["first", "repeat"] {
        let message = other.tx_channel.try_recv().unwrap_or_else(|_| panic!("{copy} copy"));
        assert_eq!(message.packet.destination, announce.destination);
    }
}

/// A relay restarts, hears an announce and sends it on at once. A client that
/// needs a few seconds to reconnect would otherwise wait for the next announce.
#[tokio::test]
async fn a_client_that_connects_after_the_first_copy_gets_the_repeat() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let mut config = TransportConfig::new("relay", &identity, true);
    config.set_retransmit(true);
    let transport = Transport::new(config);
    let uplink = transport.iface_manager().lock().await.new_channel(16);
    let mut destination = SingleInputDestination::new(
        PrivateIdentity::new_from_rand(OsRng),
        DestinationName::new("lxmf", "delivery"),
    );
    let announce = destination.announce(OsRng, None).expect("announce");
    handle_announce(
        &announce,
        transport.get_handler().lock().await,
        *uplink.address(),
        crate::iface::IfaceSource::None,
    )
    .await;

    let handler = transport.get_handler();
    tokio::time::sleep(Duration::from_millis(550)).await;
    announce_retransmit_tick(&handler, Instant::now()).await;
    let mut client = accept_client(&transport).await;
    announce_retransmit_tick(&handler, Instant::now() + Duration::from_secs(8)).await;
    assert_eq!(frames_until_quiet(&mut client).await, 1);
}

#[test]
fn only_a_packet_already_broadcast_counts_as_a_repeat() {
    let transport_id = AddressHash::new_from_rand(OsRng);
    let destination = AddressHash::new_from_rand(OsRng);
    let iface = AddressHash::new_from_rand(OsRng);
    let packet = Packet { destination, ..Packet::default() };
    let now = Instant::now();
    let repeats = |table: &mut AnnounceTable, secs| -> Vec<bool> {
        table
            .drain_retransmissions_at(&transport_id, now + Duration::from_secs(secs))
            .into_iter()
            .map(|(_, first_sent_at)| first_sent_at.is_some())
            .collect()
    };

    let mut table = AnnounceTable::new(16, 1);
    table.add(&packet, destination, iface);
    assert_eq!(repeats(&mut table, 1), [false]);
    assert_eq!(repeats(&mut table, 8), [true]);

    // It starts at the retry limit, but this is its only broadcast.
    table.add_local_client(&packet, destination, iface);
    assert_eq!(repeats(&mut table, 1), [false]);

    // A newer announce took the queued one's place; nobody has it yet.
    table.add(&packet, destination, iface);
    assert_eq!(repeats(&mut table, 1), [false]);
    table.add_cached(&packet, destination, iface);
    assert_eq!(repeats(&mut table, 8), [false]);
}
