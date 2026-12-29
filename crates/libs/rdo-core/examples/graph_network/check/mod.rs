//! The client: runs the checks against a network that is already up.

mod batch;
mod change;
mod graph;
mod offers;
mod outage;
mod read;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rdo_core::rns::{records, system_clock};
use rdo_core::{Record, Revision};
use rns_transport::identity::PrivateIdentity;
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::call::Caller;
use crate::control::{self, Command};
use crate::manifest::{Id, Item, Kind, Manifest, Member, Persona, Role};
use crate::node::{self, Net};
use crate::report::{self, Report};
use crate::{keys, Res};

/// See the request lifetime in `call`.
const MAX_SKEW: u64 = 60;

/// See [`Run::patient`].
const PATIENT: Duration = Duration::from_secs(30);

#[derive(clap::Args)]
pub struct Options {
    /// The directory made by `init` on this machine.
    #[arg(long)]
    pub dir: PathBuf,
    #[arg(long)]
    pub manifest: PathBuf,
    #[command(flatten)]
    pub net: Net,
    #[command(flatten)]
    pub load: Load,
    /// First put every node back to its first data. Needed for a second run.
    #[arg(long)]
    pub reset: bool,
    /// Also write the result here as JSON.
    #[arg(long)]
    pub json: Option<PathBuf>,
}

/// How hard the client drives the network.
#[derive(Clone, clap::Args)]
pub struct Load {
    /// Milliseconds between the starts of two lookups. 0 starts them in bursts.
    #[arg(long, default_value_t = 10)]
    pub pace: u64,
    /// Lookups, or Links, at the same time.
    #[arg(long, default_value_t = 16)]
    pub parallel: usize,
    /// Seconds to wait for every node to be up and to have offered what it says
    /// about other Twins' objects. With the default limits that takes minutes.
    #[arg(long, default_value_t = 900)]
    pub wait: u64,
    /// Seconds to wait after that. The nodes have just looked each other up, and
    /// a relay ignores a lookup from its other side for a while: a Fabric relay
    /// for 30 s, a stock one for 50 s.
    #[arg(long, default_value_t = 31)]
    pub settle: u64,
    /// Leave out the checks that kill nodes (8, 9 and parts of 11 and 12).
    /// They take several minutes.
    #[arg(long)]
    pub quick: bool,
    /// Run only these checks, for example --only 1,2,8. Those from 9 on need 2,
    /// which learns what the owners have published.
    #[arg(long, value_delimiter = ',')]
    pub only: Vec<u8>,
}

pub struct Run {
    pub manifest: Manifest,
    pub load: Load,
    keys: Vec<PrivateIdentity>,
    net: Net,
    /// One connection for each of the client's identities.
    personas: Mutex<Vec<Arc<Caller>>>,
    /// The current head of each object as this client last saw it.
    heads: Mutex<HashMap<Id, Revision>>,
    /// Relationships for the checks that change something, each used once.
    targets: Mutex<Vec<Item>>,
    /// Withdrawn relationships, with the last record before that.
    withdrawn: Mutex<Vec<(Item, Record)>>,
}

pub async fn run(options: Options) -> Res<bool> {
    let run = Arc::new(Run::start(&options).await?);
    let mut report = Report::default();
    println!("{}", report::heading());
    let started = Instant::now();
    if options.reset {
        run.reset().await?;
    }
    if run.wait_for_all(&mut report).await {
        tokio::time::sleep(Duration::from_secs(options.load.settle)).await;
        run.checks(&mut report).await;
    }
    report.print_summary();
    println!("{:.0} s", started.elapsed().as_secs_f64());
    if let Some(path) = options.json {
        std::fs::write(path, serde_json::to_vec_pretty(&report.json())?)?;
    }
    Ok(report.passed())
}

