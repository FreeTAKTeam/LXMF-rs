//! Tests the RDO format as a graph over a real network: three Twins that own
//! objects, relationships and properties about each other's objects, a replica,
//! a client, and relays between them. Every node is a process of its own, and
//! the same commands work on one machine or on several.
//! Runbook: `docs/runbooks/rdo-graph-network-test.md`.
//!
//! ```sh
//! cargo run --release --locked -p rdo-core --features rns,sqlite --example graph_network -- local
//! ```

mod call;
mod check;
mod control;
mod graph;
mod keys;
mod local;
mod logging;
mod manifest;
mod node;
mod replica;
mod report;
mod serve;
mod supervisor;
mod twin;

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use log::LevelFilter;

use graph::Sizes;
use manifest::{Member, Role};
use serve::Serve;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Res<T> = Result<T, Error>;

#[derive(Parser)]
#[command(about = "Tests RDO objects and relationships over a Reticulum network")]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Log lines on standard error: error, warn, info, debug or trace.
    #[arg(long, global = true, default_value = "warn", value_parser = level)]
    log: LevelFilter,
}

#[derive(Subcommand)]
enum Command {
    /// Create this node's keys (private.json, stays here) and public.json.
    Init {
        #[arg(long)]
        dir: PathBuf,
        /// Any name that no other node has.
        #[arg(long)]
        name: String,
        #[arg(long, value_enum)]
        role: Role,
        #[command(flatten)]
        sizes: Sizes,
    },
    /// Merge the public.json files of all nodes into one manifest.
    Manifest {
        #[arg(required = true)]
        public: Vec<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[command(flatten)]
        sizes: Sizes,
    },
    /// Relay for the others (a Fabric transport node).
    Relay(Serve),
    /// Own a third of the graph and serve it.
    Twin(Serve),
    /// Hold copies of every record and serve them.
    Replica(Serve),
    /// Run the checks from this machine and print the result.
    Check(check::Options),
    /// Start the whole network on this machine and run the checks.
    Local(local::Options),
    #[command(hide = true)]
    Delay { listen: String, target: String, one_way_ms: u64 },
}

fn level(name: &str) -> Result<LevelFilter, String> {
    name.parse().map_err(|_| "not a log level".to_owned())
}

fn main() -> Res<()> {
    let cli = Cli::parse();
    logging::install(cli.log).map_err(|error| error.to_string())?;
    let data = match &cli.command {
        Command::Relay(serve) | Command::Twin(serve) | Command::Replica(serve) => {
            Some(serve::data(&serve.dir))
        }
        Command::Check(_) => Some(Vec::new()),
        _ => None,
    };
    if let Some(data) = data {
        if !supervisor::is_worker() {
            let status = supervisor::run(&data)?;
            std::process::exit(status.code().unwrap_or(1));
        }
        supervisor::follow_parent();
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(run(cli.command))
}

async fn run(command: Command) -> Res<()> {
    match command {
        Command::Init { dir, name, role, sizes } => {
            sizes.check()?;
            keys::create(&dir, &name, role, sizes.per_twin())?;
            println!("{}", dir.join(keys::PUBLIC).display());
            Ok(())
        }
        Command::Manifest { public, out, sizes } => {
            let members = public
                .iter()
                .map(|path| Ok(serde_json::from_slice(&std::fs::read(path)?)?))
                .collect::<Res<Vec<Member>>>()?;
            let manifest = graph::plan(members, &sizes)?;
            Ok(std::fs::write(out, serde_json::to_vec_pretty(&manifest)?)?)
        }
        Command::Relay(options) => serve::run(Role::Relay, options).await,
        Command::Twin(options) => serve::run(Role::Twin, options).await,
        Command::Replica(options) => serve::run(Role::Replica, options).await,
        Command::Check(options) => {
            let passed = check::run(options).await?;
            std::process::exit(if passed { 0 } else { 1 });
        }
        Command::Local(options) => {
            let passed = local::run(options).await?;
            std::process::exit(if passed { 0 } else { 1 });
        }
        Command::Delay { listen, target, one_way_ms } => {
            local::delay(&listen, &target, std::time::Duration::from_millis(one_way_ms)).await
        }
    }
}
