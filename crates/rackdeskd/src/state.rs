//! State shared by every request: the account, the sessions and the limiters.

use crate::audit::AuditLog;
use crate::error::ApiErr;
use crate::files_write::Upload;
use crate::root::RootClient;
use crate::term::{TermMode, Terminals};
use rd_auth::limiter::{Limiter, Policy};
use rd_auth::session::SessionStore;
use rd_auth::totp::{Totp, Used};
use rd_auth::{CredentialStore, Credentials};
use rd_fs::Root;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{Mutex, Semaphore, SemaphorePermit};

/// How many password hashes run at once. One hash uses about 19 MiB of
/// memory, so this bounds the memory a burst of sign-in attempts can take.
const HASHES_AT_ONCE: usize = 2;
/// How many file searches run at once. A search can read many folders.
const SEARCHES_AT_ONCE: usize = 2;
/// How many reads of the services run at once. Each one starts a program.
const SERVICE_READS_AT_ONCE: usize = 2;
/// How many log streams are open at once. Each one holds a connection to
/// the root program and a `journalctl` process.
const LOG_STREAMS_AT_ONCE: usize = 6;
/// How many summaries of the journal are read at once. Each one reads up
/// to 20,000 lines.
const LOG_SUMMARIES_AT_ONCE: usize = 2;
/// How long a started setup of the second step waits for its first code.
pub const TOTP_SETUP_TIME: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
    /// The folder the file browser shows as "/".
    pub files_root: PathBuf,
    /// Who starts the shell of a terminal. `Off`: no terminal.
    pub terminal: TermMode,
    /// The socket of the root program. `None`: no action is done as root.
    pub root_socket: Option<PathBuf>,
    /// Where the Services app reads its units from.
    pub services: rd_services::Source,
    /// Largest file that can be uploaded, in bytes.
    pub max_upload_bytes: u64,
    /// True when browsers reach the server over HTTPS. The session cookie is
    /// then marked `Secure`.
    pub https: bool,
    /// True when a reverse proxy on the same machine or network forwards the
    /// requests. The client address is then read from `X-Forwarded-For`.
    pub behind_proxy: bool,
}

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

struct Inner {
    config: Config,
    store: CredentialStore,
    account: Mutex<Account>,
    pub sessions: SessionStore,
    pub ip_limiter: Limiter,
    pub account_limiter: Limiter,
    totp_limiter: Limiter,
    pending_totp: std::sync::Mutex<Option<PendingTotp>>,
    hashing: Semaphore,
    files: Arc<Root>,
    searches: Semaphore,
    service_reads: Semaphore,
    log_streams: Arc<Semaphore>,
    log_summaries: Semaphore,
    audit: AuditLog,
    root: Option<RootClient>,
    terminals: Terminals,
    /// Uploads in progress, by id.
    uploads: std::sync::Mutex<HashMap<String, Upload>>,
    /// Checked when the username is unknown, so that case takes as long as a
    /// wrong password.
    dummy_hash: String,
}

struct PendingTotp {
    secret: String,
    session: String,
    started: Instant,
}

struct Account {
    creds: Credentials,
    stamp: Option<FileStamp>,
}

/// Identifies one version of the credentials file. It changes when another
/// process, such as `rackdeskd reset-password`, replaces the file.
#[derive(PartialEq, Eq, Clone, Copy)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
    inode: u64,
}

impl FileStamp {
    async fn read(path: &std::path::Path) -> Option<Self> {
        let meta = tokio::fs::metadata(path).await.ok()?;
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(&meta);
        #[cfg(not(unix))]
        let inode = 0;
        Some(Self {
            modified: meta.modified().ok(),
            len: meta.len(),
            inode,
        })
    }
}

