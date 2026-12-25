//! Measures batch reads: signed revisions of many objects, each with its own
//! key, fetched over one Link and all verified.
//! `cargo run --release -p rdo-core --features rns --example record_fetch \
//!  [OBJECTS] [TCP_MTU] [IN_FLIGHT]`
//!
//! The owner, the client and a delaying TCP proxy are separate processes on
//! loopback. Keys and revisions are derived from a counter, so every process
//! builds the same set; that is set-up and not timed.

use std::collections::BTreeMap;
use std::error::Error;
use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, SocketAddr, TcpListener as StdListener};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand_core::OsRng;
use rdo_core::batch::{answer, check_result, encode_request, Outcome};
use rdo_core::cbor::Value;
use rdo_core::identity::sha256;
use rdo_core::revision::ONTOLOGY;
use rdo_core::rns::records::{FetchLimits, RecordFetch, RecordService};
use rdo_core::rns::{object, system_clock, OwnerService};
use rdo_core::{
    Destination, ObjectIdentity, Owner, Policy, PublicIdentity, Revision, SigningIdentity,
};
use rns_transport::destination::link::Link;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{Transport, TransportConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex};

type Res<T> = Result<T, Box<dyn Error + Send + Sync>>;

const OBJECTS: usize = 100_000;
const CONNECT: Duration = Duration::from_secs(30);
/// Kernel clock ticks per second in `/proc/PID/stat` (`USER_HZ`).
const TICKS: f64 = 100.0;

struct Everyone;

impl Policy for Everyone {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        false
    }
}

fn private_key(number: usize) -> [u8; 64] {
    let mut private = [0; 64];
    private[..32].copy_from_slice(&sha256(format!("record_fetch x25519 {number}").as_bytes()));
    private[32..].copy_from_slice(&sha256(format!("record_fetch ed25519 {number}").as_bytes()));
    private
}

/// The owner of a small Property, as an application would publish it.
fn owner(number: usize) -> Res<Owner> {
    let signer = SigningIdentity::from_private_bytes(&private_key(number));
    let id = ObjectIdentity::new(signer.public()).destination();
    let literal = vec![
        Value::Uint(1),
        Value::Text("http://www.w3.org/2001/XMLSchema#string".into()),
        Value::Text(format!("value {number}")),
    ];
    let body = BTreeMap::from([
        (0, Value::Bytes(vec![7; 16])),
        (1, Value::Text("urn:example:name".into())),
        (2, Value::Array(literal)),
    ]);
    let genesis = Revision::sign(&signer, id, None, &format!("{ONTOLOGY}Property"), body)?;
    Ok(Owner::for_object(signer, vec![genesis])?)
}

fn owners(count: usize) -> Res<Vec<Owner>> {
    let threads = std::thread::available_parallelism()?.get();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|start| {
                scope.spawn(move || (start..count).step_by(threads).map(owner).collect::<Res<_>>())
            })
            .collect();
        let mut all = Vec::with_capacity(count);
        for worker in workers {
            let part: Vec<Owner> = worker.join().map_err(|_| "set-up thread panicked")??;
            all.extend(part);
        }
        Ok(all)
    })
}

fn free_port() -> Res<u16> {
    Ok(StdListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port())
}

/// User plus system CPU seconds of a process.
fn cpu_seconds(pid: u32) -> Res<f64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let after_name = stat.rsplit(')').next().ok_or("stat format")?;
    let mut fields = after_name.split_whitespace().skip(11);
    let mut ticks = || -> Res<f64> { Ok(fields.next().ok_or("stat format")?.parse::<f64>()?) };
    Ok((ticks()? + ticks()?) / TICKS)
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        // It may have exited already; there is nothing else to stop.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts this program in another role and waits until it is ready.
fn role(name: &str, args: &[String]) -> Res<Process> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg(name)
        .args(args)
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let process = Process(child);
    let mut line = String::new();
    BufReader::new(stdout).read_line(&mut line)?;
    if line.trim() != "ready" {
        return Err(format!("{name} did not start").into());
    }
    Ok(process)
}

