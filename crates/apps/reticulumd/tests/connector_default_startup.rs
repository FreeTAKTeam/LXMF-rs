#![cfg(target_os = "linux")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::Path,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use nix::{sys::signal, unistd::Pid};

#[test]
fn default_daemon_starts_no_connector_process() {
    let root = tempfile::tempdir().expect("disposable daemon storage");
    let marker = root.path().join("connector-started");
    let fixture = root.path().join("gotenna-connector");
    fs::write(&fixture, "#!/bin/sh\nprintf 'started\\n' > \"$CONNECTOR_PROBE_MARKER\"\n")
        .expect("write the inert connector");
    fs::set_permissions(&fixture, fs::Permissions::from_mode(0o700))
        .expect("make the inert connector executable");

    let mut daemon = Daemon(
        Command::new(env!("CARGO_BIN_EXE_reticulumd"))
            .args(["--db", "daemon.db", "--rpc-unix", "rpc.sock"])
            .current_dir(root.path())
            .env("PATH", root.path())
            .env("TMPDIR", root.path())
            .env("CONNECTOR_PROBE_MARKER", &marker)
            .env_remove("NOTIFY_SOCKET")
            .spawn()
            .expect("start the default daemon"),
    );
    wait_ready(&root.path().join("rpc.sock"), &mut daemon.0);

    let threads = fs::read_dir(format!("/proc/{}/task", daemon.0.id())).expect("daemon threads");
    for thread in threads {
        let children = thread.expect("daemon thread").path().join("children");
        match fs::read_to_string(&children) {
            Ok(pids) => assert!(pids.trim().is_empty(), "daemon started child processes: {pids}"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // A daemon worker can finish between enumeration and inspection.
            }
            Err(error) => panic!("reading {}: {error}", children.display()),
        }
    }

    let pid = Pid::from_raw(i32::try_from(daemon.0.id()).expect("daemon PID"));
    signal::kill(pid, signal::Signal::SIGTERM).expect("stop the daemon");
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = daemon.0.try_wait().expect("daemon status") {
            break status;
        }
        assert!(Instant::now() < deadline, "daemon shutdown timed out");
        thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "daemon exited with {status}");
    assert!(!marker.exists(), "default daemon ran the inert connector");
}

fn wait_ready(path: &Path, daemon: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(mut stream) = UnixStream::connect(path) {
            stream.set_read_timeout(Some(Duration::from_millis(500))).expect("RPC timeout");
            stream
                .write_all(b"GET /readyz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("request readiness");
            let mut status = String::new();
            if BufReader::new(stream).read_line(&mut status).is_ok()
                && status.starts_with("HTTP/1.1 200")
            {
                return;
            }
        }
        assert!(
            daemon.try_wait().expect("daemon status").is_none(),
            "daemon stopped before readiness"
        );
        assert!(Instant::now() < deadline, "daemon readiness timed out");
        thread::sleep(Duration::from_millis(20));
    }
}

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
