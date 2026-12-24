//! RDO network gate against Python Reticulum, both ways, for the legacy
//! owner binding v1 and for binding v2. Ignored by default. `RETICULUM_PY_REPO`
//! is any directory that holds the `RNS` package (a Reticulum checkout or a
//! `site-packages`), `LXMF_PYTHON_BIN` the interpreter; run with
//! `RETICULUM_PY_REPO=/path/to/Reticulum cargo test -p rdo-core --all-features
//! --test python_interop -- --ignored --test-threads=1`.
//!
//! RNS 1.6.2 drops traffic without network stamps, so Rust stamps everything
//! it sends, as `reticulumd` does by default. Path and Link requests meet the
//! stock costs. The announce cost is lowered on both sides, because a stock
//! 25.0 stamp takes minutes to mine for every object of a test.

mod common;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use common::net::{free_port, NetObject};
use common::FixturePolicy;
use rand_core::OsRng;
use rdo_core::batch::Outcome;
use rdo_core::cbor::{self, Value};
use rdo_core::rns::records::{FetchLimits, RecordFetch, RecordService};
use rdo_core::rns::{call, public_identity, system_clock, OwnerService};
use rdo_core::{Request, Revision, Status};
use rns_core::stamp::{AnnounceStampPolicy, StampCost};
use rns_transport::destination_stamp::AnnounceStampEmission;
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{Transport, TransportConfig};
use serde_json::Value as Json;

const TIMEOUT: Duration = Duration::from_secs(25);
const ANNOUNCE_COST: f64 = 8.0;

fn stamped(name: &str, identity: &PrivateIdentity) -> TransportConfig {
    let mut config = TransportConfig::new(name, identity, false);
    config.enable_network_stamp_emission(None);
    let value = StampCost::from_cost(ANNOUNCE_COST).expect("valid cost");
    let emission = AnnounceStampEmission { value, ..Default::default() };
    config.set_announce_stamp_emission(Some(emission));
    let policy = AnnounceStampPolicy { required: value, ..Default::default() };
    config.set_announce_stamp_policy(policy);
    config
}

struct Killer(Child);

impl Drop for Killer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn python(config: &Path, args: &[String]) -> Killer {
    let repo = std::env::var("RETICULUM_PY_REPO").expect("set RETICULUM_PY_REPO");
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/rdo_python.py");
    let python = std::env::var("LXMF_PYTHON_BIN").unwrap_or_else(|_| "python3".into());
    let child = Command::new(python)
        .arg("-u")
        .arg(script)
        .arg(args[0].as_str())
        .arg(config)
        .args(&args[1..])
        .env("PYTHONPATH", repo)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn python");
    Killer(child)
}

fn write_config(dir: &Path, interface: &str) {
    std::fs::create_dir_all(dir).expect("config dir");
    let config = format!(
        "[reticulum]\n  enable_transport = False\n  share_instance = No\n\
         panic_on_interface_error = Yes\n[logging]\n  loglevel = 2\n\
         [stamps]\n  destination_cost = {ANNOUNCE_COST}\n  destination_value = {ANNOUNCE_COST}\n\
         [interfaces]\n{interface}"
    );
    std::fs::write(dir.join("config"), config).expect("write config");
}

fn lines(child: &mut Killer) -> Vec<Json> {
    let stdout = child.0.stdout.take().expect("stdout");
    BufReader::new(stdout)
        .lines()
        .map_while(|line| line.ok())
        .filter_map(|line| serde_json::from_str(&line).ok())
        .collect()
}