async fn run_owner(port: u16, count: usize) -> Res<()> {
    let me = PrivateIdentity::new_from_rand(OsRng);
    let transport = Arc::new(Transport::new(TransportConfig::new("owner", &me, false)));
    let service = Arc::new(OwnerService::new(transport.clone(), Arc::new(Everyone), system_clock));
    owners(count)?.into_iter().for_each(|owner| service.add(owner));
    let entry = PrivateIdentity::from_private_key_bytes(&private_key(0))
        .map_err(|error| format!("entry key: {error:?}"))?;
    object::register(&transport, &entry).await;
    let manager = transport.iface_manager();
    manager
        .lock()
        .await
        .spawn(TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()), TcpServer::spawn);
    tokio::time::sleep(Duration::from_millis(300)).await;
    println!("ready");
    Ok(RecordService::for_owner(service).run().await?)
}

/// Forwards TCP with a fixed one-way delay and no bandwidth limit.
async fn run_proxy(port: u16, target: u16, one_way: Duration) -> Res<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    println!("ready");
    loop {
        let (client, _) = listener.accept().await?;
        // While the owner restarts, the client finds the port closed again.
        let Ok(server) = TcpStream::connect((Ipv4Addr::LOCALHOST, target)).await else { continue };
        client.set_nodelay(true)?;
        server.set_nodelay(true)?;
        let (client_read, client_write) = client.into_split();
        let (server_read, server_write) = server.into_split();
        tokio::spawn(delay(client_read, server_write, one_way));
        tokio::spawn(delay(server_read, client_write, one_way));
    }
}

async fn delay(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    one_way: Duration,
) {
    let (sender, mut receiver) = mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
    tokio::spawn(async move {
        while let Some((due, bytes)) = receiver.recv().await {
            tokio::time::sleep_until(due.into()).await;
            if to.write_all(&bytes).await.is_err() {
                return;
            }
        }
    });
    let mut buffer = vec![0; 256 * 1024];
    while let Ok(count) = from.read(&mut buffer).await {
        if count == 0 || sender.send((Instant::now() + one_way, buffer[..count].to_vec())).is_err()
        {
            return;
        }
    }
}

async fn connect(
    client: &Transport,
    me: &PrivateIdentity,
    entry: &Destination,
) -> Res<Arc<Mutex<Link>>> {
    let object = object::resolve(client, entry, CONNECT).await?;
    Ok(object::open_link(client, me, &object, CONNECT).await?)
}

struct Settings {
    mtu: usize,
    limits: FetchLimits,
}

/// One timed run. With `restart`, the owner process is killed at 40% and
/// started again.
async fn run_case(
    objects: &[Destination],
    rtt: Duration,
    restart: bool,
    settings: &Settings,
) -> Res<()> {
    let owner_port = free_port()?;
    let owner_args = [owner_port.to_string(), objects.len().to_string()];
    let mut owner = role("owner", &owner_args)?;
    let port = free_port()?;
    let one_way = (rtt / 2).as_micros().to_string();
    let _proxy = role("proxy", &[port.to_string(), owner_port.to_string(), one_way])?;

    let me = PrivateIdentity::new_from_rand(OsRng);
    let client = Arc::new(Transport::new(TransportConfig::new("client", &me, false)));
    let tcp = TcpClient::new(SocketAddr::from((Ipv4Addr::LOCALHOST, port)).to_string());
    client.iface_manager().lock().await.spawn(tcp.with_mtu(settings.mtu), TcpClient::spawn);
    let mut link = connect(&client, &me, &objects[0]).await?;

    let cpu = (cpu_seconds(std::process::id())?, cpu_seconds(owner.0.id())?);
    let started = Instant::now();
    let mut fetch = RecordFetch::new(objects.iter().copied());
    let (mut verified, mut other, mut batches, mut outage) = (0, 0, 0, None);
    let mut first_answer = None;
    loop {
        match fetch.next(&client, &link, &settings.limits).await {
            Ok(Some(batch)) => {
                first_answer.get_or_insert_with(|| started.elapsed());
                batches += 1;
                for (_, outcome) in batch {
                    match outcome {
                        Outcome::Record(_) => verified += 1,
                        Outcome::NotSupplied | Outcome::Invalid(_) => other += 1,
                    }
                }
            }
            Ok(None) => break,
            Err(error) if restart => {
                println!("    interrupted at {verified} records: {error}");
                client.teardown_link(&link).await.map_err(|e| format!("close: {e:?}"))?;
                link = loop {
                    match connect(&client, &me, &objects[0]).await {
                        Ok(link) => break link,
                        Err(error) => println!("    reconnecting: {error}"),
                    }
                };
            }
            Err(error) => return Err(error.into()),
        }
        if restart && outage.is_none() && verified * 10 >= objects.len() * 4 {
            drop(owner);
            let down = Instant::now();
            owner = role("owner", &owner_args)?;
            outage = Some(down.elapsed());
        }
    }
    let elapsed = started.elapsed();
    let cpu_client = cpu_seconds(std::process::id())? - cpu.0;
    // A restarted owner is a new process, whose set-up would be counted.
    let cpu_owner = cpu_seconds(owner.0.id())? - cpu.1;
    let traffic = client.iface_manager().lock().await.traffic_snapshots();
    let received: u64 = traffic.iter().map(|iface| iface.rx_bytes).sum();
    let sent: u64 = traffic.iter().map(|iface| iface.tx_bytes).sum();
    println!(
        "  RTT {:>2} ms{}: {verified} verified, {other} other, {batches} batches in {:.2} s ({:.0}/s)",
        rtt.as_millis(),
        if restart { " + owner restart" } else { "" },
        elapsed.as_secs_f64(),
        verified as f64 / elapsed.as_secs_f64(),
    );
    println!(
        "    first answer {:.2} s, received {:.1} MB, sent {:.1} MB, CPU client {cpu_client:.1} s{}",
        first_answer.unwrap_or_default().as_secs_f64(),
        received as f64 / 1e6,
        sent as f64 / 1e6,
        match outage {
            None => format!(", owner {cpu_owner:.1} s"),
            Some(outage) => format!(", owner down {:.1} s", outage.as_secs_f64()),
        },
    );
    if verified != objects.len() {
        return Err("not every object was verified".into());
    }
    Ok(())
}