impl Run {
    async fn start(options: &Options) -> Res<Self> {
        let manifest = Manifest::read(&options.manifest)?;
        let keys = keys::load(&options.dir)?;
        let net = Net { listen: Vec::new(), ..options.net.clone() };
        let far = |id: Option<Id>| id.and_then(|id| manifest.owner(id));
        let special = [manifest.hub, manifest.pair.0, manifest.pair.1];
        let targets = manifest.of_kind(Kind::Relationship).filter(|item| {
            let ends = [far(item.source), far(item.destination())];
            let foreign = ends.iter().all(|end| end.is_some_and(|end| end != item.owner));
            foreign
                && ends[0] != ends[1]
                && !item.private
                && !special.iter().any(|id| item.names(*id))
        });
        let targets = Mutex::new(targets.cloned().collect());
        let run = Self {
            load: options.load.clone(),
            keys: keys.node,
            net,
            personas: Mutex::default(),
            heads: Mutex::default(),
            targets,
            withdrawn: Mutex::default(),
            manifest,
        };
        run.connect().await?;
        Ok(run)
    }

    /// Connects every persona anew. A new transport knows no paths.
    async fn connect(&self) -> Res<()> {
        let mut personas = Vec::new();
        for (key, persona) in self.keys.iter().zip(Persona::ALL) {
            let transport =
                node::create(&format!("{persona:?}").to_lowercase(), &self.net, false, None);
            node::attach(&transport, &self.net, false).await?;
            personas.push(Arc::new(Caller::new(transport, key.clone())));
        }
        *self.personas.lock().unwrap_or_else(PoisonError::into_inner) = personas;
        Ok(())
    }

    async fn checks(self: &Arc<Self>, report: &mut Report) {
        let wanted = |check: u8| self.load.only.is_empty() || self.load.only.contains(&check);
        if wanted(1) {
            read::resolve(self, report).await;
        }
        if wanted(2) {
            read::read(self, report).await;
        }
        if wanted(3) {
            read::walk(self, report).await;
        }
        if wanted(4) {
            batch::replica(self, report).await;
            batch::owner(self, report).await;
        }
        // Before the changes, because the replica has only the first revisions.
        if wanted(10) {
            graph::lookups(self, report).await;
        }
        if wanted(13) {
            graph::statements(self, report).await;
        }
        if wanted(15) {
            graph::hidden(self, report).await;
        }
        if wanted(11) {
            offers::published(self, report).await;
        }
        if wanted(5) {
            change::permissions(self, report).await;
        }
        if wanted(6) {
            change::race(self, report).await;
        }
        if wanted(7) {
            change::endpoint(self, report).await;
        }
        if wanted(11) {
            offers::changed(self, report).await;
        }
        if wanted(12) {
            offers::withdrawal(self, report).await;
        }
        if wanted(14) {
            offers::strangers(self, report).await;
        }
        // The outages come last: what follows a restart depends on the relays.
        self.traffic(report).await;
        if !self.load.quick && wanted(9) {
            outage::twin_down(self, report).await;
        }
        if !self.load.quick && wanted(8) {
            outage::lost_answer(self, report).await;
        }
    }

    pub fn caller(&self, persona: Persona) -> Arc<Caller> {
        let personas = self.personas.lock().unwrap_or_else(PoisonError::into_inner);
        personas[persona as usize].clone()
    }

    /// The same identity and connection, but giving up sooner.
    pub fn impatient(&self, persona: Persona, timeout: Duration) -> Caller {
        let caller = self.caller(persona);
        Caller { transport: caller.transport.clone(), me: caller.me.clone(), timeout }
    }

    /// Gives up only after the transport has asked for a new path, which it does
    /// 26 s into a Link that is not answered. A caller that gives up sooner
    /// takes the same stale path every time.
    pub fn patient(&self, persona: Persona) -> Caller {
        self.impatient(persona, PATIENT)
    }

    pub fn known(&self, id: Id) -> Option<Revision> {
        self.lock_heads().get(&id).cloned()
    }

    /// The current head, read from the owner if no check has seen it yet.
    pub async fn head(&self, id: Id) -> Res<Revision> {
        if let Some(head) = self.known(id) {
            return Ok(head);
        }
        let head = self.caller(Persona::Editor).read(id).await?;
        self.saw(id, head.clone());
        Ok(head)
    }

