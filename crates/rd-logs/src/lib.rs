//! Reads the system journal of the server.
//!
//! The journal of other services can be read by root only, so `journalctl`
//! is started by the root program. This crate holds the 2 parts that can be
//! tested on any machine:
//!
//! - [`command`] checks a query and builds the `journalctl` command from it.
//!   Every argument is fixed text or a number, plus 1 unit name that passes
//!   the check of `rd_services`. No free text from a request reaches the
//!   command (docs/security/SECURITY.md, L1).
//! - [`parse_line`] turns 1 line of the JSON output into a [`LogLine`]. The
//!   server calls it, not the root program: parsing is done without root.
//! - [`fold_key`] says which lines say the same thing, and [`Summarizer`]
//!   counts the errors and warnings of a time range.

mod fold;
mod sample;
mod summary;

use rd_api::{LogLevel, LogLine, LogQuery};
use std::process::{Command, Stdio};

pub use fold::{fold_hash, fold_key};
pub use sample::lines as sample_lines;
pub use summary::Summarizer;

/// Most lines that 1 query reads before it follows new ones. This is the
/// limit of a summary. The server gives a stream a lower one.
pub const MAX_LINES: u16 = 20_000;
/// The name that asks for the lines of the kernel in place of a unit.
pub const KERNEL: &str = "kernel";
/// The endings of a systemd unit name.
const UNIT_TYPES: [&str; 11] = [
    ".service",
    ".scope",
    ".socket",
    ".timer",
    ".mount",
    ".automount",
    ".swap",
    ".target",
    ".path",
    ".slice",
    ".device",
];
/// The longest time range: 30 days, in seconds.
pub const MAX_SINCE_SECS: u32 = 30 * 24 * 3_600;
/// A message is cut after this many bytes.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum LogsError {
    #[error("This is not a valid service name.")]
    InvalidUnit,
    #[error("The number of lines or the time range is over the limit.")]
    OverLimit,
}

impl LogsError {
    /// The stable code that the UI matches on.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidUnit => "invalid_service_name",
            Self::OverLimit => "bad_request",
        }
    }
}

/// Checks the name of a unit of any type, such as "nginx.service" or
/// "init.scope". The characters follow the rule for service names, so a
/// name can't be read as an option.
pub fn check_unit(name: &str) -> Result<(), LogsError> {
    let stem = UNIT_TYPES
        .iter()
        .find_map(|ending| name.strip_suffix(ending))
        .ok_or(LogsError::InvalidUnit)?;
    rd_services::check_name(&format!("{stem}.service")).map_err(|_| LogsError::InvalidUnit)
}

/// Checks a query: the unit name and the limits.
pub fn check(query: &LogQuery) -> Result<(), LogsError> {
    if let Some(unit) = &query.unit {
        if unit != KERNEL {
            check_unit(unit)?;
        }
    }
    if query.follow && query.newest_first {
        return Err(LogsError::OverLimit);
    }
    if query.lines == 0 || query.lines > MAX_LINES {
        return Err(LogsError::OverLimit);
    }
    if query
        .since_secs
        .is_some_and(|s| s == 0 || s > MAX_SINCE_SECS)
    {
        return Err(LogsError::OverLimit);
    }
    Ok(())
}

/// The arguments of `journalctl` for a query. The query is checked first.
///
/// Each value is joined to its option with "=", so it is 1 argument and
/// can't be read as an option of its own.
pub fn arguments(query: &LogQuery) -> Result<Vec<String>, LogsError> {
    check(query)?;
    let mut args = vec![
        "--no-pager".to_owned(),
        "--output=json".to_owned(),
        // The time of a line is always in the output. These are the other
        // fields that `parse_line` reads.
        "--output-fields=MESSAGE,PRIORITY,_SYSTEMD_UNIT,UNIT,SYSLOG_IDENTIFIER,_TRANSPORT"
            .to_owned(),
        format!("--lines={}", query.lines),
    ];
    let priority = match query.level {
        LogLevel::Error => Some(3),
        LogLevel::Warning => Some(4),
        LogLevel::Info => Some(6),
        LogLevel::Debug => None,
    };
    if let Some(priority) = priority {
        args.push(format!("--priority={priority}"));
    }
    if let Some(secs) = query.since_secs {
        args.push(format!("--since=-{secs}s"));
    }
    if query.newest_first {
        args.push("--reverse".to_owned());
    }
    match query.unit.as_deref() {
        // A match on a field of the entry. It is fixed text.
        Some(KERNEL) => args.push("_TRANSPORT=kernel".to_owned()),
        Some(unit) => args.push(format!("--unit={unit}")),
        None => {}
    }
    if query.follow {
        args.push("--follow".to_owned());
    }
    Ok(args)
}

