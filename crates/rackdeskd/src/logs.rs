//! The logs API: a summary of the errors and warnings in the system journal,
//! and the lines of 1 source, sent to a Logs window over a WebSocket.
//!
//! Rules (docs/security/SECURITY.md, L1):
//! - The journal of other services needs root. The server asks the root
//!   program for it and gets the output of `journalctl`. It parses that
//!   output here, without root. Without the root program there are no logs.
//! - A query has a unit name that is checked, a level from a fixed list and
//!   numbers. No free text goes to the command.
//! - A stream runs only while its WebSocket is open. Closing the window
//!   closes the connection to the root program, which stops `journalctl`.
//! - A stream ends when its session ends. This is checked every 30 s.
//! - The route checks the origin itself: a WebSocket upgrade is a GET, which
//!   the CSRF layer does not cover.
//! - A summary is 1 read with a limit on lines and on time. The server
//!   counts and sends no log lines. It runs only when a request asks for it.
//! - Each read is in the audit log. Log lines are never written there.

use crate::audit::Actor;
use crate::csrf::same_origin;
use crate::error::ApiErr;
use crate::state::AppState;
use axum::extract::rejection::QueryRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use rd_api::{LogLevel, LogLine, LogQuery, LogSummary};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::OwnedSemaphorePermit;

/// Lines sent first when the request gives no number.
const DEFAULT_LINES: u16 = 200;
/// Most lines that a stream sends first.
const MAX_STREAM_LINES: u16 = 1_000;
/// Most lines that 1 summary reads, newest first. A server under password
/// guessing writes far more warnings than this in a week.
const SUMMARY_LINES: u16 = rd_logs::MAX_LINES;
/// A summary stops reading after this time and reports what it has.
const SUMMARY_TIME: Duration = Duration::from_secs(5);
/// How often a stream checks that its session still exists.
const SESSION_CHECK: Duration = Duration::from_secs(30);
/// A window that takes no message for this long is dropped.
const WINDOW_STALL: Duration = Duration::from_secs(10);
/// A journal entry longer than this is left out. `journalctl` writes 1
/// entry per line.
const MAX_ENTRY_BYTES: usize = 256 * 1024;
/// Most lines in 1 message to the window.
const MAX_BATCH: usize = 500;

#[derive(Debug, Deserialize)]
pub struct LogParams {
    unit: Option<String>,
    #[serde(default)]
    level: LogLevel,
    since_secs: Option<u32>,
    lines: Option<u16>,
    #[serde(default)]
    follow: bool,
}

/// A message to the Logs window.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Out<'a> {
    Lines {
        lines: &'a [LogLine],
    },
    /// The read could not start. `code` is an error code of the API.
    Error {
        code: &'a str,
    },
    /// No more lines will come: the query did not ask to follow, or the
    /// journal reader ended.
    End,
}

/// `GET /api/v1/logs`, upgraded to a WebSocket.
pub async fn connect(
    State(state): State<AppState>,
    Extension(actor): Extension<Actor>,
    headers: HeaderMap,
    query: Result<Query<LogParams>, QueryRejection>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiErr> {
    let Query(params) = query?;
    // A page on another site can open a WebSocket to this server, and the
    // browser would send the cookie. It must not get the logs.
    if !same_origin(&headers, None) {
        return Err(ApiErr::csrf_rejected());
    }
    let query = LogQuery {
        unit: params.unit.filter(|unit| !unit.is_empty()),
        level: params.level,
        since_secs: params.since_secs,
        lines: params.lines.unwrap_or(DEFAULT_LINES),
        follow: params.follow,
        newest_first: false,
    };
    rd_logs::check(&query).map_err(bad_query)?;
    if query.lines > MAX_STREAM_LINES {
        return Err(bad_query(rd_logs::LogsError::OverLimit));
    }
    // Each stream holds a connection to the root program and a process.
    let permit = state.log_stream_permit().ok_or_else(|| {
        ApiErr::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_log_streams",
            "Too many log windows are open. Close one first.",
        )
    })?;
    Ok(upgrade.on_upgrade(move |socket| stream(state, actor, query, socket, permit)))
}

