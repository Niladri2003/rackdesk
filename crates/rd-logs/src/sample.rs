//! Sample log lines, for demo mode and for work on the UI on a machine
//! without systemd. They match the sample services of `rd_services`.

use rd_api::{LogLevel, LogLine, LogQuery};

/// Seconds before "now", the source, the level and the message.
const ROWS: &[(i64, &str, u8, &str)] = &[
    (5400, "kernel", 6, "Linux version 6.1.0-28-amd64"),
    (5398, "systemd-journald.service", 6, "Journal started"),
    (5390, "ssh.service", 6, "Server listening on 0.0.0.0 port 22."),
    (5388, "cron.service", 6, "(CRON) INFO (pidfile fd = 3)"),
    (5380, "postgresql.service", 6, "database system is ready to accept connections"),
    (5376, "nginx.service", 6, "Started A high performance web server and a reverse proxy server."),
    (5370, "app.service", 6, "listening on 127.0.0.1:3000"),
    (4210, "ssh.service", 6, "Accepted publickey for admin from 203.0.113.7 port 51422"),
    (3605, "cron.service", 6, "(root) CMD (/usr/local/bin/backup.sh)"),
    (3604, "backup.service", 6, "Starting Nightly backup of /srv..."),
    (3603, "backup.service", 4, "backup.sh: /srv/app/uploads is larger than last night by 2.1 GB"),
    (3590, "backup.service", 3, "backup.sh: write /mnt/backup/srv.tar.gz: No space left on device"),
    (3590, "backup.service", 3, "backup.service: Main process exited, code=exited, status=1/FAILURE"),
    (3590, "backup.service", 4, "backup.service: Failed with result 'exit-code'."),
    (3200, "kernel", 4, "TCP: request_sock_TCP: Possible SYN flooding on port 443. Sending cookies."),
    (2400, "ssh.service", 4, "Failed password for invalid user oracle from 198.51.100.23 port 40112"),
    (2399, "ssh.service", 4, "Failed password for invalid user oracle from 198.51.100.23 port 40118"),
    (2380, "ssh.service", 4, "Failed password for invalid user oracle from 198.51.100.77 port 51200"),
    (2371, "ssh.service", 4, "Failed password for invalid user oracle from 198.51.100.77 port 51244"),
    (1800, "app.service", 4, "slow request: GET /api/report took 4.8 s"),
    (1500, "nginx.service", 3, "upstream timed out (110: Connection timed out) while reading response header from upstream, client: 198.51.100.24, upstream: \"http://127.0.0.1:3000/api/report\""),
    (1380, "nginx.service", 3, "upstream timed out (110: Connection timed out) while reading response header from upstream, client: 203.0.113.80, upstream: \"http://127.0.0.1:3000/api/report\""),
    (1260, "nginx.service", 3, "upstream timed out (110: Connection timed out) while reading response header from upstream, client: 198.51.100.24, upstream: \"http://127.0.0.1:3000/api/report\""),
    (1200, "postgresql.service", 6, "checkpoint complete: wrote 412 buffers (2.5%)"),
    // A message with HTML in it. The UI must show it as text.
    (900, "app.service", 4, "blocked request: GET /search?q=<img src=x onerror=alert(1)><b>bold</b>"),
    (600, "nginx.service", 3, "open() \"/srv/app/public/wp-login.php\" failed (2: No such file or directory)"),
    (300, "app.service", 6, "GET /api/status 200 3 ms"),
    (60, "unattended-upgrades.service", 6, "No packages found that can be upgraded unattended"),
    (5, "app.service", 6, "GET /api/status 200 2 ms"),
];

/// The sample lines that a query asks for, oldest first unless the query
/// asks for the newest first. `now_ms` is the
/// current time in Unix milliseconds. Nothing is run.
pub fn lines(query: &LogQuery, now_ms: i64) -> Vec<LogLine> {
    let max_level = match query.level {
        LogLevel::Error => 3,
        LogLevel::Warning => 4,
        LogLevel::Info => 6,
        LogLevel::Debug => 7,
    };
    let mut found: Vec<LogLine> = ROWS
        .iter()
        .filter(|row| row.2 <= max_level)
        .filter(|row| query.unit.as_deref().is_none_or(|unit| unit == row.1))
        .filter(|row| query.since_secs.is_none_or(|secs| row.0 <= i64::from(secs)))
        .map(|row| LogLine {
            time_ms: now_ms - row.0 * 1_000,
            source: row.1.to_owned(),
            level: row.2,
            message: row.3.to_owned(),
            fold: crate::fold_hash(row.3),
        })
        .collect();
    let keep = usize::from(query.lines);
    if found.len() > keep {
        found.drain(..found.len() - keep);
    }
    if query.newest_first {
        found.reverse();
    }
    found
}
