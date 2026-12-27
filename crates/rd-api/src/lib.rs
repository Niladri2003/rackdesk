//! The API contract between `rackdeskd` and the web UI.
//!
//! Every type here derives `TS`. Running `cargo test -p rd-api` regenerates
//! `web/src/api/generated/*.ts`, so the frontend can't drift from the server.
//! No I/O and no logic beyond small helpers.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

// ---------- Files ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum EntryKind {
    Dir,
    File,
    Symlink,
    Other,
}

/// One row in a directory listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DirEntry {
    pub name: String,
    pub kind: EntryKind,
    /// Bytes. Sent as a number; JS loses precision only above 8 PiB.
    #[ts(type = "number")]
    pub size: u64,
    /// Unix seconds, if the filesystem reports it.
    #[ts(type = "number | null")]
    pub modified: Option<i64>,
    /// Permission bits, e.g. 0o755 (Unix only).
    pub mode: Option<u32>,
    /// For a symlink: the kind of the entry it points to. `None` for other
    /// kinds, for a broken link, and for a link that leaves the files root.
    pub target: Option<EntryKind>,
}

/// The column a listing is sorted by. Folders always come before files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
}

/// A page of a directory listing. Large folders are paged, never sent whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DirListing {
    /// Path relative to the files root, always starting with "/".
    pub path: String,
    pub entries: Vec<DirEntry>,
    /// Total number of entries in the folder (for "100,000 items" and scrollbars).
    pub total: u32,
    pub offset: u32,
}

/// What to do when the target name of a copy, move, upload or restore is
/// already in use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Conflict {
    /// Refuse with the error code `already_exists`.
    #[default]
    Fail,
    /// Remove what is there and take its place.
    Replace,
    /// Keep what is there and use a free name, such as "notes (1).txt".
    KeepBoth,
}

/// Body of `POST /api/v1/fs/mkdir`, `/fs/delete` and `/fs/trash`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PathRequest {
    pub path: String,
}

/// Body of `POST /api/v1/fs/rename` (also used to move) and `/fs/copy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TransferRequest {
    pub from: String,
    /// The full target path, with the new name as its last part.
    pub to: String,
    #[serde(default)]
    pub conflict: Conflict,
}

/// The answer to a change that can end at another path than the one asked
/// for, because of [`Conflict::KeepBoth`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PathResult {
    pub path: String,
}

/// One entry in the trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TrashItem {
    /// The name inside the trash. It identifies the item.
    pub id: String,
    /// Where the entry was before it was moved to the trash.
    pub original_path: String,
    /// Unix seconds.
    #[ts(type = "number")]
    pub deleted_at: i64,
    pub entry: DirEntry,
}

/// Body of `POST /api/v1/fs/trash/restore` and `/fs/trash/delete`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TrashRequest {
    pub id: String,
    #[serde(default)]
    pub conflict: Conflict,
}

/// The answer to `PUT /api/v1/fs/file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SaveResult {
    /// The new version tag of the file. Send it as `If-Match` with the next
    /// save.
    pub etag: String,
}

/// Body of `POST /api/v1/fs/uploads`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UploadRequest {
    /// The folder that receives the file.
    pub dir: String,
    pub name: String,
    /// Full size of the file in bytes.
    #[ts(type = "number")]
    pub size: u64,
    #[serde(default)]
    pub conflict: Conflict,
}

/// The state of an upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UploadStatus {
    pub id: String,
    /// Bytes the server has. The next chunk must start here.
    #[ts(type = "number")]
    pub offset: u64,
    #[ts(type = "number")]
    pub size: u64,
    /// Set when the upload is complete: the path of the finished file.
    pub path: Option<String>,
}

/// An entry with its owner, for the properties dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct EntryDetails {
    pub entry: DirEntry,
    /// Numeric ids of the owner and the group (Unix only).
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    /// Their names, if the server knows them.
    pub owner: Option<String>,
    pub group: Option<String>,
    /// True if this server has a root program for actions that need root. The UI
    /// then offers to try a refused change again with `elevate`.
    pub can_elevate: bool,
}

/// Body of `POST /api/v1/fs/chmod`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ChmodRequest {
    pub path: String,
    /// The 9 plain permission bits, such as 0o644 (420 as a number).
    pub mode: u32,
    /// Do it through the root program.
    #[serde(default)]
    pub elevate: bool,
}

