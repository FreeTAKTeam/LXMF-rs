//! The whole network on this machine: every node is a process, started with
//! the same commands that a real network uses.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, SocketAddr, TcpListener as StdListener};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use crate::check::Load;
use crate::graph::Sizes;
use crate::node::{Limits, Stamps};
use crate::Res;

mod python;

const TWINS: [&str; 3] = ["twin-a", "twin-b", "twin-c"];

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Relay {
    /// The one the client connects to.
    Near,
    /// The one the Twins and the replica connect to.
    Far,
}

#[derive(clap::Args)]
pub struct Options {
    #[command(flatten)]
    sizes: Sizes,
    #[command(flatten)]
    load: Load,
    #[arg(long, value_enum, default_value = "off")]
    stamps: Stamps,
    #[arg(long, value_enum, default_value = "default")]
    limits: Limits,
    /// Milliseconds added to the round trip between the two relays.
    #[arg(long, default_value_t = 0)]
    rtt: u64,
    /// Run this relay with stock Python Reticulum instead of Fabric.
    #[arg(long, value_enum)]
    python_relay: Option<Relay>,
    /// The `rnsd` of the Python Reticulum to use.
    #[arg(long, default_value = "rnsd")]
    rnsd: PathBuf,
    /// `destination_cost` of the Python relay's interfaces, if not the 23.5 of
    /// the network.
    #[arg(long)]
    python_cost: Option<f64>,
    /// See `twin --help`.
    #[arg(long)]
    mine_stamps: Option<f64>,
    /// See `twin --help`.
    #[arg(long)]
    no_offers: bool,
    /// Keep the nodes' directories and logs here instead of deleting them.
    #[arg(long)]
    keep: Option<PathBuf>,
}

/// A started node. Its worker ends when its supervisor does.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        // It may have exited already; there is nothing else to stop.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Network<'a> {
    options: &'a Options,
    dir: PathBuf,
    manifest: PathBuf,
    running: Vec<Process>,
}