/// What the two ends compute for the whole set, without a network.
fn compute(owners: &[Owner]) -> Res<()> {
    let reader = SigningIdentity::from_private_bytes(&[1; 64]).public();
    let by_object: std::collections::HashMap<Destination, &Owner> =
        owners.iter().map(|owner| (owner.object(), owner)).collect();
    let objects: Vec<Destination> = owners.iter().map(Owner::object).collect();
    let (mut build, mut verify, mut bytes, mut answers) = (Duration::ZERO, Duration::ZERO, 0, 0);
    let mut rest = objects.as_slice();
    while !rest.is_empty() {
        let asked = &rest[..rest.len().min(256)];
        let request = encode_request(asked)?;
        let start = Instant::now();
        let result = answer(Some(&reader), &request, &Everyone, |object| {
            Some(by_object.get(object)?.record().ok()?.encode())
        })
        .ok_or("dropped")?;
        build += start.elapsed();
        bytes += result.len();
        answers += 1;
        let start = Instant::now();
        let answered = check_result(asked, &result)?.len();
        verify += start.elapsed();
        rest = &rest[answered..];
    }
    println!(
        "  one core, no network: build {:.2} s, decode and verify {:.2} s; {answers} full answers, \
         {:.1} MB",
        build.as_secs_f64(),
        verify.as_secs_f64(),
        bytes as f64 / 1e6
    );
    Ok(())
}

async fn measure(args: &[String]) -> Res<()> {
    let number = |index: usize, default: usize| -> Res<usize> {
        Ok(args.get(index).map(|arg| arg.parse()).transpose()?.unwrap_or(default))
    };
    let count = number(0, OBJECTS)?;
    let defaults = FetchLimits::default();
    let settings = Settings {
        mtu: number(1, TcpClient::DEFAULT_MTU)?,
        limits: FetchLimits {
            in_flight: number(2, defaults.in_flight)?,
            timeout: Duration::from_secs(15),
            ..defaults
        },
    };
    println!(
        "{count} objects, own keys, one Link, TCP MTU {}, {} batches in flight",
        settings.mtu, settings.limits.in_flight
    );
    let started = Instant::now();
    let owners = owners(count)?;
    println!("  set-up: keys and signed revisions in {:.1} s", started.elapsed().as_secs_f64());
    compute(&owners)?;
    let objects: Vec<Destination> = owners.iter().map(Owner::object).collect();
    drop(owners);
    run_case(&objects, Duration::ZERO, false, &settings).await?;
    run_case(&objects, Duration::from_millis(50), false, &settings).await?;
    run_case(&objects, Duration::from_millis(50), true, &settings).await
}

#[tokio::main]
async fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("owner") => run_owner(args[1].parse()?, args[2].parse()?).await,
        Some("proxy") => {
            let one_way = Duration::from_micros(args[3].parse()?);
            run_proxy(args[1].parse()?, args[2].parse()?, one_way).await
        }
        _ => measure(&args).await,
    }
}
