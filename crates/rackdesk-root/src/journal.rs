//! Reads the system journal for the server.
//!
//! The journal of other services can be read by root only. The root program
//! starts `journalctl` with the arguments that `rd_logs` builds from a
//! checked query, and sends its output to the server as it is. The server
//! parses it, without root.
//!
//! The connection is the stream from then on. When the server closes it,
//! `journalctl` is stopped, also while it waits for a new line.

use rd_api::LogQuery;
use rd_root_proto::{write_response, Response};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::{Arc, Mutex};

fn refuse(stream: &mut UnixStream, code: &str, message: &str) -> Result<(), String> {
    let response = Response::Error {
        code: code.to_owned(),
        message: message.to_owned(),
    };
    let _ = write_response(stream, &response, &[]);
    Err(code.to_owned())
}

/// Answers a journal request. `Err` holds an error code for the log.
pub(crate) fn run(mut stream: UnixStream, query: &LogQuery) -> Result<(), String> {
    match rd_logs::command(query) {
        Ok(command) => pipe(stream, command),
        Err(e) => refuse(&mut stream, e.code(), &e.to_string()),
    }
}

/// Starts `command` and sends what it prints to `stream`, until the program
/// ends or the other side closes the connection. The program is stopped in
/// both cases.
pub fn pipe(mut stream: UnixStream, mut command: Command) -> Result<(), String> {
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => {
            return refuse(
                &mut stream,
                "logs_unavailable",
                "the journal could not be read",
            )
        }
    };
    let Some(mut output) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return refuse(
            &mut stream,
            "logs_unavailable",
            "the journal could not be read",
        );
    };
    let child = Arc::new(Mutex::new(child));
    let stop = |child: &Mutex<std::process::Child>| {
        let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
        // After `wait`, `kill` does nothing: it can't reach another process
        // that got the same id.
        let _ = child.kill();
        let _ = child.wait();
    };
    if write_response(&mut stream, &Response::Ok, &[]).is_err() {
        stop(&child);
        return Err("closed".to_owned());
    }

    // The server sends nothing on this connection. A read that returns
    // means it closed the connection: the window is gone. Without this
    // watcher, a `journalctl --follow` with no new lines would run on.
    let watcher = stream.try_clone().and_then(|from_server| {
        // The idle limit of a request does not apply to a stream.
        from_server.set_read_timeout(None)?;
        Ok(from_server)
    });
    let watcher = match watcher {
        Ok(mut from_server) => {
            let child = Arc::clone(&child);
            std::thread::spawn(move || {
                let mut byte = [0u8; 64];
                while matches!(from_server.read(&mut byte), Ok(n) if n > 0) {}
                let _ = child.lock().unwrap_or_else(|e| e.into_inner()).kill();
            })
        }
        Err(e) => {
            stop(&child);
            return Err(e.to_string());
        }
    };

    let mut buf = vec![0u8; 16 * 1024];
    loop {
        match output.read(&mut buf) {
            // The program has ended, or the watcher stopped it.
            Ok(0) | Err(_) => break,
            Ok(n) => {
                // A server that takes no bytes for the write limit of the
                // connection ends the stream.
                if stream.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    stop(&child);
    // Wakes the watcher, if the program ended by itself.
    let _ = stream.shutdown(Shutdown::Both);
    let _ = watcher.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rd_root_proto::read_response;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command
            .args(["-c", script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        command
    }

    #[test]
    fn the_output_is_sent_and_the_stream_ends_with_the_program() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let piping = std::thread::spawn(move || pipe(theirs, shell("echo one; echo two")));
        let mut ours = ours;
        assert_eq!(read_response(&mut ours).unwrap().0, Response::Ok);
        let mut text = String::new();
        ours.read_to_string(&mut text).unwrap();
        assert_eq!(text, "one\ntwo\n");
        assert!(piping.join().unwrap().is_ok());
    }

    #[test]
    fn closing_the_connection_stops_a_program_that_prints_nothing() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        // Like `journalctl --follow` on a quiet server: it runs and prints
        // no line. The file shows that it was started.
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join("started");
        let script = format!("touch '{}'; exec sleep 600", mark.display());
        let piping = std::thread::spawn(move || pipe(theirs, shell(&script)));
        let mut ours = ours;
        assert_eq!(read_response(&mut ours).unwrap().0, Response::Ok);
        let started = Instant::now();
        while !mark.exists() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }

        drop(ours);
        // `pipe` returns only after it has stopped the program and waited
        // for it. Without the watcher it would return after 600 s.
        let closed = Instant::now();
        assert!(piping.join().unwrap().is_ok());
        assert!(closed.elapsed() < Duration::from_secs(10));
    }
}
