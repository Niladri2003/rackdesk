//! Reads the systemd services of the server.
//!
//! It runs `systemctl` with fixed arguments and parses the text it prints
//! (docs/adr/0007-systemctl-for-services.md). Reading works as a user with
//! no special rights. [`act`] changes a service and needs root: only the
//! root program calls it.
//!
//! The only value from a request that reaches the command is a unit name.
//! [`check_name`] allows the characters of a systemd unit name and nothing
//! else, and the name is passed after `--`, so it can't be read as an option
//! or as a pattern (docs/security/SECURITY.md, V1).

mod sample;
mod systemctl;

use rd_api::{ServiceAction, ServiceDetails, ServiceState, ServiceUnit};
use std::collections::HashMap;
use systemctl::{Failure, ACTION_LIMIT, READ_LIMIT};

/// Most units in a list. A server has a few hundred at most.
const MAX_UNITS: usize = 5_000;
/// Longest unit name systemd accepts, in bytes.
const MAX_NAME_BYTES: usize = 255;

#[derive(Debug, thiserror::Error)]
pub enum ServicesError {
    #[error("This is not a valid service name.")]
    InvalidName,
    #[error("No service has this name.")]
    NotFound,
    /// `systemctl` is missing, failed, or took too long. The text is for the
    /// server log, not for the client.
    #[error("The server could not reach systemd.")]
    Unavailable(String),
    /// A stop or disable of a unit that RackDesk itself needs.
    #[error("RackDesk needs this service. It can't be stopped or disabled from here.")]
    Protected,
    /// `systemctl` ran the action and reported a failure. The text is for
    /// the server log.
    #[error("systemd could not do this. The state of the service shows why.")]
    ActionFailed(String),
}

impl From<Failure> for ServicesError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::NotRun(detail) | Failure::Exit(detail) => Self::Unavailable(detail),
        }
    }
}

impl ServicesError {
    /// The stable code that the UI matches on.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidName => "invalid_service_name",
            Self::NotFound => "no_such_service",
            Self::Unavailable(_) => "services_unavailable",
            Self::Protected => "service_protected",
            Self::ActionFailed(_) => "service_action_failed",
        }
    }
}

/// Where the services are read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The systemd of this machine.
    Systemd,
    /// A fixed list of sample units. Nothing is run.
    Sample,
}

impl Source {
    /// Every service unit, failed units first. It blocks while `systemctl`
    /// runs: call it off the async runtime.
    pub fn list(self) -> Result<Vec<ServiceUnit>, ServicesError> {
        match self {
            Self::Sample => Ok(sorted(sample::units())),
            Self::Systemd => {
                let units = systemctl::run(
                    &[
                        "list-units",
                        "--type=service",
                        "--all",
                        "--plain",
                        "--no-legend",
                        "--no-pager",
                    ],
                    READ_LIMIT,
                )?;
                // Without this list the units are still shown, with no
                // "enabled" column.
                let files = systemctl::run(
                    &[
                        "list-unit-files",
                        "--type=service",
                        "--plain",
                        "--no-legend",
                        "--no-pager",
                    ],
                    READ_LIMIT,
                )
                .unwrap_or_default();
                Ok(merge(&units, &files))
            }
        }
    }

    /// One unit in detail. `name` comes from a request.
    pub fn details(self, name: &str) -> Result<ServiceDetails, ServicesError> {
        check_name(name)?;
        match self {
            Self::Sample => sample::details(name).ok_or(ServicesError::NotFound),
            Self::Systemd => {
                let text = systemctl::run(
                    &[
                    "show",
                    "--no-pager",
                    "--property=Id,Description,LoadState,ActiveState,SubState,UnitFileState,MainPID,MemoryCurrent,ActiveEnterTimestamp,FragmentPath,Result,NRestarts",
                    "--",
                    name,
                ],
                    READ_LIMIT,
                )?;
                parse_show(&text).ok_or(ServicesError::NotFound)
            }
        }
    }
}