fn bad_query(e: rd_logs::LogsError) -> ApiErr {
    ApiErr::new(StatusCode::BAD_REQUEST, e.code(), e.to_string())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Cuts the output of `journalctl` into entries and parses them. An entry
/// can arrive in more than 1 read.
#[derive(Default)]
struct Entries {
    /// Bytes of an entry whose end has not arrived yet.
    pending: Vec<u8>,
    /// Set while the rest of an entry that was too long is thrown away.
    skipping: bool,
}

impl Entries {
    fn push(&mut self, bytes: &[u8], lines: &mut Vec<LogLine>) {
        for &byte in bytes {
            if byte != b'\n' {
                if self.pending.len() >= MAX_ENTRY_BYTES {
                    self.pending.clear();
                    self.skipping = true;
                }
                if !self.skipping {
                    self.pending.push(byte);
                }
                continue;
            }
            if !self.skipping {
                if let Some(line) = std::str::from_utf8(&self.pending)
                    .ok()
                    .and_then(rd_logs::parse_line)
                {
                    lines.push(line);
                }
            }
            self.pending.clear();
            self.skipping = false;
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct SummaryParams {
    since_secs: u32,
}

/// How a summary read ended.
#[derive(Debug, PartialEq, Eq)]
enum Counted {
    /// Every line of the time range was counted.
    All,
    /// The read stopped at the limit of lines or of time.
    Part,
    /// The time limit passed before the first line arrived.
    Nothing,
}

/// Reads journal entries, newest first, and counts them, up to a number of
/// lines and for a limited time.
async fn count(
    mut journal: impl AsyncRead + Unpin,
    summary: &mut rd_logs::Summarizer,
    max_lines: usize,
    time: Duration,
) -> Counted {
    let stop_at = tokio::time::Instant::now() + time;
    let mut entries = Entries::default();
    let mut buf = vec![0u8; 64 * 1024];
    let mut lines = Vec::new();
    let mut counted = 0usize;
    loop {
        let n = match tokio::time::timeout_at(stop_at, journal.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => n,
            Ok(_) => return Counted::All,
            Err(_) if counted == 0 => return Counted::Nothing,
            Err(_) => return Counted::Part,
        };
        entries.push(&buf[..n], &mut lines);
        for line in lines.drain(..) {
            summary.add(&line);
            counted += 1;
            if counted >= max_lines {
                return Counted::Part;
            }
        }
    }
}

/// `GET /api/v1/logs/summary`: the errors and warnings of a time range, by
/// source and by time. It sends counts and 1 message per source.
pub async fn summary(
    State(state): State<AppState>,
    Extension(actor): Extension<Actor>,
    query: Result<Query<SummaryParams>, QueryRejection>,
) -> Result<Json<LogSummary>, ApiErr> {
    let Query(params) = query?;
    let query = LogQuery {
        unit: None,
        level: LogLevel::Warning,
        since_secs: Some(params.since_secs),
        lines: SUMMARY_LINES,
        follow: false,
        newest_first: true,
    };
    rd_logs::check(&query).map_err(bad_query)?;
    let _permit = state.log_summary_permit().await?;
    let mut summary = rd_logs::Summarizer::new(now_ms(), params.since_secs);

    // Demo mode never runs a program of the machine.
    if state.config().services == rd_services::Source::Sample {
        for line in rd_logs::sample_lines(&query, now_ms()) {
            summary.add(&line);
        }
        return Ok(Json(summary.finish(false)));
    }

    let opened = match state.root() {
        Some(program) => program.journal(query).await,
        None => Err(crate::root::no_root()),
    };
    state.audit().record(
        &actor,
        "root.journal.summary",
        "(all units)",
        opened.as_ref().map(|_| ()).map_err(ApiErr::code),
    );
    // Dropping the connection at the end of this function stops
    // `journalctl`, also when the read stopped early.
    let journal = opened?;
    match count(
        journal,
        &mut summary,
        usize::from(SUMMARY_LINES),
        SUMMARY_TIME,
    )
    .await
    {
        Counted::All => Ok(Json(summary.finish(false))),
        Counted::Part => Ok(Json(summary.finish(true))),
        Counted::Nothing => Err(ApiErr::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "logs_unavailable",
            "The journal took too long to read.",
        )),
    }
}

async fn send(socket: &mut WebSocket, out: &Out<'_>) -> bool {
    let Ok(text) = serde_json::to_string(out) else {
        return false;
    };
    matches!(
        tokio::time::timeout(WINDOW_STALL, socket.send(Message::Text(text.into()))).await,
        Ok(Ok(()))
    )
}

/// True when the session of the stream still exists. Reading the account
/// notices a password reset made on the server, which ends every session.
async fn session_is_live(state: &AppState, actor: &Actor) -> bool {
    let _ = state.credentials().await;
    state.sessions().is_live(&actor.session, Instant::now())
}

/// Waits until the window closes or the session ends.
async fn hold_open(state: &AppState, actor: &Actor, socket: &mut WebSocket) {
    let mut session_check = tokio::time::interval(SESSION_CHECK);
    loop {
        tokio::select! {
            message = socket.recv() => {
                if !matches!(message, Some(Ok(Message::Ping(_) | Message::Pong(_)))) {
                    return;
                }
            }
            _ = session_check.tick() => {
                if !session_is_live(state, actor).await {
                    return;
                }
            }
        }
    }
}

async fn stream(
    state: AppState,
    actor: Actor,
    query: LogQuery,
    mut socket: WebSocket,
    _permit: OwnedSemaphorePermit,
) {
    let target = query.unit.as_deref().unwrap_or("(all units)").to_owned();

    // Demo mode never runs a program of the machine.
    if state.config().services == rd_services::Source::Sample {
        let lines = rd_logs::sample_lines(&query, now_ms());
        if send(&mut socket, &Out::Lines { lines: &lines }).await {
            if query.follow {
                hold_open(&state, &actor, &mut socket).await;
            } else {
                send(&mut socket, &Out::End).await;
            }
        }
        return;
    }

    let opened = match state.root() {
        Some(program) => program.journal(query).await,
        None => Err(crate::root::no_root()),
    };
    state.audit().record(
        &actor,
        "root.journal.read",
        &target,
        opened.as_ref().map(|_| ()).map_err(ApiErr::code),
    );
    let mut journal = match opened {
        Ok(journal) => journal,
        Err(e) => {
            send(&mut socket, &Out::Error { code: e.code() }).await;
            return;
        }
    };

    let mut session_check = tokio::time::interval(SESSION_CHECK);
    let mut buf = vec![0u8; 64 * 1024];
    let mut entries = Entries::default();
    loop {
        tokio::select! {
            read = journal.read(&mut buf) => {
                let n = match read {
                    Ok(n) if n > 0 => n,
                    // `journalctl` has ended.
                    _ => {
                        send(&mut socket, &Out::End).await;
                        break;
                    }
                };
                let mut lines = Vec::new();
                entries.push(&buf[..n], &mut lines);
                let mut sent = true;
                for batch in lines.chunks(MAX_BATCH) {
                    sent = send(&mut socket, &Out::Lines { lines: batch }).await;
                    if !sent {
                        break;
                    }
                }
                if !sent {
                    break;
                }
            }
            message = socket.recv() => {
                // The window sends nothing. Anything but a ping means it is
                // closed or gone.
                if !matches!(message, Some(Ok(Message::Ping(_) | Message::Pong(_)))) {
                    break;
                }
            }
            _ = session_check.tick() => {
                if !session_is_live(&state, &actor).await {
                    break;
                }
            }
        }
    }
    // Dropping `journal` here closes the connection to the root program,
    // which stops `journalctl`.
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(count: usize) -> Vec<u8> {
        (0..count)
            .map(|i| {
                format!(
                    r#"{{"__REALTIME_TIMESTAMP":"{}","PRIORITY":"3","_SYSTEMD_UNIT":"a.service","MESSAGE":"failed"}}"#,
                    // Newest first, 1 second apart.
                    (1_000 - i) * 1_000_000
                ) + "\n"
            })
            .collect::<String>()
            .into_bytes()
    }

    #[tokio::test]
    async fn a_summary_stops_at_its_line_limit_and_says_so() {
        let mut summary = rd_logs::Summarizer::new(1_000_000, 3_600);
        let ended = count(&entries(30)[..], &mut summary, 10, SUMMARY_TIME).await;
        assert_eq!(ended, Counted::Part);
        let done = summary.finish(ended == Counted::Part);
        assert_eq!(done.sources[0].errors, 10);
        // The oldest of the 10 lines that were counted.
        assert_eq!(done.partial_since_ms, Some(991_000));

        let mut summary = rd_logs::Summarizer::new(1_000_000, 3_600);
        let ended = count(&entries(5)[..], &mut summary, 10, SUMMARY_TIME).await;
        assert_eq!(ended, Counted::All);
        assert_eq!(summary.finish(false).partial_since_ms, None);
    }

    #[tokio::test]
    async fn a_summary_stops_at_its_time_limit() {
        // A journal that sends 3 entries and then nothing more.
        let (mut journal, reader) = tokio::io::duplex(64 * 1024);
        tokio::io::AsyncWriteExt::write_all(&mut journal, &entries(3))
            .await
            .unwrap();
        let mut summary = rd_logs::Summarizer::new(1_000_000, 3_600);
        let limit = Duration::from_millis(50);
        assert_eq!(count(reader, &mut summary, 10, limit).await, Counted::Part);
        assert_eq!(summary.finish(true).sources[0].errors, 3);

        // A journal that sends nothing in time is an error, not "no errors".
        let (_quiet, reader) = tokio::io::duplex(64);
        let mut summary = rd_logs::Summarizer::new(1_000_000, 3_600);
        assert_eq!(
            count(reader, &mut summary, 10, limit).await,
            Counted::Nothing
        );
    }
}
