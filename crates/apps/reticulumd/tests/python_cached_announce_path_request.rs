//! Issue #780 acceptance: a pinned Python node requests a path the Rust
//! transport node knows only from its on-disk announce cache, and receives
//! the cached announce.
//!
//! The Rust daemon learns a route from a Python announcer, saves it at
//! graceful shutdown and restarts. Restore keeps announce packets on disk, so
//! the restarted node holds only the packet hash in memory. The announcer is
//! gone by then; a fresh Python requester that never heard the announce asks
//! for the path and must get the original packet back.
#![cfg(unix)]

use rns_rpc::rpc::{codec, RpcRequest, RpcResponse};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const PINNED_RETICULUM: &str = "99de23c040d507e3fefca19e87b182302902725d";

#[test]
#[ignore = "requires the pinned Python Reticulum checkout at RETICULUM_PY_REPO"]
fn pinned_python_path_request_receives_announce_cached_only_on_disk() {
    let python_repo = pinned_python_repo();
    let temp = tempfile::tempdir().expect("test root");
    let storage = temp.path().join("storage");
    std::fs::create_dir_all(&storage).expect("daemon storage");
    let [announcer_port, transport_port, rpc_port] = free_ports();
    let config = temp.path().join("reticulumd.toml");
    std::fs::write(
        &config,
        format!(
            "[reticulum]\n\
             enable_transport = true\n\
             share_instance = false\n\
             respond_to_probes = false\n\
             \n\
             [[interfaces]]\n\
             type = \"tcp_client\"\n\
             enabled = true\n\
             name = \"pinned-python-announcer\"\n\
             host = \"127.0.0.1\"\n\
             port = {announcer_port}\n"
        ),
    )
    .expect("daemon config");

    // Phase 1: learn the route from a live Python announce.
    let announce_evidence = temp.path().join("announce.json");
    let trigger = temp.path().join("announce-now");
    let mut announcer = Process::python(
        &python_repo,
        "pinned Python announcer",
        &[
            "announcer".as_ref(),
            temp.path().join("py-announcer").as_os_str(),
            announcer_port.to_string().as_ref(),
            announce_evidence.as_os_str(),
            trigger.as_os_str(),
        ],
    );
    announcer.wait_for_port(announcer_port);
    let mut first = start_daemon(temp.path(), &storage, &config, transport_port, rpc_port);
    first.wait_until("daemon RPC", || rpc_result(rpc_port, "daemon_status_ex").ok());
    std::fs::write(&trigger, "announce").expect("trigger announce");
    let announce = announcer.wait_for_json(&announce_evidence);
    let destination = announce["destination"].as_str().expect("destination hash").to_owned();
    let packet_hash = announce["packet_hash"].as_str().expect("packet hash").to_owned();
    let learned = first.wait_until("route learned from Python", || {
        rpc_result(rpc_port, "get_path_table").ok().and_then(|rows| route(&rows, &destination))
    });
    first.stop_gracefully();
    announcer.stop();
    let cached_file = storage.join("cache/announces").join(&packet_hash);
    assert!(cached_file.is_file(), "shutdown save did not write {}", cached_file.display());

    // Phase 2: restart. The announcer is gone; a bare Python server keeps the
    // configured interface up without sending any announce.
    let listener_ready = temp.path().join("listener.json");
    let mut listener = Process::python(
        &python_repo,
        "pinned Python listener",
        &[
            "listener".as_ref(),
            temp.path().join("py-listener").as_os_str(),
            announcer_port.to_string().as_ref(),
            listener_ready.as_os_str(),
        ],
    );
    listener.wait_for_json(&listener_ready);
    let mut second = start_daemon(temp.path(), &storage, &config, transport_port, rpc_port);
    let restored = second.wait_until("route restored from disk", || {
        rpc_result(rpc_port, "get_path_table").ok().and_then(|rows| route(&rows, &destination))
    });
    assert_eq!(restored["hops"], learned["hops"], "restored route hops");
    assert_eq!(restored["interface_hash"], learned["interface_hash"], "restored route interface");

    let request_evidence = temp.path().join("request.json");
    let mut requester = Process::python(
        &python_repo,
        "pinned Python requester",
        &[
            "requester".as_ref(),
            temp.path().join("py-requester").as_os_str(),
            transport_port.to_string().as_ref(),
            destination.as_ref(),
            request_evidence.as_os_str(),
        ],
    );
    let answer = requester.wait_for_exit_json(&request_evidence);
    println!(
        "issue_780 python path request: learned={learned} restored={restored} answer={answer}"
    );
    assert_eq!(answer["known_before"], false, "requester must not know the path beforehand");
    assert_eq!(answer["has_path"], true, "Rust did not answer the path request: {answer}");
    // A path response hashes differently from the original announce (its
    // context byte is part of the hash), so match the signed random hash.
    let random_hash = &announce["random_hash"];
    let blobs = answer["random_blobs"].as_array().expect("random blobs");
    assert!(blobs.contains(random_hash), "answer is not the cached announce: {answer}");
    assert_eq!(answer["public_key"], announce["public_key"], "announce identity differs");
    let learned_hops = learned["hops"].as_u64().expect("learned hops");
    assert_eq!(answer["hops"].as_u64(), Some(learned_hops + 1), "one more hop through Rust");
    second.stop_gracefully();
    listener.stop();
}

