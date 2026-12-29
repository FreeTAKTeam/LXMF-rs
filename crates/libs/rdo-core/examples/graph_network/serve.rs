//! The serving roles: what a relay, a Twin and the replica have in common.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rdo_core::rns::{records, system_clock};
use rdo_core::{Destination, Policy, PublicIdentity};
use rns_transport::destination::SingleInputDestination;
use rns_transport::destination_stamp::ensure_destination_stamp;
use rns_transport::transport::Transport;
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::control::{self, Command};
use crate::manifest::{Manifest, Member, Persona, Role};
use crate::node::{self, Net};
use crate::{keys, replica, supervisor, twin, Res};

#[derive(clap::Args)]
pub struct Serve {
    /// The directory made by `init` on this machine.
    #[arg(long)]
    pub dir: PathBuf,
    #[arg(long)]
    pub manifest: PathBuf,
    #[command(flatten)]
    pub net: Net,
    /// Mine an announce stamp of this value for every address of this node
    /// before it serves. Needed where a stock Reticulum 1.6.2 node relays.
    /// 25 is the network's value and takes seconds per object. Stamps are kept
    /// in the directory.
    #[arg(long, value_name = "VALUE")]
    pub mine_stamps: Option<f64>,
    /// A Twin tells nobody about its relationships and properties, so no relay
    /// has a path before the client asks. Then only checks 1 to 9 can pass.
    #[arg(long)]
    pub no_offers: bool,
}

const DATABASE: &str = "data.db";
/// Time for an answer to leave before the node stops.
const ANSWERED: Duration = Duration::from_millis(500);

/// Everything a serving node works with.
pub struct Context {
    pub options: Serve,
    pub manifest: Manifest,
    pub member: Member,
    pub keys: keys::Keys,
    pub transport: Arc<Transport>,
    pub address: Arc<Mutex<SingleInputDestination>>,
    pub policy: Arc<TestPolicy>,
}

impl Context {
    pub fn database(&self) -> PathBuf {
        self.options.dir.join(DATABASE)
    }

    /// Mines or loads the announce stamps this node was told to use. A path
    /// response carries a stamp only if its Destination already has one, and a
    /// relay keeps an unstamped one, so this comes before the network.
    pub async fn stamp(&self, all: &[Arc<Mutex<SingleInputDestination>>]) -> Res<()> {
        let Some(value) = self.options.mine_stamps else { return Ok(()) };
        let (emission, started) = (node::emission(value)?, Instant::now());
        let (store, never) = (stamps(&self.options.dir), CancellationToken::new());
        for destination in all {
            ensure_destination_stamp(destination, emission, Some(&store), &never)
                .await
                .map_err(|error| format!("announce stamp: {error:?}"))?;
        }
        println!("{} announce stamps in {:.1} s", all.len(), started.elapsed().as_secs_f64());
        Ok(())
    }
}

fn stamps(dir: &Path) -> PathBuf {
    dir.join("stamps")
}

/// What a reset deletes.
pub fn data(dir: &Path) -> Vec<PathBuf> {
    ["", "-wal", "-shm"].map(|suffix| dir.join(format!("{DATABASE}{suffix}"))).to_vec()
}

pub async fn run(role: Role, options: Serve) -> Res<()> {
    let keys = keys::load(&options.dir)?;
    let manifest = Manifest::read(&options.manifest)?;
    let mine = keys::signer(&keys.node[0]).public();
    let member = manifest
        .with_role(role)
        .find(|member| member.keys[0].0 == mine)
        .ok_or_else(|| format!("the manifest has no {role:?} with the key in this directory"))?
        .clone();
    let relay = role == Role::Relay;
    let transport = node::create(&member.name, &options.net, relay, Some(stamps(&options.dir)));
    let address = records::register_node(&transport, &keys.node[0]).await;
    let policy = Arc::new(TestPolicy::new(&manifest));
    let name = member.name.clone();
    let context = Arc::new(Context { options, manifest, member, keys, transport, address, policy });
    context.stamp(std::slice::from_ref(&context.address)).await?;
    if role != Role::Twin {
        // A Twin first registers its objects.
        node::attach(&context.transport, &context.options.net, relay).await?;
    }
    let ready = |detail: String| println!("ready: {name} {detail}");
    match role {
        Role::Relay => {
            ready("relays".into());
            let act = |command| {
                let context = context.clone();
                async move { common(&context, command, json!({})).await }
            };
            control::serve(context.transport.clone(), client(&context.manifest)?, act).await
        }
        Role::Twin => twin::run(context.clone(), ready).await,
        Role::Replica => replica::run(context.clone(), ready).await,
        Role::Client => Err("the client does not serve".into()),
    }
}