/// The `journalctl` command for a query, ready to start. Its output is a
/// pipe, and it reads nothing.
pub fn command(query: &LogQuery) -> Result<Command, LogsError> {
    let mut command = Command::new("journalctl");
    command
        .args(arguments(query)?)
        .env("LC_ALL", "C")
        .env("SYSTEMD_COLORS", "0")
        .env("SYSTEMD_PAGER", "")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Ok(command)
}

/// Reads a field of a journal entry as text. `journalctl` writes a value
/// that is not valid UTF-8 as a list of byte numbers.
fn text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(bytes) => {
            let bytes: Vec<u8> = bytes
                .iter()
                .take(MAX_MESSAGE_BYTES)
                .filter_map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
                .collect();
            String::from_utf8_lossy(&bytes).into_owned()
        }
        _ => String::new(),
    }
}

/// The unit of systemd itself. It writes the lines about other units, such
/// as "Started nginx.service", and names that unit in the field `UNIT`.
const SYSTEMD_ITSELF: &str = "init.scope";

/// Removes terminal colour codes and other control characters. A program
/// that writes colours to the journal would fill the window with them. Tabs
/// and line breaks stay.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // A colour code: ESC, "[", then numbers and ";", then 1 letter.
            if chars.peek() == Some(&'[') {
                chars.next();
                for code in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&code) {
                        break;
                    }
                }
            }
        } else if !c.is_control() || c == '\t' || c == '\n' {
            out.push(c);
        }
    }
    out
}