/// Body of `POST /api/v1/fs/chown`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ChownRequest {
    pub path: String,
    /// A user name or a numeric id. `None` leaves the owner as it is.
    pub owner: Option<String>,
    /// A group name or a numeric id. `None` leaves the group as it is.
    pub group: Option<String>,
    /// Do it through the root program.
    #[serde(default)]
    pub elevate: bool,
}

/// A filesystem, with its use. Shown in the sidebar of the file browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Disk {
    /// Where it is mounted, as a path beneath the files root.
    pub path: String,
    /// Bytes.
    #[ts(type = "number")]
    pub total: u64,
    /// Bytes that an unprivileged user can still write.
    #[ts(type = "number")]
    pub free: u64,
}

/// Starting points for the file browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Places {
    /// The home folder of the user that runs the server, if it is beneath
    /// the files root.
    pub home: Option<String>,
    pub disks: Vec<Disk>,
}

/// One file or folder found by a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SearchHit {
    /// The folder that holds the entry.
    pub dir: String,
    pub entry: DirEntry,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SearchResults {
    pub hits: Vec<SearchHit>,
    /// True if the search stopped at a limit (time, folders visited or
    /// number of hits) before it had walked the whole tree.
    pub truncated: bool,
}

// ---------- Apps and windows ----------
// Only built-in apps exist today. The other kinds are defined now so that
// adding terminal apps, web apps and streamed GUI apps does not change the
// shape of the API.

/// How an app runs. This decides which kind of window content shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum AppKind {
    /// A React app shipped inside the UI bundle (Files, Settings, ...).
    Builtin { component: String },
    /// A terminal program run in a terminal window, e.g. `btop`.
    Tui { command: Vec<String> },
    /// A web UI served by a local process and reverse-proxied into a window.
    Web { port: u16 },
    /// A desktop GUI app streamed into a window.
    Gui { command: Vec<String> },
}

/// What an app needs from the server. The app store hides or greys out apps
/// that don't fit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Requirements {
    #[ts(type = "number | null")]
    pub min_memory_bytes: Option<u64>,
    pub min_cpus: Option<u32>,
    pub gpu: GpuNeed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GpuNeed {
    #[default]
    None,
    Recommended,
    Required,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppManifest {
    /// Stable id, e.g. "files".
    pub id: String,
    pub name: String,
    /// Lucide icon name, or a URL for store apps.
    pub icon: String,
    #[serde(flatten)]
    pub kind: AppKind,
    #[serde(default)]
    pub requirements: Requirements,
}

// ---------- Session ----------

/// Body of `POST /api/v1/session`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    /// The code of the second step: 6 digits from the authenticator app, or
    /// a recovery code. Sent after the server answered `totp_required`.
    #[serde(default)]
    #[ts(optional)]
    pub code: Option<String>,
}

/// Body of `POST /api/v1/session/password`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

/// Body of `POST /api/v1/session/username`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ChangeUsernameRequest {
    pub username: String,
    pub current_password: String,
}

// `Debug` is written by hand for the 3 types above, so a password can't reach
// a log line through `{:?}`.
impl std::fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginRequest")
            .field("username", &self.username)
            .field("password", &"<hidden>")
            .field("code", &self.code.as_ref().map(|_| "<hidden>"))
            .finish()
    }
}

impl std::fmt::Debug for ChangePasswordRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangePasswordRequest")
            .field("current_password", &"<hidden>")
            .field("new_password", &"<hidden>")
            .finish()
    }
}

impl std::fmt::Debug for ChangeUsernameRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangeUsernameRequest")
            .field("username", &self.username)
            .field("current_password", &"<hidden>")
            .finish()
    }
}

/// Answer of `GET /api/v1/account/totp`: the state of the two-step sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TotpStatus {
    pub enabled: bool,
    /// Recovery codes that were not used yet. 0 while it is off.
    pub recovery_codes_left: u8,
}

/// Body of `POST /api/v1/account/totp/setup`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TotpSetupRequest {
    pub current_password: String,
}

/// Answer of `POST /api/v1/account/totp/setup`. Nothing is saved yet.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TotpSetup {
    /// The secret as base32 text, to type into an authenticator app.
    pub secret: String,
    /// The same secret as an `otpauth://` address, for the QR code.
    pub uri: String,
    /// The clock of the server, in Unix seconds. A code is refused when the
    /// clock is more than 30 s off.
    #[ts(type = "number")]
    pub server_time: u64,
}