impl AppState {
    /// `creds` is the account as loaded at start-up. `files` is the opened
    /// files root.
    pub async fn new(
        config: Config,
        creds: Credentials,
        files: Root,
    ) -> Result<Self, rd_auth::AuthError> {
        let store = CredentialStore::new(&config.data_dir);
        let audit = AuditLog::open(&config.data_dir)
            .map_err(|e| rd_auth::AuthError::Store(format!("audit log: {e}")))?;
        let stamp = FileStamp::read(store.path()).await;
        let dummy_hash = rd_auth::hash_password(&rd_auth::generate_password()?)?;
        let root = config.root_socket.clone().map(RootClient::new);
        Ok(Self(Arc::new(Inner {
            config,
            store,
            account: Mutex::new(Account { creds, stamp }),
            sessions: SessionStore::default(),
            ip_limiter: Limiter::new(Policy::PER_IP),
            account_limiter: Limiter::new(Policy::PER_ACCOUNT),
            totp_limiter: Limiter::new(Policy::PER_ACCOUNT_CODE),
            pending_totp: std::sync::Mutex::new(None),
            hashing: Semaphore::new(HASHES_AT_ONCE),
            files: Arc::new(files),
            searches: Semaphore::new(SEARCHES_AT_ONCE),
            service_reads: Semaphore::new(SERVICE_READS_AT_ONCE),
            log_streams: Arc::new(Semaphore::new(LOG_STREAMS_AT_ONCE)),
            log_summaries: Semaphore::new(LOG_SUMMARIES_AT_ONCE),
            audit,
            root,
            terminals: Terminals::default(),
            uploads: std::sync::Mutex::new(HashMap::new()),
            dummy_hash,
        })))
    }

    pub fn config(&self) -> &Config {
        &self.0.config
    }

    /// The folder tree the file browser may read.
    pub fn files(&self) -> Arc<Root> {
        Arc::clone(&self.0.files)
    }