/// Turns 1 line of `journalctl --output=json` into a log line. `None` for a
/// line that is not a journal entry.
pub fn parse_line(line: &str) -> Option<LogLine> {
    let entry: serde_json::Value = serde_json::from_str(line).ok()?;
    let entry = entry.as_object()?;
    // Microseconds since 1970, as text.
    let micros: i64 = entry.get("__REALTIME_TIMESTAMP")?.as_str()?.parse().ok()?;
    let field = |name: &str| entry.get(name).map(text).filter(|s| !s.is_empty());
    let source = field("_SYSTEMD_UNIT")
        .and_then(|unit| {
            if unit == SYSTEMD_ITSELF {
                field("UNIT").or(Some(unit))
            } else {
                Some(unit)
            }
        })
        .or_else(|| field("SYSLOG_IDENTIFIER"))
        .or_else(|| field("_TRANSPORT").filter(|t| t == "kernel"))
        .unwrap_or_default();
    let mut message = plain(&field("MESSAGE").unwrap_or_default());
    if message.len() > MAX_MESSAGE_BYTES {
        let mut end = MAX_MESSAGE_BYTES;
        while !message.is_char_boundary(end) {
            end -= 1;
        }
        message.truncate(end);
    }
    Some(LogLine {
        fold: fold_hash(&message),
        time_ms: micros / 1_000,
        source: plain(&source),
        // A line without a level is a normal line.
        level: field("PRIORITY")
            .and_then(|p| p.parse::<u8>().ok())
            .filter(|p| *p <= 7)
            .unwrap_or(6),
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query() -> LogQuery {
        LogQuery {
            unit: None,
            level: LogLevel::Info,
            since_secs: None,
            lines: 200,
            follow: false,
            newest_first: false,
        }
    }

    #[test]
    fn a_query_becomes_fixed_arguments() {
        assert_eq!(
            arguments(&query()).unwrap(),
            [
                "--no-pager",
                "--output=json",
                "--output-fields=MESSAGE,PRIORITY,_SYSTEMD_UNIT,UNIT,SYSLOG_IDENTIFIER,_TRANSPORT",
                "--lines=200",
                "--priority=6",
            ]
        );
        let full = LogQuery {
            unit: Some("nginx.service".into()),
            level: LogLevel::Error,
            since_secs: Some(3_600),
            lines: 50,
            follow: true,
            newest_first: false,
        };
        let args = arguments(&full).unwrap();
        assert_eq!(
            &args[3..],
            [
                "--lines=50",
                "--priority=3",
                "--since=-3600s",
                "--unit=nginx.service",
                "--follow"
            ]
        );
        // Every argument is an option. None is free text.
        assert!(args.iter().all(|a| a.starts_with("--")));

        let kernel = LogQuery {
            unit: Some("kernel".into()),
            newest_first: true,
            ..query()
        };
        assert_eq!(
            &arguments(&kernel).unwrap()[5..],
            ["--reverse", "_TRANSPORT=kernel"]
        );
        let systemd = LogQuery {
            unit: Some("init.scope".into()),
            ..query()
        };
        assert_eq!(arguments(&systemd).unwrap()[5], "--unit=init.scope");
    }

    #[test]
    fn a_query_that_could_change_the_command_is_refused() {
        for unit in [
            "--file=/etc/shadow",
            "-D/tmp",
            "*.service",
            "a b.service",
            "nginx",
            "a.service --root=/",
            "--root=/.scope",
            ".timer",
            "_TRANSPORT=kernel",
            "MESSAGE=x.service",
        ] {
            let q = LogQuery {
                unit: Some(unit.into()),
                ..query()
            };
            assert_eq!(arguments(&q), Err(LogsError::InvalidUnit), "{unit}");
        }
        for (lines, since) in [
            (0, None),
            (MAX_LINES + 1, None),
            (10, Some(0)),
            (10, Some(MAX_SINCE_SECS + 1)),
        ] {
            let q = LogQuery {
                lines,
                since_secs: since,
                ..query()
            };
            assert_eq!(
                arguments(&q),
                Err(LogsError::OverLimit),
                "{lines} {since:?}"
            );
        }
        let both = LogQuery {
            follow: true,
            newest_first: true,
            ..query()
        };
        assert_eq!(arguments(&both), Err(LogsError::OverLimit));
    }

    #[test]
    fn journal_lines_are_parsed() {
        let line = r#"{"__REALTIME_TIMESTAMP":"1798310673123456","PRIORITY":"3","_SYSTEMD_UNIT":"nginx.service","SYSLOG_IDENTIFIER":"nginx","MESSAGE":"bind() failed"}"#;
        assert_eq!(
            parse_line(line),
            Some(LogLine {
                time_ms: 1_798_310_673_123,
                source: "nginx.service".into(),
                level: 3,
                message: "bind() failed".into(),
                fold: fold_hash("bind() failed"),
            })
        );
        // No unit: the program name. A message that is not UTF-8 is a list
        // of bytes. No level: a normal line.
        let line =
            r#"{"__REALTIME_TIMESTAMP":"1000","SYSLOG_IDENTIFIER":"sudo","MESSAGE":[104,105,255]}"#;
        let parsed = parse_line(line).unwrap();
        assert_eq!((parsed.source.as_str(), parsed.level), ("sudo", 6));
        assert_eq!(parsed.message, "hi\u{fffd}");
        let kernel = r#"{"__REALTIME_TIMESTAMP":"1000","_TRANSPORT":"kernel","MESSAGE":null,"PRIORITY":"9"}"#;
        let parsed = parse_line(kernel).unwrap();
        assert_eq!(
            (
                parsed.source.as_str(),
                parsed.level,
                parsed.message.as_str()
            ),
            ("kernel", 6, "")
        );
        // A line of systemd about a unit has the name of that unit.
        let line = r#"{"__REALTIME_TIMESTAMP":"1798313629759000","_SYSTEMD_UNIT":"init.scope","UNIT":"nginx.service","SYSLOG_IDENTIFIER":"systemd","PRIORITY":"6","MESSAGE":"Started nginx.service - A high performance web server and a reverse proxy server."}"#;
        assert_eq!(parse_line(line).unwrap().source, "nginx.service");
        // Colour codes and control characters are removed.
        let line = r#"{"__REALTIME_TIMESTAMP":"1","_SYSTEMD_UNIT":"rackdeskd.service","MESSAGE":"\u001b[2m2026-12-26T19:33:47.538808Z\u001b[0m \u001b[32m INFO\u001b[0m signed\tin\u0007"}"#;
        assert_eq!(
            parse_line(line).unwrap().message,
            "2026-12-26T19:33:47.538808Z  INFO signed\tin"
        );
        // A long message is cut at a character boundary.
        let long = format!(
            r#"{{"__REALTIME_TIMESTAMP":"1","MESSAGE":"{}"}}"#,
            "\u{e9}".repeat(MAX_MESSAGE_BYTES)
        );
        assert!(parse_line(&long).unwrap().message.len() <= MAX_MESSAGE_BYTES);
        for bad in [
            "",
            "not json",
            "[1,2]",
            r#"{"MESSAGE":"no time"}"#,
            "-- No entries --",
        ] {
            assert_eq!(parse_line(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_samples_follow_the_unit_and_the_level() {
        let all = sample_lines(&query(), 1_000_000);
        assert!(all.len() > 10);
        assert!(all.windows(2).all(|w| w[0].time_ms <= w[1].time_ms));
        let errors = sample_lines(
            &LogQuery {
                unit: Some("backup.service".into()),
                level: LogLevel::Error,
                ..query()
            },
            1_000_000,
        );
        assert!(!errors.is_empty());
        assert!(errors
            .iter()
            .all(|l| l.source == "backup.service" && l.level <= 3));
    }
}
