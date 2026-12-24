//! Every command that uses the network is two processes: a supervisor and the
//! worker that does the work. A worker can ask to be killed, so the checks can
//! lose a node in the middle of a commit, on one machine or on many, without
//! anyone's help.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use crate::Res;

const WORKER: &str = "GRAPH_NETWORK_WORKER";
/// The worker prints these on standard output.
const KILL: &str = "!kill";
const RESET: &str = "!reset";
/// `rns-transport` prints one such line for every Link that closes.
const NOISE: &str = "link: close /";

pub fn is_worker() -> bool {
    std::env::var_os(WORKER).is_some()
}

/// Runs this same command line again as the worker, and restarts it when it
/// asks to be killed. `data` is deleted when it asks for a reset. Returns when
/// the worker ends by itself.
pub fn run(data: &[PathBuf]) -> Res<ExitStatus> {
    loop {
        let mut child = Command::new(std::env::current_exe()?)
            .args(std::env::args_os().skip(1))
            .env(WORKER, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = child.stdout.take().ok_or("worker has no output")?;
        let mut down = None;
        for line in BufReader::new(output).lines() {
            let line = line?;
            if let Some(seconds) = line.strip_prefix(KILL) {
                down = Some(Duration::from_secs(seconds.trim().parse()?));
                break;
            }
            if line == RESET {
                down = Some(Duration::ZERO);
                break;
            }
            if !line.starts_with(NOISE) {
                println!("{line}");
            }
        }
        // SIGKILL on Unix: no destructor runs and nothing is flushed.
        let reset = down == Some(Duration::ZERO);
        if down.is_some() {
            child.kill()?;
        }
        let status = child.wait()?;
        let Some(down) = down else { return Ok(status) };
        println!(
            "killed, down for {} s{}",
            down.as_secs(),
            if reset { ", data reset" } else { "" }
        );
        if reset {
            data.iter().try_for_each(|path| remove(path))?;
        }
        std::thread::sleep(down);
    }
}

fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// In the worker: ends with the supervisor, however that one ends.
pub fn follow_parent() {
    std::thread::spawn(|| {
        // Nothing is ever written; the read returns when the pipe closes.
        let _ = std::io::stdin().read(&mut [0]);
        std::process::exit(0);
    });
}

/// Blocks for good: the supervisor kills this process, and starts it again
/// after `down`.
pub fn kill_me(down: Duration) -> ! {
    say(&format!("{KILL} {}", down.as_secs().max(1)))
}

/// Like [`kill_me`], and the node starts again with its first data.
pub fn reset_me() -> ! {
    say(RESET)
}

fn say(line: &str) -> ! {
    let mut output = std::io::stdout().lock();
    if writeln!(output, "{line}").and_then(|()| output.flush()).is_err() {
        // Without a supervisor there is nobody to start it again.
        std::process::abort();
    }
    loop {
        std::thread::park();
    }
}
