//! Sends one large split Resource over a Link on loopback TCP and, meanwhile,
//! echoes small packets over a second Link of the same sending node. The echo
//! latency shows what building the Resource costs everyone else on the node.
//!
//! ```bash
//! cargo run --release -p reticulum-rs-transport --example resource_split_send [MiB]
//! ```

use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand_core::{OsRng, RngCore};
use rns_transport::destination::link::LinkEvent;
use rns_transport::destination::{DestinationDesc, DestinationName};
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::resource::ResourceEventKind;
use rns_transport::transport::{Transport, TransportConfig};
use tokio::time::{interval, timeout, MissedTickBehavior};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const MIB: usize = 1024 * 1024;
const PING_EVERY: Duration = Duration::from_millis(5);
const SETUP_TIMEOUT: Duration = Duration::from_secs(20);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(300);

/// A node that listens on loopback TCP and owns one destination.
async fn listening_node(name: &str) -> Res<(Arc<Transport>, DestinationDesc, u16)> {
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let transport = Arc::new(Transport::new(TransportConfig::new(name, &identity, false)));
    let manager = transport.iface_manager();
    let (server, started) =
        TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()).with_startup_result();
    manager.lock().await.spawn(server, TcpServer::spawn);
    started.await??;
    let destination =
        transport.add_destination(identity, DestinationName::new("bench", name)).await;
    let desc = destination.lock().await.desc;
    let announcer = transport.clone();
    tokio::spawn(async move {
        for _ in 0..20 {
            announcer.send_announce(&destination, None).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    Ok((transport, desc, port))
}

/// Connects `sender` to a listening node and activates a Link to it.
async fn connect(
    sender: &Transport,
    peer: DestinationDesc,
    port: u16,
) -> Res<rns_transport::hash::AddressHash> {
    let mut announces = sender.recv_announces().await;
    let mut events = sender.out_link_events();
    let client = TcpClient::new(format!("127.0.0.1:{port}"));
    sender.iface_manager().lock().await.spawn(client, TcpClient::spawn);
    timeout(SETUP_TIMEOUT, async {
        while announces.recv().await?.destination.lock().await.desc.address_hash
            != peer.address_hash
        {}
        let link = sender.link(peer).await;
        let id = *link.lock().await.id();
        loop {
            let event = events.recv().await?;
            if event.id == id && matches!(event.event, LinkEvent::Activated) {
                return Ok(id);
            }
        }
    })
    .await?
}

/// Echo round trips over the second Link until aborted, one in flight at a time.
async fn ping(
    sender: Arc<Transport>,
    peer: DestinationDesc,
    stop: Arc<tokio::sync::Notify>,
) -> Vec<Duration> {
    let mut events = sender.out_link_events();
    let mut ticks = interval(PING_EVERY);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut samples = Vec::new();
    for sequence in 0u64.. {
        tokio::select! {
            _ = stop.notified() => break,
            _ = ticks.tick() => {}
        }
        let payload = sequence.to_be_bytes();
        let started = Instant::now();
        sender.send_to_out_links(&peer.address_hash, &payload).await;
        let echoed = timeout(Duration::from_secs(10), async {
            loop {
                match events.recv().await {
                    Ok(event) => {
                        if matches!(event.event, LinkEvent::Data(data) if data.as_slice() == payload)
                        {
                            return true;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return false,
                }
            }
        })
        .await;
        // A lost echo counts as its full wait, never as a missing sample.
        if !matches!(echoed, Ok(true)) {
            eprintln!("echo {sequence} lost");
        }
        samples.push(started.elapsed());
    }
    samples
}

fn describe(mut samples: Vec<Duration>) -> String {
    samples.sort_unstable();
    let at = |part: f64| {
        let rank = (samples.len() as f64 * part).ceil() as usize;
        samples.get(rank.saturating_sub(1)).map_or(0.0, |sample| sample.as_secs_f64() * 1000.0)
    };
    format!(
        "echo ms p50={:.2} p99={:.2} max={:.2} (n={})",
        at(0.5),
        at(0.99),
        at(1.0),
        samples.len()
    )
}

#[tokio::main]
async fn main() -> Res<()> {
    let size = std::env::args().nth(1).map_or(Ok(50), |arg| arg.parse::<usize>())? * MIB;
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let sender = Arc::new(Transport::new(TransportConfig::new("sender", &identity, false)));
    let (receiver, receiver_desc, receiver_port) = listening_node("receiver").await?;
    let (echo, echo_desc, echo_port) = listening_node("echo").await?;
    let link_id = connect(&sender, receiver_desc, receiver_port).await?;
    connect(&sender, echo_desc, echo_port).await?;

    let mut requests = echo.in_link_events();
    let echo_node = echo.clone();
    tokio::spawn(async move {
        while let Ok(event) = requests.recv().await {
            if let LinkEvent::Data(data) = event.event {
                echo_node.send_to_in_links(&echo_desc.address_hash, data.as_slice()).await;
            }
        }
    });
    tokio::time::sleep(Duration::from_secs(2)).await;

    let stop = Arc::new(tokio::sync::Notify::new());
    let idle = tokio::spawn(ping(sender.clone(), echo_desc, stop.clone()));
    tokio::time::sleep(Duration::from_secs(2)).await;
    stop.notify_one();
    println!("idle                              {}", describe(idle.await?));

    let mut payload = vec![0u8; size];
    OsRng.fill_bytes(&mut payload);
    for compress in [false, true] {
        let mut completions = receiver.resource_events();
        let pings = tokio::spawn(ping(sender.clone(), echo_desc, stop.clone()));
        let started = Instant::now();
        sender.send_resource_with_compression(&link_id, payload.clone(), None, compress).await?;
        let received = timeout(TRANSFER_TIMEOUT, async {
            loop {
                match completions.recv().await {
                    Ok(event) => match event.kind {
                        ResourceEventKind::Complete(complete) => return Ok(complete.data),
                        ResourceEventKind::InboundFailed(failure) => return Err(failure.reason),
                        _ => {}
                    },
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(error) => return Err(error.to_string()),
                }
            }
        })
        .await??;
        let elapsed = started.elapsed().as_secs_f64();
        stop.notify_one();
        if received != payload {
            return Err("received bytes differ".into());
        }
        println!(
            "compression={:<5} {:>4} MiB {:>6.1} MiB/s  {}",
            compress,
            size / MIB,
            size as f64 / MIB as f64 / elapsed,
            describe(pings.await?)
        );
    }
    Ok(())
}