    pub fn saw(&self, id: Id, head: Revision) {
        self.lock_heads().insert(id, head);
    }

    pub fn all_known(&self) -> HashMap<Id, Revision> {
        self.lock_heads().clone()
    }

    fn lock_heads(&self) -> std::sync::MutexGuard<'_, HashMap<Id, Revision>> {
        self.heads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Relationships between objects of two Twins, owned by the third, that no
    /// other check uses. `owner` picks those of one Twin. Without it they come
    /// from the last Twin first, to leave some of the first one's.
    pub fn take(&self, count: usize, owner: Option<&str>) -> Vec<Item> {
        let mut targets = self.targets.lock().unwrap_or_else(PoisonError::into_inner);
        let fits = |item: &Item| owner.is_none_or(|owner| item.owner == owner);
        let mut taken = Vec::with_capacity(count);
        while taken.len() < count {
            let Some(index) = targets.iter().rposition(fits) else { break };
            taken.push(targets.remove(index));
        }
        taken
    }

    /// A persona on a new connection that knows no addresses or keys.
    pub async fn fresh(&self, persona: Persona) -> Res<Caller> {
        let transport = node::create("fresh", &self.net, false, None);
        node::attach(&transport, &self.net, false).await?;
        Ok(Caller::new(transport, self.keys[persona as usize].clone()))
    }

    pub fn remember_withdrawn(&self, item: Item, last: Record) {
        self.withdrawn.lock().unwrap_or_else(PoisonError::into_inner).push((item, last));
    }

