//! Rust `rncp` against Python RNS 1.6.2 with stamp enforcement on (#821).
//!
//! The pinned RNS 1.5.4 suites run the tools with `--no-stamps`; these cases
//! are the ones that need stamps. Both listeners start with a stamp mined
//! ahead of time (`tests/fixtures/strict_stamps`), so neither spends its
//! first minute mining a 25.0 destination stamp:
//!
//! - Python sends to a Rust listener: Python drops Rust's announce unless it
//!   carries a valid 25.0 stamp.
//! - Rust sends to a Python listener: Python drops Rust's path request
//!   unless it is stamped to 15.8, and its Link request unless the request
//!   key meets the Link cost the listener announced.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const PINNED_RETICULUM_STAMPS_REVISION: &str = "88bbf939a8e2a3b61f2504d011cfd685c9de290c";
const RUST_LISTENER_SEED: &str = "rncp-strict-stamps-rust-listener";
const RUST_LISTENER_DESTINATION: &str = "0b5c58489ae3d4e6c9387243593a7523";
const PYTHON_LISTENER_DESTINATION: &str = "c717422757f113b3124d794a246b62b2";

static PYTHON_STRICT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/strict_stamps")
}

fn python_repo() -> PathBuf {
    let configured = std::env::var_os("RETICULUM_STAMPS_PY_REPO")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".tmp/python-refs/Reticulum-stamps"));
    if configured.is_absolute() {
        configured
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").join(configured)
    }
}

fn python_bin() -> String {
    std::env::var("LXMF_PYTHON_BIN").unwrap_or_else(|_| "python3".to_string())
}

fn checked_python_repo() -> io::Result<PathBuf> {
    let repo = python_repo();
    let output = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&repo).output()?;
    let actual = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || actual != PINNED_RETICULUM_STAMPS_REVISION {
        return Err(io::Error::other(format!(
            "strict stamp interop requires Python Reticulum {PINNED_RETICULUM_STAMPS_REVISION} \
             in RETICULUM_STAMPS_PY_REPO ({}), found {actual:?}",
            repo.display()
        )));
    }
    Ok(repo)
}

fn free_port() -> io::Result<u16> {
    Ok(std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

fn wait_for_port(port: u16, child: &mut Child) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Ok(());
        }
        if let Some(status) = child.try_wait()? {
            return Err(io::Error::other(format!("peer exited before opening its port: {status}")));
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "peer did not open its TCP port"))
}