/// Accepts the name of 1 service unit, such as "nginx.service" or
/// "getty@tty1.service".
///
/// The allowed characters are those of a systemd unit name: ASCII letters,
/// digits and `: - _ . \ @`. So a name holds no space, no `/` and no pattern
/// character (`*`, `?`, `[`). A name that starts with `-` is refused too.
pub fn check_name(name: &str) -> Result<(), ServicesError> {
    let allowed = |c: u8| c.is_ascii_alphanumeric() || b":-_.\\@".contains(&c);
    let stem = name
        .strip_suffix(".service")
        .ok_or(ServicesError::InvalidName)?;
    if stem.is_empty()
        || name.len() > MAX_NAME_BYTES
        || name.starts_with('-')
        || !name.bytes().all(allowed)
    {
        return Err(ServicesError::InvalidName);
    }
    Ok(())
}

/// The units RackDesk itself runs as. Stopping one from the UI would end
/// the session that asked for it, with no way back in the browser.
const OWN_UNITS: [&str; 2] = ["rackdeskd.service", "rackdesk-root.service"];

/// Checks an action before it is run: the unit name, and the rule that the
/// units of RackDesk can't be stopped or disabled. A restart is allowed.
pub fn check_action(action: ServiceAction, name: &str) -> Result<(), ServicesError> {
    check_name(name)?;
    let ends_it = matches!(action, ServiceAction::Stop | ServiceAction::Disable);
    if ends_it && OWN_UNITS.contains(&name) {
        return Err(ServicesError::Protected);
    }
    Ok(())
}

/// Does 1 action on 1 service of this machine. It needs root. `name` comes
/// from a request and is checked here, whatever the caller checked before.
///
/// `start`, `stop` and `restart` return when systemd has done the job.
/// `enable` and `disable` change what happens at the next start of the
/// machine. They do not start or stop the service now.
pub fn act(action: ServiceAction, name: &str) -> Result<(), ServicesError> {
    check_action(action, name)?;
    let verb = match action {
        ServiceAction::Start => "start",
        ServiceAction::Stop => "stop",
        ServiceAction::Restart => "restart",
        ServiceAction::Enable => "enable",
        ServiceAction::Disable => "disable",
    };
    match systemctl::run(&[verb, "--no-pager", "--", name], ACTION_LIMIT) {
        Ok(_) => Ok(()),
        Err(Failure::Exit(detail)) => Err(ServicesError::ActionFailed(detail)),
        Err(Failure::NotRun(detail)) => Err(ServicesError::Unavailable(detail)),
    }
}

fn state_of(active: &str) -> ServiceState {
    match active {
        "failed" => ServiceState::Failed,
        "active" => ServiceState::Active,
        "activating" => ServiceState::Activating,
        "deactivating" => ServiceState::Deactivating,
        "reloading" => ServiceState::Reloading,
        "inactive" => ServiceState::Inactive,
        _ => ServiceState::Other,
    }
}

/// The place of a state in the list. Failed units come first: they are why
/// a person opens the list.
fn rank(state: ServiceState) -> u8 {
    match state {
        ServiceState::Failed => 0,
        ServiceState::Activating
        | ServiceState::Deactivating
        | ServiceState::Reloading
        | ServiceState::Other => 1,
        ServiceState::Active => 2,
        ServiceState::Inactive => 3,
    }
}

/// Names that start like this are parts of systemd or of the base system.
/// An admin does not manage them one by one.
const SYSTEM_PREFIXES: [&str; 18] = [
    "systemd-",
    "getty@",
    "getty-",
    "serial-getty@",
    "container-getty@",
    "console-getty",
    "autovt@",
    "user@",
    "user-runtime-dir@",
    "dbus",
    "initrd-",
    "emergency",
    "rescue",
    "modprobe@",
    "kmod",
    "debug-shell",
    "e2scrub",
    "plymouth",
];

/// Decides if a unit is listed under "system services".
///
/// The rule is a guess from 2 facts, not something systemd reports:
/// - A unit file state of "enabled" or "disabled" means the unit is made to
///   be turned on and off by an admin. Other states ("static", "masked",
///   "generated", none) mean other units start it.
/// - A name with one of the prefixes above is a part of the system even
///   when it can be enabled.
///
/// A failed unit is never a system unit here, so it is never folded away.
fn is_system(unit: &ServiceUnit) -> bool {
    if unit.state == ServiceState::Failed {
        return false;
    }
    let switchable = matches!(
        unit.enabled.as_str(),
        "enabled" | "disabled" | "enabled-runtime"
    );
    !switchable || SYSTEM_PREFIXES.iter().any(|p| unit.name.starts_with(p))
}

