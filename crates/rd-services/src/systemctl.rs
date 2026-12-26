//! Runs `systemctl` and returns what it prints.
//!
//! The program gets a time limit and a limit on its output, so a systemd
//! that hangs can't hold a request open.

use crate::ServicesError;
use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// `systemctl` is stopped after this time.
const TIME_LIMIT: Duration = Duration::from_secs(5);
/// Most output that is read, in bytes. A list of 5,000 units is under 1 MiB.
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
/// How often the end of the program is checked.
const POLL: Duration = Duration::from_millis(10);

/// Runs `systemctl` with `args` and returns its standard output.
///
/// The caller gives fixed arguments. A value from a request is checked with
/// `check_name` first and comes after `--`.
pub(crate) fn run(args: &[&str]) -> Result<String, ServicesError> {
    let unavailable = |detail: String| ServicesError::Unavailable(detail);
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

    let deadline = Instant::now() + TIME_LIMIT;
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
        return Err(unavailable(format!("systemctl ended with {status}")));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