/// A Python RNS 1.6.2 config that enforces stamps, as 1.6.2 does by default;
/// written out so a changed default cannot weaken the test.
fn write_strict_python_config(dir: &Path, interface: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(
        dir.join("config"),
        format!(
            "[reticulum]\n\
             enable_transport = no\n\
             share_instance = no\n\
             \n\
             [stamps]\n\
             enforce_stamps = yes\n\
             \n\
             [logging]\n\
             loglevel = 4\n\
             \n\
             [interfaces]\n\
             {interface}"
        ),
    )
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn describe(label: &str, output: &Output) -> String {
    format!(
        "{label}: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn stop(mut child: Child, label: &str) -> String {
    let _ = child.kill();
    match child.wait_with_output() {
        Ok(output) => describe(label, &output),
        Err(error) => format!("{label}: {error}"),
    }
}

#[test]
#[ignore = "requires pinned Python Reticulum 1.6.2 in RETICULUM_STAMPS_PY_REPO"]
fn strict_python_sender_reaches_stamped_rust_listener() -> io::Result<()> {
    let _guard = PYTHON_STRICT_TEST_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let repo = checked_python_repo()?;
    let temp = tempfile::tempdir()?;
    let stamp_store = temp.path().join("rust-stamps");
    copy_dir(&fixtures().join("rust-stamps"), &stamp_store)?;
    let save = temp.path().join("rust-received");
    fs::create_dir_all(&save)?;
    let port = free_port()?;

    let listener = Command::new(env!("CARGO_BIN_EXE_rncp"))
        .args(["--listen", &format!("127.0.0.1:{port}"), "--identity-seed", RUST_LISTENER_SEED])
        .arg("--stamp-store")
        .arg(&stamp_store)
        .arg("--save")
        .arg(&save)
        .args(["--no-auth", "--overwrite", "--silent", "--timeout", "60"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut listener = listener;
    if let Err(error) = wait_for_port(port, &mut listener) {
        return Err(io::Error::other(format!("{error}\n{}", stop(listener, "Rust listener"))));
    }

    let config = temp.path().join("python-sender");
    write_strict_python_config(
        &config,
        &format!(
            "[[TCP Client Interface]]\n\
             type = TCPClientInterface\n\
             enabled = yes\n\
             target_host = 127.0.0.1\n\
             target_port = {port}\n"
        ),
    )?;
    let source = temp.path().join("strict-python-to-rust.bin");
    let payload = b"python 1.6.2 strict sender to stamped rust listener ".repeat(64);
    fs::write(&source, &payload)?;

    let sent = Command::new(python_bin())
        .arg(repo.join("RNS/Utilities/rncp.py"))
        .arg(&source)
        .arg(RUST_LISTENER_DESTINATION)
        .arg("--config")
        .arg(&config)
        .arg("-i")
        .arg(config.join("identity"))
        .args(["-S", "-w", "60"])
        .env("PYTHONPATH", &repo)
        .output()?;
    let received = fs::read(save.join("strict-python-to-rust.bin")).ok();
    let listener_report = stop(listener, "Rust listener");
    if !sent.status.success() || received.as_deref() != Some(payload.as_slice()) {
        return Err(io::Error::other(format!(
            "{}\nreceived: {:?} bytes\n{listener_report}",
            describe("Python 1.6.2 sender", &sent),
            received.map(|bytes| bytes.len())
        )));
    }
    // The listener used the stored stamp instead of mining a new one.
    assert_eq!(fs::read_dir(&stamp_store)?.count(), 1);
    Ok(())
}

#[test]
#[ignore = "requires pinned Python Reticulum 1.6.2 in RETICULUM_STAMPS_PY_REPO"]
fn stamped_rust_sender_reaches_strict_python_listener() -> io::Result<()> {
    let _guard = PYTHON_STRICT_TEST_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let repo = checked_python_repo()?;
    let temp = tempfile::tempdir()?;
    let port = free_port()?;
    let config = temp.path().join("python-listener");
    write_strict_python_config(
        &config,
        &format!(
            "[[TCP Server Interface]]\n\
             type = TCPServerInterface\n\
             enabled = yes\n\
             listen_ip = 127.0.0.1\n\
             listen_port = {port}\n"
        ),
    )?;
    copy_dir(&fixtures().join("python-storage"), &config.join("storage"))?;
    let identity = config.join("listener-identity");
    fs::copy(fixtures().join("python-identity"), &identity)?;
    let save = temp.path().join("python-received");
    fs::create_dir_all(&save)?;

    let mut listener = Command::new(python_bin())
        .arg(repo.join("RNS/Utilities/rncp.py"))
        .arg("--listen")
        .arg("--config")
        .arg(&config)
        .arg("-i")
        .arg(&identity)
        .arg("--save")
        .arg(&save)
        .args(["-n", "-b", "1"])
        .env("PYTHONPATH", &repo)
        .env("PYTHONUNBUFFERED", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Err(error) = wait_for_port(port, &mut listener) {
        return Err(io::Error::other(format!("{error}\n{}", stop(listener, "Python listener"))));
    }

    let source = temp.path().join("strict-rust-to-python.bin");
    let payload = b"stamped rust sender to python 1.6.2 strict listener ".repeat(64);
    fs::write(&source, &payload)?;
    let sent = Command::new(env!("CARGO_BIN_EXE_rncp"))
        .arg(&source)
        .arg(PYTHON_LISTENER_DESTINATION)
        .args([
            "--connect",
            &format!("127.0.0.1:{port}"),
            "--identity-seed",
            "rncp-strict-stamps-rust-sender",
            "--silent",
            "--timeout",
            "60",
        ])
        .output()?;
    let received = fs::read(save.join("strict-rust-to-python.bin")).ok();
    let listener_report = stop(listener, "Python 1.6.2 listener");
    if !sent.status.success() || received.as_deref() != Some(payload.as_slice()) {
        return Err(io::Error::other(format!(
            "{}\nreceived: {:?} bytes\n{listener_report}",
            describe("Rust sender", &sent),
            received.map(|bytes| bytes.len())
        )));
    }
    Ok(())
}