pub async fn run(options: Options) -> Res<bool> {
    let temporary = options.keep.is_none().then(tempdir).transpose()?;
    let dir = options.keep.clone().or(temporary.clone()).ok_or("no directory")?;
    std::fs::create_dir_all(&dir)?;
    let manifest = dir.join("manifest.json");
    let mut network = Network { options: &options, dir, manifest, running: Vec::new() };
    let status = network.run();
    drop(network);
    if let Some(dir) = temporary {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(status?.success())
}

fn tempdir() -> Res<PathBuf> {
    Ok(tempfile::Builder::new().prefix("graph-network-").tempdir()?.keep())
}

impl Network<'_> {
    fn run(&mut self) -> Res<ExitStatus> {
        let started = Instant::now();
        self.create()?;
        let (far, near) = (free_port()?, free_port()?);
        self.relay(Relay::Far, far, None)?;
        let mut to_far = far;
        if self.options.rtt > 0 {
            to_far = free_port()?;
            self.delay(to_far, far)?;
        }
        self.relay(Relay::Near, near, Some(to_far))?;
        for twin in TWINS {
            self.serve("twin", twin, None, Some(far))?;
        }
        self.serve("replica", "replica", None, Some(far))?;
        println!("network started in {:.1} s", started.elapsed().as_secs_f64());
        let load = &self.options.load;
        let mut check = self.command("check", "client", None, Some(near));
        check.args(["--pace", &load.pace.to_string(), "--parallel", &load.parallel.to_string()]);
        check.args(["--wait", &load.wait.to_string(), "--settle", &load.settle.to_string()]);
        check.arg("--json").arg(self.dir.join("result.json"));
        if load.quick {
            check.arg("--quick");
        }
        let only: Vec<String> = load.only.iter().map(u8::to_string).collect();
        if !only.is_empty() {
            check.args(["--only", &only.join(",")]);
        }
        Ok(check.stderr(self.log("client")?).status()?)
    }

    /// `init` on every node, then the manifest from their public files.
    fn create(&self) -> Res<()> {
        let Sizes { objects, relationships, properties } = self.options.sizes;
        let sizes = [
            ("--objects", objects),
            ("--relationships", relationships),
            ("--properties", properties),
        ]
        .map(|(name, size)| [name.to_owned(), size.to_string()])
        .concat();
        let relays = [("relay-near", Relay::Near), ("relay-far", Relay::Far)];
        let relays = relays.iter().filter(|(_, relay)| self.options.python_relay != Some(*relay));
        let nodes = TWINS.map(|name| (name, "twin"));
        let nodes = nodes.into_iter().chain([("replica", "replica"), ("client", "client")]);
        let mut public = Vec::new();
        for (name, role) in nodes.chain(relays.map(|(name, _)| (*name, "relay"))) {
            let dir = self.dir.join(name);
            let mut init = this()?;
            init.args(["init", "--name", name, "--role", role, "--dir"]).arg(&dir).args(&sizes);
            succeed(init.stdout(Stdio::null()))?;
            public.push(dir.join(crate::keys::PUBLIC));
        }
        succeed(this()?.arg("manifest").args(public).arg("--out").arg(&self.manifest).args(sizes))
    }

    fn command(
        &self,
        role: &str,
        name: &str,
        listen: Option<u16>,
        connect: Option<u16>,
    ) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap_or_default());
        command.arg(role).arg("--dir").arg(self.dir.join(name));
        command.arg("--manifest").arg(&self.manifest);
        for (option, port) in [("--listen", listen), ("--connect", connect)] {
            if let Some(port) = port {
                command.args([option, &format!("127.0.0.1:{port}")]);
            }
        }
        let value = |value: Option<clap::builder::PossibleValue>| {
            value.map(|value| value.get_name().to_owned()).unwrap_or_default()
        };
        use clap::ValueEnum;
        command.args(["--stamps", &value(self.options.stamps.to_possible_value())]);
        command.args(["--limits", &value(self.options.limits.to_possible_value())]);
        command.args(["--log", &crate::logging::level().to_string()]);
        command
    }

    fn relay(&mut self, relay: Relay, listen: u16, connect: Option<u16>) -> Res<()> {
        let name = if relay == Relay::Near { "relay-near" } else { "relay-far" };
        if self.options.python_relay != Some(relay) {
            return self.serve("relay", name, Some(listen), connect);
        }
        let dir = self.dir.join(name);
        python::configure(&dir, listen, connect, self.options)?;
        let mut rnsd = Command::new(&self.options.rnsd);
        rnsd.arg("--config").arg(&dir).args(["-v", "-v"]);
        rnsd.stdout(self.log(name)?).stderr(Stdio::null()).stdin(Stdio::null());
        self.running.push(Process(rnsd.spawn()?));
        // It says nothing on its output when it is up, so ask the port.
        let end = Instant::now() + Duration::from_secs(20);
        while std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, listen)).is_err() {
            if Instant::now() > end {
                return Err("the Python relay did not start".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    /// Starts a node and waits until it says that it is ready.
    fn serve(
        &mut self,
        role: &str,
        name: &str,
        listen: Option<u16>,
        connect: Option<u16>,
    ) -> Res<()> {
        let mut command = self.command(role, name, listen, connect);
        if self.options.no_offers {
            command.arg("--no-offers");
        }
        if let Some(value) = self.options.mine_stamps {
            command.args(["--mine-stamps", &value.to_string()]);
        }
        command.stderr(self.log(name)?);
        self.start(command, name)
    }

    fn delay(&mut self, listen: u16, target: u16) -> Res<()> {
        let mut command = this()?;
        let address = |port| format!("127.0.0.1:{port}");
        command.args(["delay", &address(listen), &address(target)]);
        command.arg((self.options.rtt / 2).to_string());
        self.start(command, "delay")
    }

    fn start(&mut self, mut command: Command, name: &str) -> Res<()> {
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
        let output = child.stdout.take().ok_or("no output")?;
        self.running.push(Process(child));
        let mut lines = BufReader::new(output).lines();
        loop {
            let line = lines.next().ok_or_else(|| format!("{name} did not start"))??;
            if line.starts_with("ready") {
                break;
            }
            println!("{name}: {line}");
        }
        // Keep reading, or the node would block once the pipe is full.
        std::thread::spawn(move || lines.for_each(drop));
        Ok(())
    }

    fn log(&self, name: &str) -> Res<File> {
        Ok(File::create(self.dir.join(format!("{name}.log")))?)
    }
}

fn this() -> Res<Command> {
    Ok(Command::new(std::env::current_exe()?))
}

fn succeed(command: &mut Command) -> Res<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{command:?}: {status}").into())
    }
}

fn free_port() -> Res<u16> {
    Ok(StdListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port())
}

/// Forwards TCP both ways, holding every chunk for `one_way`. Chunks overlap
/// in flight, so this adds delay without limiting bandwidth.
pub async fn delay(listen: &str, target: &str, one_way: Duration) -> Res<()> {
    let target: SocketAddr = target.parse()?;
    let listener = TcpListener::bind(listen).await?;
    println!("ready");
    loop {
        let (inbound, _) = listener.accept().await?;
        let Ok(outbound) = TcpStream::connect(target).await else { continue };
        inbound.set_nodelay(true)?;
        outbound.set_nodelay(true)?;
        let (in_read, in_write) = inbound.into_split();
        let (out_read, out_write) = outbound.into_split();
        tokio::spawn(hold(in_read, out_write, one_way));
        tokio::spawn(hold(out_read, in_write, one_way));
    }
}

async fn hold(
    mut from: impl AsyncReadExt + Unpin + Send + 'static,
    mut to: impl AsyncWriteExt + Unpin,
    one_way: Duration,
) {
    let (sender, mut chunks) = mpsc::unbounded_channel::<(tokio::time::Instant, Vec<u8>)>();
    tokio::spawn(async move {
        let mut buffer = vec![0; 65_536];
        while let Ok(length @ 1..) = from.read(&mut buffer).await {
            let due = tokio::time::Instant::now() + one_way;
            if sender.send((due, buffer[..length].to_vec())).is_err() {
                break;
            }
        }
    });
    while let Some((due, chunk)) = chunks.recv().await {
        tokio::time::sleep_until(due).await;
        if to.write_all(&chunk).await.is_err() {
            break;
        }
    }
}