/// Sets the `system` mark of a unit.
pub(crate) fn grouped(mut unit: ServiceUnit) -> ServiceUnit {
    unit.system = is_system(&unit);
    unit
}

fn sorted(units: Vec<ServiceUnit>) -> Vec<ServiceUnit> {
    let mut units: Vec<ServiceUnit> = units.into_iter().map(grouped).collect();
    units.sort_by(|a, b| {
        rank(a.state)
            .cmp(&rank(b.state))
            .then_with(|| a.name.cmp(&b.name))
    });
    units
}

/// Splits off the first word of a line.
fn word(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    if line.is_empty() {
        return None;
    }
    let end = line.find(char::is_whitespace).unwrap_or(line.len());
    Some((&line[..end], &line[end..]))
}

/// One line of `systemctl list-units`: unit, load state, active state, sub
/// state, then the description with its spaces.
fn parse_unit_line(line: &str) -> Option<ServiceUnit> {
    let (mut name, mut rest) = word(line)?;
    // Some versions print a mark before a failed unit.
    if !name.ends_with(".service") {
        (name, rest) = word(rest)?;
    }
    let (load, rest) = word(rest)?;
    let (active, rest) = word(rest)?;
    let (sub, rest) = word(rest)?;
    // A unit that another unit names, with no unit file on the server.
    if !name.ends_with(".service") || load == "not-found" {
        return None;
    }
    Some(ServiceUnit {
        name: name.to_owned(),
        description: rest.trim().to_owned(),
        state: state_of(active),
        sub: sub.to_owned(),
        enabled: String::new(),
        system: false,
    })
}

/// Joins the output of `list-units` (units in memory, with their state) and
/// of `list-unit-files` (unit files on disk, with "enabled" or "disabled").
/// A unit file that is not in memory is an inactive service.
fn merge(units_text: &str, files_text: &str) -> Vec<ServiceUnit> {
    let mut files: HashMap<&str, &str> = HashMap::new();
    for line in files_text.lines() {
        if let Some((name, rest)) = word(line) {
            if let Some((state, _)) = word(rest) {
                files.insert(name, state);
            }
        }
    }
    let mut units: Vec<ServiceUnit> = units_text
        .lines()
        .filter_map(parse_unit_line)
        .take(MAX_UNITS)
        .collect();
    for unit in &mut units {
        // "getty@tty1.service" takes the state of its template,
        // "getty@.service".
        let template = unit
            .name
            .split_once('@')
            .map(|(prefix, _)| format!("{prefix}@.service"));
        let state = files
            .remove(unit.name.as_str())
            .or_else(|| template.and_then(|t| files.get(t.as_str()).copied()));
        unit.enabled = state.unwrap_or_default().to_owned();
    }
    let mut rest: Vec<(&str, &str)> = files
        .into_iter()
        // A template such as "getty@.service" is not a service that can run.
        .filter(|(name, _)| name.ends_with(".service") && !name.contains("@."))
        .collect();
    rest.sort_unstable();
    for (name, state) in rest {
        if units.len() >= MAX_UNITS {
            break;
        }
        // An alias has the state "alias" and points at a unit listed above.
        if state == "alias" {
            continue;
        }
        units.push(ServiceUnit {
            name: name.to_owned(),
            description: String::new(),
            state: ServiceState::Inactive,
            sub: "dead".to_owned(),
            enabled: state.to_owned(),
            system: false,
        });
    }
    sorted(units)
}