pub fn client(manifest: &Manifest) -> Res<PublicIdentity> {
    Ok(manifest.only(Role::Client)?.keys[Persona::Editor as usize].0)
}

/// The commands that every node understands. `status` is the node's own part
/// of the answer to [`Command::Status`].
pub async fn common(context: &Context, command: Command, status: Value) -> Value {
    match command {
        Command::Status => {
            let traffic = node::traffic(&context.transport).await;
            json!({ "now": system_clock(), "status": status, "traffic": traffic })
        }
        Command::Reset(wait) => stop_after(Duration::from_millis(wait), || supervisor::reset_me()),
        Command::Down(seconds) => {
            stop_after(ANSWERED, move || supervisor::kill_me(Duration::from_secs(seconds)))
        }
        other => json!({ "error": format!("{} cannot do {other:?}", context.member.name) }),
    }
}

fn stop_after(wait: Duration, stop: impl FnOnce() + Send + 'static) -> Value {
    std::thread::spawn(move || {
        std::thread::sleep(wait.max(ANSWERED));
        stop();
    });
    json!("ok")
}

/// Everyone in the manifest reads what is not private; the editor, the Twins
/// and the replica read everything and may offer records; only the client's
/// editor and rival change objects, and only the editor withdraws them. The
/// stranger may do nothing.
pub struct TestPolicy {
    private: HashSet<Destination>,
    readers: HashSet<Destination>,
    trusted: HashSet<Destination>,
    editor: Destination,
    rival: Destination,
}

impl TestPolicy {
    fn new(manifest: &Manifest) -> Self {
        let client = |persona: Persona| {
            let keys = manifest.with_role(Role::Client).next().map(|client| &client.keys);
            keys.map_or([0; 16], |keys| keys[persona as usize].0.hash())
        };
        let nodes =
            manifest.members.iter().filter(|m| matches!(m.role, Role::Twin | Role::Replica));
        let (editor, rival) = (client(Persona::Editor), client(Persona::Rival));
        Self {
            private: manifest.items.iter().filter(|item| item.private).map(|i| i.id.0).collect(),
            readers: HashSet::from([client(Persona::Reader), rival]),
            trusted: nodes.map(|member| member.keys[0].0.hash()).chain([editor]).collect(),
            editor,
            rival,
        }
    }
}

impl Policy for TestPolicy {
    fn may_read(&self, who: &PublicIdentity, object: &Destination) -> bool {
        let who = who.hash();
        self.trusted.contains(&who)
            || (self.readers.contains(&who) && !self.private.contains(object))
    }

    fn may_propose(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        [self.editor, self.rival].contains(&who.hash())
    }

    fn may_withdraw(&self, who: &PublicIdentity, _object: &Destination) -> bool {
        who.hash() == self.editor
    }

    /// An owner that offers a record leaves it to the readers of the object it
    /// names. The manifest says which records are private all the same.
    fn may_read_reference(
        &self,
        who: &PublicIdentity,
        record: &Destination,
        named: &Destination,
    ) -> bool {
        self.may_read(who, named) && self.may_read(who, record)
    }

    fn may_offer(&self, sender: &PublicIdentity) -> bool {
        self.trusted.contains(&sender.hash())
    }
}