    pub fn withdrawn(&self) -> Vec<(Item, Record)> {
        self.withdrawn.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Sends one test command to a node.
    pub async fn control(&self, member: &Member, command: Command, limit: Duration) -> Res<Value> {
        let caller = self.impatient(Persona::Editor, limit);
        let Caller { transport, me, .. } = &caller;
        let link = records::open_node_link(transport, me, &member.address(), limit).await?;
        let answer = control::send(&caller, &link, &command).await;
        if let Err(error) = transport.teardown_link(&link).await {
            log::debug!("closing a control link: {error:?}");
        }
        let answer = answer?;
        match answer.get("error").and_then(Value::as_str) {
            Some(error) => Err(error.to_owned().into()),
            None => Ok(answer),
        }
    }

    /// Waits until `member` answers that it is ready.
    pub async fn wait_for(&self, member: &Member, limit: Duration) -> Res<Value> {
        let end = Instant::now() + limit;
        loop {
            let problem = match self.control(member, Command::Status, Duration::from_secs(5)).await
            {
                Ok(answer) if answer["status"]["ready"] != Value::Bool(false) => return Ok(answer),
                Ok(answer) => format!("not ready: {}", answer["status"]),
                Err(error) => error.to_string(),
            };
            if Instant::now() > end {
                return Err(problem.into());
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    fn nodes(&self) -> Vec<Member> {
        let nodes = self.manifest.members.iter().filter(|member| member.role != Role::Client);
        nodes.cloned().collect()
    }

    async fn wait_for_all(&self, report: &mut Report) -> bool {
        let (mut up, started) = (true, Instant::now());
        for member in self.nodes() {
            let what = format!("{} is up, clock within {MAX_SKEW} s", member.name);
            match self.wait_for(&member, Duration::from_secs(self.load.wait)).await {
                Ok(answer) => {
                    let skew = answer["now"].as_u64().unwrap_or(0).abs_diff(system_clock());
                    report.line("0", what, "yes", format!("{skew} s apart"), skew <= MAX_SKEW);
                }
                Err(error) => {
                    up = false;
                    report.line("0", what, "yes", "no", false);
                    report.note(format!("{}: {error}", member.name));
                }
            }
        }
        let waited = started.elapsed().as_secs_f64();
        report.note(format!("waited {waited:.0} s until all had offered or fetched their records"));
        up
    }

    /// All at the same moment: a node that looked others up while they were
    /// still to be restarted would keep paths that lead nowhere, for good.
    async fn reset(&self) -> Res<()> {
        const SOON: Duration = Duration::from_secs(20);
        let nodes = self.nodes();
        for member in &nodes {
            self.wait_for(member, Duration::from_secs(self.load.wait)).await?;
        }
        let started = Instant::now();
        for member in &nodes {
            let left = SOON.saturating_sub(started.elapsed()).as_millis() as u64;
            self.control(member, Command::Reset(left), Duration::from_secs(10)).await?;
        }
        if started.elapsed() > SOON {
            return Err("the nodes did not reset together; run again with --reset".into());
        }
        tokio::time::sleep(SOON.saturating_sub(started.elapsed()) + Duration::from_secs(3)).await;
        self.connect().await
    }

    /// Restarts the relays of this test, the ones furthest from the client
    /// first, and waits for them. Returns how many there are. The client
    /// connects anew, because its own paths lead nowhere either.
    pub async fn restart_relays(&self) -> usize {
        let relays: Vec<Member> = self.manifest.with_role(Role::Relay).cloned().collect();
        for relay in relays.iter().rev() {
            if let Err(error) =
                self.control(relay, Command::Reset(0), Duration::from_secs(10)).await
            {
                log::warn!("restarting {}: {error}", relay.name);
            }
        }
        if let Err(error) = self.connect().await {
            log::error!("connecting again: {error}");
        }
        for relay in &relays {
            if let Err(error) = self.wait_for(relay, Duration::from_secs(60)).await {
                log::warn!("{} after its restart: {error}", relay.name);
            }
        }
        relays.len()
    }

    async fn traffic(&self, report: &mut Report) {
        for member in self.nodes() {
            let answer = self.control(&member, Command::Status, Duration::from_secs(10)).await;
            let traffic = answer.map_or(Value::Null, |answer| answer["traffic"].clone());
            if member.role == Role::Relay {
                let count = |key: &str| traffic[key].as_u64().unwrap_or(0);
                report.note(format!(
                    "{}: {} lookups received, {} to send on, which went out as {} copies; {} \
                     dropped by a full queue; {} protocol violations",
                    member.name,
                    count("lookups_received"),
                    count("lookups_tried"),
                    count("copies_sent"),
                    count("lookups_dropped_queue_full"),
                    count("protocol_violations"),
                ));
            }
            report.traffic(member.name, traffic);
        }
    }

    /// Runs `step` for every item, `parallel` at a time, in their order.
    pub async fn each<T, F>(&self, items: &[Item], step: impl Fn(Item) -> F) -> Vec<(Item, Res<T>)>
    where
        T: Send + 'static,
        F: Future<Output = Res<T>> + Send + 'static,
    {
        let slots = Arc::new(Semaphore::new(self.load.parallel.max(1)));
        let mut tasks = JoinSet::new();
        for (index, item) in items.iter().enumerate() {
            let (slots, item, step) = (slots.clone(), item.clone(), step(item.clone()));
            tasks.spawn(async move {
                let _slot = slots.acquire_owned().await;
                (index, item, step.await)
            });
        }
        let mut done = Vec::with_capacity(items.len());
        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok(result) => done.push(result),
                Err(error) => log::error!("a check stopped: {error}"),
            }
        }
        done.sort_by_key(|(index, ..)| *index);
        done.into_iter().map(|(_, item, result)| (item, result)).collect()
    }
}

/// The failures among `results`, as text.
fn failures<T>(results: &[(Item, Res<T>)]) -> Vec<String> {
    let failed = results.iter().filter_map(|(item, result)| Some((item, result.as_ref().err()?)));
    failed.map(|(item, error)| format!("{} of {}: {error}", item.id, item.owner)).collect()
}

/// "yes", or the error.
fn yes_or<T>(result: &Res<T>) -> String {
    result.as_ref().map_or_else(|error| error.to_string(), |_| "yes".into())
}