/// The `Key=Value` lines of `systemctl show`. `None` for a unit that does
/// not exist.
fn parse_show(text: &str) -> Option<ServiceDetails> {
    let fields: HashMap<&str, &str> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .collect();
    let get = |key: &str| fields.get(key).copied().unwrap_or_default();
    if get("Id").is_empty() || get("LoadState") == "not-found" {
        return None;
    }
    let path = get("FragmentPath");
    Some(ServiceDetails {
        unit: grouped(ServiceUnit {
            name: get("Id").to_owned(),
            description: get("Description").to_owned(),
            state: state_of(get("ActiveState")),
            sub: get("SubState").to_owned(),
            enabled: get("UnitFileState").to_owned(),
            system: false,
        }),
        // 0 means "no main process".
        main_pid: get("MainPID").parse().ok().filter(|pid| *pid != 0),
        // systemd prints "[not set]" for a service that does not run.
        memory_bytes: get("MemoryCurrent").parse().ok(),
        active_since: parse_timestamp(get("ActiveEnterTimestamp")),
        unit_file: (!path.is_empty()).then(|| path.to_owned()),
        result: get("Result").to_owned(),
        restarts: get("NRestarts").parse().ok(),
    })
}

/// Reads a time as `systemctl` prints it with `TZ=UTC`:
/// "Sat 2026-12-26 10:00:00 UTC". Returns Unix seconds.
fn parse_timestamp(text: &str) -> Option<i64> {
    let mut parts = text.split_whitespace();
    let (_day, date, time, zone) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if zone != "UTC" {
        return None;
    }
    let mut ymd = date.splitn(3, '-').map(|n| n.parse::<i64>().ok());
    let (year, month, day) = (ymd.next()??, ymd.next()??, ymd.next()??);
    let mut hms = time.splitn(3, ':').map(|n| n.parse::<i64>().ok());
    let (hour, minute, second) = (hms.next()??, hms.next()??, hms.next()??);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..=60).contains(&second)
        || !(1970..=9999).contains(&year)
    {
        return None;
    }
    // Days since 1970-01-01, counted in years that start in March, so the
    // leap day is the last day of a year.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_systemctl_could_read_as_something_else_is_refused() {
        for good in [
            "nginx.service",
            "getty@tty1.service",
            "systemd-fsck@dev-disk-by\\x2duuid-1234.service",
            "a:b_c.d.service",
        ] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        let long = format!("{}.service", "a".repeat(300));
        for bad in [
            "",
            ".service",
            "nginx",
            "nginx.timer",
            "--help.service",
            "-H=evil.service",
            "*.service",
            "ng?nx.service",
            "[a-z].service",
            "a b.service",
            "a/../b.service",
            "a\n.service",
            "a;reboot.service",
            "a$(id).service",
            "caf\u{e9}.service",
            long.as_str(),
        ] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }

    /// Output of systemd 252, shortened. The second line has the mark that
    /// some versions print before a failed unit.
    const UNITS: &str = "\
ssh.service                loaded    active   running OpenBSD Secure Shell server
* backup.service           loaded    failed   failed  Nightly backup of /srv
cron.service               loaded    active   running Regular background program processing daemon
getty@tty1.service         loaded    active   running Getty on tty1
apt-daily.service          loaded    inactive dead    Daily apt download activities
missing.service            not-found inactive dead    missing.service
nginx.service              loaded    activating start-pre A high performance web server
";
    const FILES: &str = "\
ssh.service        enabled   enabled
sshd.service       alias     -
backup.service     disabled  enabled
cron.service       enabled   enabled
getty@.service     enabled   enabled
apt-daily.service  static    -
nginx.service      enabled   enabled
rsync.service      disabled  enabled
";

    #[test]
    fn the_list_has_failed_units_first_and_units_that_are_only_on_disk() {
        let units = merge(UNITS, FILES);
        let names: Vec<&str> = units.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "backup.service",
                "nginx.service",
                "cron.service",
                "getty@tty1.service",
                "ssh.service",
                "apt-daily.service",
                "rsync.service",
            ]
        );
        let backup = &units[0];
        assert_eq!(backup.state, ServiceState::Failed);
        assert_eq!(backup.description, "Nightly backup of /srv");
        assert_eq!(backup.enabled, "disabled");
        // A unit made from a template has the state of the template.
        assert_eq!(units[3].enabled, "enabled");
        assert_eq!(units[1].sub, "start-pre");
        // Parts of the system are marked, but never a failed unit.
        let system: Vec<&str> = units
            .iter()
            .filter(|u| u.system)
            .map(|u| u.name.as_str())
            .collect();
        assert_eq!(system, ["getty@tty1.service", "apt-daily.service"]);
        let rsync = &units[6];
        assert_eq!(
            (rsync.state, rsync.enabled.as_str()),
            (ServiceState::Inactive, "disabled")
        );
    }

    #[test]
    fn an_action_is_refused_before_any_program_starts() {
        use ServiceAction::*;
        // A bad name: the answer is about the name, so no `systemctl` ran.
        for action in [Start, Stop, Restart, Enable, Disable] {
            for bad in ["--now.service", "*.service", "a b.service", "nginx"] {
                assert!(
                    matches!(act(action, bad), Err(ServicesError::InvalidName)),
                    "{action:?} {bad}"
                );
            }
        }
        // The units of RackDesk can be restarted, not stopped or disabled.
        for own in OWN_UNITS {
            for action in [Stop, Disable] {
                assert!(matches!(act(action, own), Err(ServicesError::Protected)));
            }
            for action in [Start, Restart, Enable] {
                assert!(check_action(action, own).is_ok());
            }
        }
        assert!(check_action(Stop, "nginx.service").is_ok());
    }

    #[test]
    fn a_failed_unit_is_never_marked_as_a_system_unit() {
        let unit = |name: &str, state, enabled: &str| {
            grouped(ServiceUnit {
                name: name.into(),
                description: String::new(),
                state,
                sub: String::new(),
                enabled: enabled.into(),
                system: false,
            })
            .system
        };
        use ServiceState::*;
        assert!(unit("systemd-journald.service", Active, "static"));
        assert!(unit("systemd-timesyncd.service", Active, "enabled"));
        assert!(unit("certbot.service", Inactive, "static"));
        assert!(unit("old.service", Inactive, "masked"));
        assert!(!unit("nginx.service", Active, "enabled"));
        assert!(!unit("rsync.service", Inactive, "disabled"));
        assert!(!unit("systemd-journald.service", Failed, "static"));
        assert!(!unit("backup.service", Failed, ""));
    }

    #[test]
    fn show_output_becomes_details() {
        let text = "\
Id=nginx.service
Description=A web server = fast
LoadState=loaded
ActiveState=active
SubState=running
UnitFileState=enabled
MainPID=812
MemoryCurrent=7340032
ActiveEnterTimestamp=Sat 2026-12-26 10:00:00 UTC
FragmentPath=/lib/systemd/system/nginx.service
Result=success
NRestarts=2
";
        let details = parse_show(text).unwrap();
        assert_eq!(details.unit.description, "A web server = fast");
        assert_eq!(details.main_pid, Some(812));
        assert_eq!(details.memory_bytes, Some(7_340_032));
        assert_eq!(details.active_since, Some(1_798_279_200));
        assert_eq!(details.restarts, Some(2));

        let stopped = "\
Id=app.service
LoadState=loaded
ActiveState=inactive
SubState=dead
MainPID=0
MemoryCurrent=[not set]
ActiveEnterTimestamp=
";
        let details = parse_show(stopped).unwrap();
        assert_eq!(
            (details.main_pid, details.memory_bytes, details.active_since),
            (None, None, None)
        );

        assert!(parse_show("Id=nope.service\nLoadState=not-found\n").is_none());
        assert!(parse_show("").is_none());
    }

    #[test]
    fn timestamps_are_read_as_utc_seconds() {
        assert_eq!(parse_timestamp("Thu 1970-01-01 00:00:00 UTC"), Some(0));
        assert_eq!(
            parse_timestamp("Tue 2024-02-29 23:59:59 UTC"),
            Some(1_709_251_199)
        );
        assert_eq!(
            parse_timestamp("Fri 2024-03-01 00:00:00 UTC"),
            Some(1_709_251_200)
        );
        // Another time zone is not guessed.
        assert_eq!(parse_timestamp("Fri 2024-03-01 00:00:00 CET"), None);
        assert_eq!(parse_timestamp("n/a"), None);
    }

    #[test]
    fn the_samples_are_valid_and_each_has_details() {
        let units = Source::Sample.list().unwrap();
        assert_eq!(units[0].state, ServiceState::Failed);
        for unit in &units {
            let details = Source::Sample.details(&unit.name).unwrap();
            assert_eq!(&details.unit, unit);
        }
        assert!(matches!(
            Source::Sample.details("nope.service"),
            Err(ServicesError::NotFound)
        ));
    }
}
