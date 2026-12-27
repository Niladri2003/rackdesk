//! Runs `systemctl` and returns what it prints.
//!
//! The program gets a time limit and a limit on its output, so a systemd
//! that hangs can't hold a request open.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Time limit for a command that only reads.
pub(crate) const READ_LIMIT: Duration = Duration::from_secs(5);
/// Time limit for a command that changes a service. A start waits until
/// the service is up, and a stop until its processes have ended.
pub(crate) const ACTION_LIMIT: Duration = Duration::from_secs(30);
/// Most output that is read, in bytes. A list of 5,000 units is under 1 MiB.
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
/// How often the end of the program is checked.
const POLL: Duration = Duration::from_millis(10);

/// Why a run gave no output. The text is for the server log.
#[derive(Debug)]
pub(crate) enum Failure {
    /// `systemctl` could not be started, or was stopped at the time limit.
    NotRun(String),
    /// `systemctl` ran and reported a failure.
    Exit(String),
}

/// Runs `systemctl` with `args` and returns its standard output. The
/// program is stopped after `limit`.
///
/// The caller gives fixed arguments. A value from a request is checked with
/// `check_name` first and comes after `--`.
pub(crate) fn run(args: &[&str], limit: Duration) -> Result<String, Failure> {
    let unavailable = Failure::NotRun;
    let mut child = Command::new("systemctl")
        .args(args)
        // The output is parsed, so it must not depend on the language or the
        // time zone of the server, and must hold no colour codes.
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .env("SYSTEMD_COLORS", "0")
        .env("SYSTEMD_PAGER", "")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| unavailable(format!("starting systemctl: {e}")))?;

    // The output is read while the program runs. A program that prints more
    // than a pipe holds would wait for a reader and never end.
    let stdout = child.stdout.take();
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(out) = stdout {
            let _ = out.take(MAX_OUTPUT).read_to_end(&mut bytes);
        }
        bytes
    });

    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                break Err("systemctl took too long".to_owned())
            }
            Ok(None) => thread::sleep(POLL),
            Err(e) => break Err(format!("waiting for systemctl: {e}")),
        }
    };
    if status.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let bytes = reader.join().unwrap_or_default();
    let status = status.map_err(unavailable)?;
    if !status.success() {
        return Err(Failure::Exit(format!("systemctl ended with {status}")));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