/// Body of `POST /api/v1/account/totp/enable`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TotpEnableRequest {
    /// 6 digits from the authenticator app.
    pub code: String,
}

/// Answer of `POST /api/v1/account/totp/enable`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TotpEnabled {
    /// Shown once. Each code signs in once in place of a code of the app.
    pub recovery_codes: Vec<String>,
}

/// Body of `DELETE /api/v1/account/totp`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TotpDisableRequest {
    pub current_password: String,
    /// 6 digits from the authenticator app, or a recovery code.
    pub code: String,
}

// `Debug` is written by hand for the 5 types above that hold a password, a
// code or the secret, so none of them can reach a log line through `{:?}`.
macro_rules! hidden_debug {
    ($($name:ident),*) => {$(
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($name), " { <hidden> }"))
            }
        }
    )*};
}
hidden_debug!(
    TotpSetupRequest,
    TotpSetup,
    TotpEnableRequest,
    TotpEnabled,
    TotpDisableRequest
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SessionInfo {
    pub username: String,
    /// True until the generated initial password has been replaced.
    pub must_change_password: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ServerInfo {
    pub hostname: String,
    pub version: String,
    /// True if the terminal app can be used on this server.
    pub terminal: bool,
}

/// One line of the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AuditEntry {
    /// UTC, as "2026-11-17T10:00:00Z".
    pub time: String,
    pub user: String,
    pub ip: String,
    /// What was done, such as "fs.rename" or "session.sign_in".
    pub action: String,
    /// What it was done to.
    pub target: String,
    /// "ok", or the error code of a refused or failed request.
    pub result: String,
}

// ---------- Services ----------

/// The active state of a systemd unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ServiceState {
    Failed,
    Active,
    Activating,
    Deactivating,
    Reloading,
    Inactive,
    /// A state this version does not know, such as "maintenance".
    Other,
}

/// One service unit of systemd.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ServiceUnit {
    /// The unit name, such as "nginx.service".
    pub name: String,
    pub description: String,
    pub state: ServiceState,
    /// The detailed state from systemd, such as "running", "exited" or "dead".
    pub sub: String,
    /// The state of the unit file, such as "enabled", "disabled" or "static".
    /// Empty if systemd did not report one.
    pub enabled: String,
    /// True for a part of systemd or of the base system, such as
    /// "systemd-journald.service". The UI lists these apart, folded. A
    /// failed unit is never marked: it is always shown.
    pub system: bool,
}

/// Answer of `GET /api/v1/services`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ServiceList {
    /// Failed units first, then units that run, then the rest. Sorted by name
    /// inside each group.
    pub units: Vec<ServiceUnit>,
    /// True when the units are samples, as in demo mode.
    pub sample: bool,
    /// True if this server can start and stop services: it runs the root
    /// program.
    pub can_act: bool,
}

/// What can be done to a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
    /// Start the service when the server starts.
    Enable,
    /// Do not start the service when the server starts.
    Disable,
}

/// Body of `POST /api/v1/services/action`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ServiceActionRequest {
    /// The unit name, such as "nginx.service".
    pub name: String,
    pub action: ServiceAction,
}

/// Answer of `GET /api/v1/services/unit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ServiceDetails {
    pub unit: ServiceUnit,
    /// The id of the main process. `None` if the service has none now.
    pub main_pid: Option<u32>,
    /// Memory used by all processes of the service, in bytes.
    #[ts(type = "number | null")]
    pub memory_bytes: Option<u64>,
    /// When the service became active, in Unix seconds.
    #[ts(type = "number | null")]
    pub active_since: Option<i64>,
    /// The path of the unit file on the server.
    pub unit_file: Option<String>,
    /// How the last run ended, such as "success" or "exit-code".
    pub result: String,
    /// How many times systemd restarted the service.
    pub restarts: Option<u32>,
}

// ---------- Logs ----------

/// The least severe level of the log lines that are wanted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LogLevel {
    /// Errors and worse.
    Error,
    /// Warnings and worse.
    Warning,
    /// Everything but debug lines.
    #[default]
    Info,
    /// Every line.
    Debug,
}