fn pinned_python_repo() -> PathBuf {
    let repo = std::env::var_os("RETICULUM_PY_REPO")
        .map(PathBuf::from)
        .expect("set RETICULUM_PY_REPO to the pinned Python Reticulum checkout");
    let revision = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("read Python Reticulum revision");
    assert!(revision.status.success(), "git rev-parse failed for {}", repo.display());
    assert_eq!(String::from_utf8_lossy(&revision.stdout).trim(), PINNED_RETICULUM);
    repo
}

fn free_ports() -> [u16; 3] {
    let listeners: Vec<TcpListener> =
        (0..3).map(|_| TcpListener::bind(("127.0.0.1", 0)).expect("reserve local port")).collect();
    let ports: Vec<u16> = listeners
        .iter()
        .map(|listener| listener.local_addr().expect("reserved port").port())
        .collect();
    [ports[0], ports[1], ports[2]]
}

fn route(rows: &Value, destination: &str) -> Option<Value> {
    rows.as_array()?.iter().find(|row| row["hash"] == destination).cloned()
}

struct Process {
    child: Child,
    label: &'static str,
}

impl Process {
    fn python(repo: &Path, label: &'static str, args: &[&std::ffi::OsStr]) -> Self {
        let python = std::env::var("LXMF_PYTHON_BIN").unwrap_or_else(|_| "python3".to_owned());
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/support/python_cached_announce_endpoint.py");
        let child = Command::new(python)
            .arg("-u")
            .arg(script)
            .args(args)
            .env("PYTHONPATH", repo)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {label}: {error}"));
        Self { child, label }
    }

    fn wait_until<T>(&mut self, description: &str, mut probe: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(value) = probe() {
                return value;
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                let label = self.label;
                panic!("{label} exited before {description}: {status}{}", self.stderr());
            }
            assert!(Instant::now() < deadline, "timed out waiting for {description}");
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_for_port(&mut self, port: u16) {
        self.wait_until("listening port", || TcpStream::connect(("127.0.0.1", port)).ok());
    }

    fn wait_for_json(&mut self, path: &Path) -> Value {
        self.wait_until("published evidence", || {
            serde_json::from_slice(&std::fs::read(path).ok()?).ok()
        })
    }

    fn wait_for_exit_json(&mut self, path: &Path) -> Value {
        let deadline = Instant::now() + Duration::from_secs(45);
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("poll requester") {
                break status;
            }
            assert!(Instant::now() < deadline, "{} did not finish", self.label);
            thread::sleep(Duration::from_millis(50));
        };
        if !status.success() {
            let label = self.label;
            panic!("{label} failed: {status}{}", self.stderr());
        }
        let bytes = std::fs::read(path).expect("requester evidence");
        serde_json::from_slice(&bytes).expect("requester evidence JSON")
    }

    fn stderr(&mut self) -> String {
        let mut text = String::new();
        if let Some(stderr) = self.child.stderr.as_mut() {
            let _ = stderr.read_to_string(&mut text);
        }
        format!("\nstderr:\n{text}")
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn stop_gracefully(&mut self) {
        let status = Command::new("kill")
            .args(["-INT", &self.child.id().to_string()])
            .status()
            .expect("send SIGINT");
        assert!(status.success(), "failed to signal {}", self.label);
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(status) = self.child.try_wait().expect("wait for graceful exit") {
                assert!(status.success(), "{} failed during shutdown: {status}", self.label);
                return;
            }
            assert!(Instant::now() < deadline, "{} did not exit after SIGINT", self.label);
            thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            self.stop();
        }
    }
}

fn start_daemon(
    root: &Path,
    storage: &Path,
    config: &Path,
    transport_port: u16,
    rpc_port: u16,
) -> Process {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("reticulumd.log"))
        .expect("daemon log");
    let child = Command::new(env!("CARGO_BIN_EXE_reticulumd"))
        .arg("--db")
        .arg(storage.join("reticulum.db"))
        .arg("--identity")
        .arg(storage.join("identity"))
        .arg("--config")
        .arg(config)
        .arg("--transport")
        .arg(format!("127.0.0.1:{transport_port}"))
        .arg("--rpc")
        .arg(format!("127.0.0.1:{rpc_port}"))
        .arg("--rpc-unix")
        .arg(root.join(format!("rpc-{rpc_port}.sock")))
        .env("RUST_LOG", "info")
        .stdin(Stdio::null())
        .stdout(log.try_clone().expect("daemon stdout log"))
        .stderr(log)
        .spawn()
        .expect("spawn reticulumd");
    Process { child, label: "reticulumd" }
}

fn rpc_result(port: u16, method: &str) -> std::io::Result<Value> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(250))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let body = codec::encode_frame(&RpcRequest { id: 1, method: method.to_owned(), params: None })?;
    write!(
        stream,
        "POST /rpc HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/msgpack\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    let body_start = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|offset| offset + 4)
        .ok_or_else(|| std::io::Error::other("RPC response omitted HTTP header boundary"))?;
    let decoded: RpcResponse = codec::decode_frame(&response[body_start..])?;
    decoded.result.ok_or_else(|| std::io::Error::other(format!("RPC error: {:?}", decoded.error)))
}
