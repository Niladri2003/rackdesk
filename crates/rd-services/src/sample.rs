//! Sample services, for demo mode and for work on the UI on a machine
//! without systemd. They match the sample files of demo mode.

use rd_api::{ServiceDetails, ServiceState, ServiceUnit};

/// Name, description, state, sub state, unit file state, main process id,
/// memory in bytes.
type Row = (
    &'static str,
    &'static str,
    ServiceState,
    &'static str,
    &'static str,
    u32,
    u64,
);

const ROWS: &[Row] = &[
    (
        "app.service",
        "Example app",
        ServiceState::Active,
        "running",
        "enabled",
        1420,
        86 << 20,
    ),
    (
        "backup.service",
        "Nightly backup of /srv",
        ServiceState::Failed,
        "failed",
        "static",
        0,
        0,
    ),
    (
        "certbot.service",
        "Renew the HTTPS certificate",
        ServiceState::Inactive,
        "dead",
        "static",
        0,
        0,
    ),
    (
        "cron.service",
        "Regular background program processing daemon",
        ServiceState::Active,
        "running",
        "enabled",
        611,
        2 << 20,
    ),
    (
        "nginx.service",
        "A high performance web server and a reverse proxy server",
        ServiceState::Active,
        "running",
        "enabled",
        812,
        7 << 20,
    ),
    (
        "postgresql.service",
        "PostgreSQL database server",
        ServiceState::Active,
        "running",
        "enabled",
        934,
        142 << 20,
    ),
    (
        "rsync.service",
        "Fast remote file copy program daemon",
        ServiceState::Inactive,
        "dead",
        "disabled",
        0,
        0,
    ),
    (
        "ssh.service",
        "OpenBSD Secure Shell server",
        ServiceState::Active,
        "running",
        "enabled",
        702,
        5 << 20,
    ),
    (
        "systemd-journald.service",
        "Journal Service",
        ServiceState::Active,
        "running",
        "static",
        288,
        18 << 20,
    ),
    (
        "unattended-upgrades.service",
        "Unattended Upgrades Shutdown",
        ServiceState::Active,
        "running",
        "enabled",
        745,
        11 << 20,
    ),
];

/// The start time of every running sample: 2026-11-12 09:00:00 UTC.
const SINCE: i64 = 1_794_474_000;

fn unit(row: &Row) -> ServiceUnit {
    ServiceUnit {
        name: row.0.to_owned(),
        description: row.1.to_owned(),
        state: row.2,
        sub: row.3.to_owned(),
        enabled: row.4.to_owned(),
        system: false,
    }
}

pub(crate) fn units() -> Vec<ServiceUnit> {
    ROWS.iter().map(unit).collect()
}

pub(crate) fn details(name: &str) -> Option<ServiceDetails> {
    let row = ROWS.iter().find(|row| row.0 == name)?;
    let running = row.5 != 0;
    Some(ServiceDetails {
        unit: crate::grouped(unit(row)),
        main_pid: running.then_some(row.5),
        memory_bytes: running.then_some(row.6),
        active_since: running.then_some(SINCE),
        unit_file: Some(format!("/etc/systemd/system/{name}")),
        result: if row.2 == ServiceState::Failed {
            "exit-code"
        } else {
            "success"
        }
        .to_owned(),
        restarts: Some(0),
    })
}