fn hex_string(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires local Python Reticulum checkout (RETICULUM_PY_REPO)"]
async fn v1_rust_owner_python_client() {
    rust_owner_python_client(NetObject::v1()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires local Python Reticulum checkout (RETICULUM_PY_REPO)"]
async fn v2_rust_owner_python_client() {
    rust_owner_python_client(NetObject::v2()).await;
}

async fn rust_owner_python_client(object: NetObject) {
    let client = PrivateIdentity::new_from_rand(OsRng);
    let port = free_port();
    let server = Arc::new(Transport::new(stamped("rdo-owner", &object.identity)));
    let manager = server.iface_manager();
    manager
        .lock()
        .await
        .spawn(TcpServer::new(format!("127.0.0.1:{port}"), manager.clone()), TcpServer::spawn);
    let destination = object.register(&server).await;
    let client_key = public_identity(client.as_identity());
    let policy = Arc::new(FixturePolicy { reader: client_key, editor: client_key });
    let service = Arc::new(OwnerService::new(server.clone(), policy, system_clock));
    service.add(object.owner());
    let runner = service.clone();
    tokio::spawn(async move { runner.run().await });
    let records = RecordService::for_owner(service.clone());
    tokio::spawn(async move { records.run().await });
    let app_data = object.app_data.clone();
    tokio::spawn(async move {
        loop {
            server.send_announce(&destination, app_data.as_deref()).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });

    let dir = tempfile::tempdir().expect("tempdir");
    write_config(
        dir.path(),
        &format!(
            "  [[Rust]]\n    type = TCPClientInterface\n    enabled = yes\n    \
             target_host = 127.0.0.1\n    target_port = {port}\n    fixed_mtu = 500\n"
        ),
    );
    let body = cbor::encode(&Value::Map(object.successor.body.clone().expect("body")));
    let mut child = python(
        dir.path(),
        &[
            "client".into(),
            hex_string(&client.to_private_key_bytes()),
            hex_string(&object.wanted),
            hex_string(&object.key().0),
            hex_string(&body),
            object.version().into(),
        ],
    );
    let steps = tokio::task::spawn_blocking(move || lines(&mut child)).await.expect("join");
    let step = |name: &str| {
        steps.iter().find(|s| s["step"] == name).unwrap_or_else(|| panic!("{name}: {steps:?}"))
    };
    assert_eq!(step("resolved")["bound"], true);
    assert_eq!(step("read")["status"], 0);
    assert_eq!(step("read")["verified"], true);
    assert_eq!(step("read")["head"], hex_string(&object.genesis.id));
    assert_eq!(step("propose")["status"], 0);
    assert_eq!(step("propose")["version"], hex_string(&object.successor.id));
    assert_eq!(step("retry")["same"], true);
    assert_eq!(step("stale")["status"], Status::Stale as u64);
    assert_eq!(step("large")["packet"], false);
    assert_eq!(step("large")["status"], Status::Rejected as u64, "not a Property body");
    let committed = service.owner(&object.wanted).expect("owner");
    assert_eq!(committed.lock().expect("lock").history().len(), 2);
    if object.token.is_none() {
        let batch = step("batch");
        assert_eq!((&batch["answered"], &batch["nulls"]), (&Json::from(900), &Json::from(899)));
        assert_eq!((&batch["derived"], &batch["verified"]), (&true.into(), &true.into()));
        assert_eq!(batch["head"], hex_string(&object.successor.id));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires local Python Reticulum checkout (RETICULUM_PY_REPO)"]
async fn v1_python_owner_rust_client() {
    python_owner_rust_client(NetObject::v1()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires local Python Reticulum checkout (RETICULUM_PY_REPO)"]
async fn v2_python_owner_rust_client() {
    python_owner_rust_client(NetObject::v2()).await;
}

async fn python_owner_rust_client(object: NetObject) {
    let editor = PrivateIdentity::new_from_rand(OsRng);
    let port = free_port();
    let dir = tempfile::tempdir().expect("tempdir");
    write_config(
        dir.path(),
        &format!(
            "  [[Rust]]\n    type = TCPServerInterface\n    enabled = yes\n    \
             listen_ip = 127.0.0.1\n    listen_port = {port}\n"
        ),
    );
    let _owner = python(
        dir.path(),
        &[
            "owner".into(),
            hex_string(&object.identity.to_private_key_bytes()),
            object.token.map_or("-".into(), |token| hex_string(&token)),
            hex_string(&object.genesis.bytes),
            hex_string(editor.as_identity().address_hash.as_slice()),
        ],
    );
    tokio::time::sleep(Duration::from_secs(2)).await;

    let client = Arc::new(Transport::new(stamped("rdo-client", &editor)));
    client
        .iface_manager()
        .lock()
        .await
        .spawn(TcpClient::new(format!("127.0.0.1:{port}")), TcpClient::spawn);
    let link = object.connect(&client, &editor, TIMEOUT).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let now = system_clock();
    let wanted = object.wanted;
    let read = call(&client, &link, &Request::read([1; 16], wanted, now + 60), TIMEOUT)
        .await
        .expect("read");
    assert_eq!((read.status, read.version), (Status::Applied, Some(object.genesis.id)));
    let cached = Revision::verify(&read.value.expect("revision"), &object.key()).expect("verify");
    let propose = Request::propose(
        [2; 16],
        wanted,
        cached.id,
        object.successor.body.clone().expect("body"),
        now + 60,
    );
    let applied = call(&client, &link, &propose, TIMEOUT).await.expect("propose");
    assert_eq!(applied.status, Status::Applied);
    assert_eq!(applied.version, Some(object.successor.id), "Python signs identical bytes");
    assert_eq!(call(&client, &link, &propose, TIMEOUT).await.expect("retry"), applied);
    let stale = Request::propose(
        [3; 16],
        wanted,
        cached.id,
        object.successor.body.clone().expect("body"),
        now + 60,
    );
    let stale = call(&client, &link, &stale, TIMEOUT).await.expect("stale");
    assert_eq!(stale.status, Status::Stale);

    if object.token.is_none() {
        let mut fetch = RecordFetch::new([[9; 16], wanted]);
        let limits = FetchLimits { timeout: TIMEOUT, ..FetchLimits::default() };
        let batch = fetch.next(&client, &link, &limits).await.expect("batch").expect("outcomes");
        assert_eq!(batch[0], ([9; 16], Outcome::NotSupplied));
        let Outcome::Record(record) = &batch[1].1 else { panic!("no record: {batch:?}") };
        assert_eq!((record.object().destination(), record.revision()), (wanted, &object.successor));
    }
}