    /// Waits for a free search slot.
    pub async fn search_permit(&self) -> Result<SemaphorePermit<'_>, ApiErr> {
        self.0.searches.acquire().await.map_err(ApiErr::internal)
    }

    /// Waits for a free slot to read the services.
    pub async fn services_permit(&self) -> Result<SemaphorePermit<'_>, ApiErr> {
        self.0
            .service_reads
            .acquire()
            .await
            .map_err(ApiErr::internal)
    }

    /// Waits for a free slot to read a summary of the journal.
    pub async fn log_summary_permit(&self) -> Result<SemaphorePermit<'_>, ApiErr> {
        self.0
            .log_summaries
            .acquire()
            .await
            .map_err(ApiErr::internal)
    }

    /// Takes a place for a log stream. `None` if all places are in use. The
    /// place is free again when the permit is dropped.
    pub fn log_stream_permit(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        Arc::clone(&self.0.log_streams).try_acquire_owned().ok()
    }

    /// The root program, if this server has one.
    pub fn root(&self) -> Option<&RootClient> {
        self.0.root.as_ref()
    }

    /// The running shells of the terminal app.
    pub fn terminals(&self) -> &Terminals {
        &self.0.terminals
    }

    pub fn audit(&self) -> &AuditLog {
        &self.0.audit
    }

    fn uploads(&self) -> std::sync::MutexGuard<'_, HashMap<String, Upload>> {
        // Every change to the map is 1 insert or remove, so it stays valid
        // if a thread panics while it holds the lock.
        self.0.uploads.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Records a new upload. False if `max` uploads are in progress.
    pub fn add_upload(&self, id: &str, upload: Upload, max: usize) -> bool {
        let mut uploads = self.uploads();
        if uploads.len() >= max {
            return false;
        }
        uploads.insert(id.to_owned(), upload);
        true
    }

    /// Returns an upload and notes that it was used now.
    pub fn touch_upload(&self, id: &str) -> Option<Upload> {
        let mut uploads = self.uploads();
        let upload = uploads.get_mut(id)?;
        upload.used(Instant::now());
        Some(upload.clone())
    }

    pub fn remove_upload(&self, id: &str) -> Option<Upload> {
        self.uploads().remove(id)
    }

    /// Removes and returns the uploads that were not used for `idle`.
    pub fn take_stale_uploads(&self, idle: Duration) -> Vec<Upload> {
        let now = Instant::now();
        let mut uploads = self.uploads();
        let stale: Vec<String> = uploads
            .iter()
            .filter(|(_, u)| u.idle_since(now) >= idle)
            .map(|(id, _)| id.clone())
            .collect();
        stale.iter().filter_map(|id| uploads.remove(id)).collect()
    }

    pub fn sessions(&self) -> &SessionStore {
        &self.0.sessions
    }

    pub fn ip_limiter(&self) -> &Limiter {
        &self.0.ip_limiter
    }

    pub fn account_limiter(&self) -> &Limiter {
        &self.0.account_limiter
    }

    /// Counts wrong codes of the second step, per account.
    pub fn totp_limiter(&self) -> &Limiter {
        &self.0.totp_limiter
    }

    /// The current account. If the credentials file was replaced since the
    /// last call, it is loaded again, and a changed password ends every
    /// session.
    pub async fn credentials(&self) -> Result<Credentials, ApiErr> {
        let mut account = self.0.account.lock().await;
        let stamp = FileStamp::read(self.0.store.path()).await;
        if stamp.is_some() && stamp != account.stamp {
            let store = CredentialStore::new(&self.0.config.data_dir);
            let loaded = tokio::task::spawn_blocking(move || store.load())
                .await
                .map_err(ApiErr::internal)?
                .map_err(ApiErr::internal)?;
            if let Some(creds) = loaded {
                if creds.password_hash != account.creds.password_hash {
                    self.0.sessions.revoke_all();
                    self.0.terminals.stop(None);
                    tracing::info!("the credentials file changed; all sessions were ended");
                }
                account.creds = creds;
                account.stamp = stamp;
            }
        }
        Ok(account.creds.clone())
    }

    /// Changes the account and saves it. `change` gets a copy of the
    /// credentials. When it returns `None`, nothing is saved. The account
    /// lock is held from the read to the save, so 2 requests can't both act
    /// on the same old state.
    async fn update_account<T>(
        &self,
        change: impl FnOnce(&mut Credentials) -> Option<T>,
    ) -> Result<Option<(T, Credentials)>, ApiErr> {
        let mut account = self.0.account.lock().await;
        let mut creds = account.creds.clone();
        let Some(result) = change(&mut creds) else {
            return Ok(None);
        };
        let store = CredentialStore::new(&self.0.config.data_dir);
        let to_save = creds.clone();
        tokio::task::spawn_blocking(move || store.save(&to_save))
            .await
            .map_err(ApiErr::internal)?
            .map_err(ApiErr::internal)?;
        account.stamp = FileStamp::read(self.0.store.path()).await;
        account.creds = creds.clone();
        Ok(Some((result, creds)))
    }

    /// Stores a new password hash and clears the "must change" flag.
    pub async fn set_password_hash(&self, password_hash: String) -> Result<Credentials, ApiErr> {
        let saved = self
            .update_account(|creds| {
                creds.password_hash = password_hash;
                creds.must_change_password = false;
                Some(())
            })
            .await?;
        saved
            .map(|((), creds)| creds)
            .ok_or_else(|| ApiErr::internal("the account was not saved"))
    }

    /// Stores a new username for the account.
    pub async fn set_username(&self, username: String) -> Result<Credentials, ApiErr> {
        let saved = self
            .update_account(|creds| {
                creds.username = username;
                Some(())
            })
            .await?;
        saved
            .map(|((), creds)| creds)
            .ok_or_else(|| ApiErr::internal("the account was not saved"))
    }

    /// Checks a code of the second step and marks it as used: the step of
    /// a code of the app is stored, and a recovery code is removed. `None`
    /// for a wrong code, and when the second step is off.
    ///
    /// The check and the save happen under the account lock, so 2 requests
    /// with the same code can't both pass.
    pub async fn use_second_step(&self, code: &str, now_unix: u64) -> Result<Option<Used>, ApiErr> {
        let used = self
            .update_account(|creds| creds.totp.as_mut()?.check(code, now_unix))
            .await?;
        Ok(used.map(|(used, _)| used))
    }

    /// Turns the second step on with `secret`, if `code` is a right code for
    /// it. Returns the recovery codes for the person. `None` for a wrong
    /// code, and when the second step is on already.
    pub async fn enable_totp(
        &self,
        secret: String,
        code: &str,
        now_unix: u64,
    ) -> Result<Option<Vec<String>>, ApiErr> {
        let (plain, hashes) = rd_auth::totp::generate_recovery_codes().map_err(ApiErr::internal)?;
        let saved = self
            .update_account(|creds| {
                if creds.totp.is_some() {
                    return None;
                }
                // The step of this code is stored, so the same code can't
                // be used again for a sign-in.
                let last_step = rd_auth::totp::verify(&secret, code.trim(), now_unix, 0)?;
                creds.totp = Some(Totp {
                    secret,
                    last_step,
                    recovery: hashes,
                });
                Some(())
            })
            .await?;
        Ok(saved.map(|_| plain))
    }

    /// Turns the second step off, if `code` is a right code. False for a
    /// wrong code, and when it is off already.
    pub async fn disable_totp(&self, code: &str, now_unix: u64) -> Result<bool, ApiErr> {
        let saved = self
            .update_account(|creds| {
                creds.totp.as_mut()?.check(code, now_unix)?;
                creds.totp = None;
                Some(())
            })
            .await?;
        Ok(saved.is_some())
    }

    /// Keeps the secret of a setup that was started, until its first code
    /// is checked. There is 1 at a time: a new setup replaces the old one.
    pub fn start_totp_setup(&self, session: &str, secret: &str, now: Instant) {
        *self.pending_totp() = Some(PendingTotp {
            secret: secret.to_owned(),
            session: session.to_owned(),
            started: now,
        });
    }

    /// The secret of the setup that this session started, if it is not
    /// older than [`TOTP_SETUP_TIME`].
    pub fn totp_setup(&self, session: &str, now: Instant) -> Option<String> {
        let mut pending = self.pending_totp();
        if pending
            .as_ref()
            .is_some_and(|p| now.saturating_duration_since(p.started) > TOTP_SETUP_TIME)
        {
            *pending = None;
        }
        pending
            .as_ref()
            .filter(|p| p.session == session)
            .map(|p| p.secret.clone())
    }

    pub fn end_totp_setup(&self) {
        *self.pending_totp() = None;
    }

    fn pending_totp(&self) -> std::sync::MutexGuard<'_, Option<PendingTotp>> {
        // Every change replaces the whole value, so it stays valid if a
        // thread panics while it holds the lock.
        self.0
            .pending_totp
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Checks a password against a hash, off the async runtime. With `None`
    /// it does the same amount of work and returns false.
    pub async fn verify_password(
        &self,
        password: String,
        hash: Option<String>,
    ) -> Result<bool, ApiErr> {
        let known = hash.is_some();
        let hash = hash.unwrap_or_else(|| self.0.dummy_hash.clone());
        let _permit = self.0.hashing.acquire().await.map_err(ApiErr::internal)?;
        let ok = tokio::task::spawn_blocking(move || rd_auth::verify_password(&password, &hash))
            .await
            .map_err(ApiErr::internal)?;
        Ok(ok && known)
    }

    /// Hashes a new password, off the async runtime.
    pub async fn hash_password(&self, password: String) -> Result<String, ApiErr> {
        let _permit = self.0.hashing.acquire().await.map_err(ApiErr::internal)?;
        tokio::task::spawn_blocking(move || rd_auth::hash_password(&password))
            .await
            .map_err(ApiErr::internal)?
            .map_err(ApiErr::internal)
    }
}