/// Which lines of the system journal are wanted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct LogQuery {
    /// Only lines of this systemd unit, such as "nginx.service", or "kernel"
    /// for the lines of the kernel. `None`: every unit, and the kernel.
    pub unit: Option<String>,
    #[serde(default)]
    pub level: LogLevel,
    /// Only lines of the last this many seconds. `None`: no limit in time.
    pub since_secs: Option<u32>,
    /// At most this many of the newest lines are sent first.
    pub lines: u16,
    /// True to keep sending new lines as they are written.
    pub follow: bool,
    /// True to send the newest line first. A read that is stopped early
    /// then holds the newest lines. Not used together with `follow`.
    #[serde(default)]
    pub newest_first: bool,
}

/// One line of the system journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LogLine {
    /// When the line was written, in Unix milliseconds.
    #[ts(type = "number")]
    pub time_ms: i64,
    /// The unit that wrote it, such as "nginx.service". If the line has no
    /// unit: the name of the program, or "kernel".
    pub source: String,
    /// The syslog level: 0 (emergency) to 7 (debug). 3 is an error, 4 a
    /// warning, 6 the normal level.
    pub level: u8,
    pub message: String,
    /// The fold key: lines of 1 source and 1 level that say the same thing
    /// have the same key. It is a hash of the message without its
    /// addresses, ids and numbers.
    pub fold: String,
}

/// The errors and warnings of 1 part of the time range: 1 bar of the chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LogBucket {
    /// The start of this part, in Unix milliseconds.
    #[ts(type = "number")]
    pub start_ms: i64,
    pub errors: u32,
    pub warnings: u32,
}

/// The errors and warnings of 1 source in the time range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LogSourceSummary {
    /// As `LogLine::source`.
    pub source: String,
    /// Lines of level 3 and of more severe levels.
    pub errors: u32,
    /// Lines of level 4.
    pub warnings: u32,
    /// The most frequent message, by fold key: the text of its first line.
    pub top_message: String,
    /// How many lines have the fold key of that message.
    pub top_count: u32,
    /// The time of the first and of the last of those lines, in Unix
    /// milliseconds.
    #[ts(type = "number")]
    pub top_first_ms: i64,
    #[ts(type = "number")]
    pub top_last_ms: i64,
    /// The time of the newest error or warning, in Unix milliseconds.
    #[ts(type = "number")]
    pub last_ms: i64,
}

/// What went wrong in a time range: counts only, no log lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LogSummary {
    /// When the journal was read, in Unix milliseconds.
    #[ts(type = "number")]
    pub read_at_ms: i64,
    /// The time range that was asked for, in seconds.
    pub since_secs: u32,
    /// Set when the read stopped at its limit of lines or of time: the time
    /// of the oldest line that was counted, in Unix milliseconds. Older
    /// lines are not in the counts.
    #[ts(type = "number | null")]
    pub partial_since_ms: Option<i64>,
    /// The length of 1 bucket, in seconds.
    pub bucket_secs: u32,
    /// Oldest first. The last one ends at `read_at_ms`.
    pub buckets: Vec<LogBucket>,
    /// Sources with at least 1 error or warning. Most errors first, then
    /// most warnings.
    pub sources: Vec<LogSourceSummary>,
}

/// Every error the API returns has this shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApiError {
    /// Machine-readable, e.g. "not_found", "permission_denied", "unauthorized".
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_manifest_json_shape() {
        let m = AppManifest {
            id: "files".into(),
            name: "Files".into(),
            icon: "folder".into(),
            kind: AppKind::Builtin {
                component: "Files".into(),
            },
            requirements: Requirements::default(),
        };
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(v["kind"], "builtin");
        assert_eq!(v["component"], "Files");
        let back: AppManifest = serde_json::from_value(v).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn debug_output_hides_passwords() {
        let login = LoginRequest {
            username: "admin".into(),
            password: "secret-one".into(),
            code: Some("secret-code".into()),
        };
        let change = ChangePasswordRequest {
            current_password: "secret-two".into(),
            new_password: "secret-three".into(),
        };
        let rename = ChangeUsernameRequest {
            username: "admin".into(),
            current_password: "secret-four".into(),
        };
        let setup = TotpSetup {
            secret: "secret-five".into(),
            uri: "otpauth://totp/x?secret=secret-five".into(),
            server_time: 0,
        };
        let enabled = TotpEnabled {
            recovery_codes: vec!["secret-six".into()],
        };
        let disable = TotpDisableRequest {
            current_password: "secret-seven".into(),
            code: "secret-eight".into(),
        };
        let text = format!("{login:?} {change:?} {rename:?} {setup:?} {enabled:?} {disable:?}");
        assert!(text.contains("admin"));
        assert!(!text.contains("secret"));
    }
}
