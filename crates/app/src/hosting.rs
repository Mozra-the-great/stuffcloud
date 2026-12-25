//! The files of hosted sites in the running app (H-05, ADR 0057): the open store, how much may go on at once, and what an
//! error of the store means for a client.
//!
//! - **Without `STUFFCLOUD_SITES_DIR` hosting is off**: nobody can make a site or send files, and the answer says so.
//!   Everything else works, also what takes a site away.
//! - The store is opened by [`crate::site_work`], and nothing waits for it: a start with many files would take long. Until it
//!   is open, and when that fails, what needs it is answered with 503. It is tried again every minute, so a disk that is
//!   mounted late needs no restart.
//! - **What one account can hold is bounded** ([`UploadLimits`], [`MAX_CALLS`], [`CopyLimits`]). A place belongs to the work and not to the
//!   request, because a call of the store goes on when nobody waits for it any more.
//! - Only this process touches the store, and only [`crate::site_work`] deletes sites in it, one after the other.
//! - An error of the store may have the name of a file in it. The log gets its sentence ([`StorageError`]'s `Display`), which
//!   has none, never its `Debug`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use stuffcloud_core::settings::Quotas;
use stuffcloud_core::throttle::Pace;
use stuffcloud_db::{SiteUsage, UsageChange};
use stuffcloud_storage::{
    Changed, DEFAULT_GRACE, FsStorage, LimitKind, Limits, StorageBackend, StorageError, Usage,
};
use tokio::sync::Notify;

use crate::problem::{Problem, ProblemKind};
use crate::sampler::LogSampler;
use crate::tokens::TokenPaces;

/// How fast one account makes sites: 20 at once, then one a minute.
pub const CREATION_PACE: Pace = Pace {
    interval_ms: 60_000,
    burst: 20,
};

/// At most one log line in this time for what a client can make fail at will.
const LOG_INTERVAL: Duration = Duration::from_mins(1);

/// What uploads may take while they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadLimits {
    /// How many run at once.
    pub total: usize,
    /// How many of them for one account.
    pub per_account: usize,
    /// How long one waits for the next bytes.
    pub idle: Duration,
    /// How long one takes in all.
    pub longest: Duration,
}

impl Default for UploadLimits {
    fn default() -> Self {
        Self {
            total: 32,
            per_account: 4,
            idle: Duration::from_secs(30),
            longest: Duration::from_hours(1),
        }
    }
}

/// How many requests use the store at once for something else than an upload: to list files, to remove one, to start a
/// version, to publish one. Each can go through a whole site and has a thread of the pool that the database needs too, so
/// with those of the uploads they have to stay far below what the pool has (512).
pub const MAX_CALLS: usize = 16;

/// How many of them for one account.
pub const MAX_CALLS_PER_ACCOUNT: usize = 4;

/// What copies of accounts with the files of their sites may take while they are sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyLimits {
    /// How many are sent at once.
    pub total: usize,
    /// How many of them for one account.
    pub per_account: usize,
    /// How long the client may take nothing.
    pub stalled: Duration,
    /// How long a client may be slower than [`CopyLimits::bytes_per_second`].
    pub grace: Duration,
    /// How much a client has to take in a second, on average over the time that the copy waited for it.
    pub bytes_per_second: u64,
    /// How large the directory of one archive may become. It is in memory until the end. This depends on the account alone, so
    /// what does not fit today does not fit tomorrow.
    pub directory_bytes: usize,
    /// The memory of all copies together: their directories, and the lists of the files they are sending.
    pub memory_bytes: usize,
    /// How long a copy waits before it looks again at a site that is changing.
    pub pause: Duration,
}

impl Default for CopyLimits {
    fn default() -> Self {
        Self {
            total: 16,
            per_account: 1,
            stalled: Duration::from_secs(30),
            grace: Duration::from_mins(5),
            bytes_per_second: 64 * 1024,
            directory_bytes: 32 * 1024 * 1024,
            memory_bytes: 128 * 1024 * 1024,
            pause: Duration::from_millis(250),
        }
    }
}

impl CopyLimits {
    /// Whether a client that took `bytes`, and that the copy waited for this long, holds its place for too long. The time that the
    /// server needed itself does not count.
    #[must_use]
    pub fn too_slow(&self, waited: Duration, bytes: u64) -> bool {
        let fair = bytes.checked_div(self.bytes_per_second).unwrap_or(u64::MAX);
        waited > self.grace.saturating_add(Duration::from_secs(fair))
    }
}

/// The open store.
pub struct Store {
    backend: Arc<dyn StorageBackend>,
    /// The publishes that could be neither undone nor finished, a line for the operator for each.
    unsettled: Box<dyn Fn() -> Vec<String> + Send + Sync>,
}

impl Store {
    /// A store of any kind, for tests.
    #[must_use]
    pub fn new(
        backend: Arc<dyn StorageBackend>,
        unsettled: impl Fn() -> Vec<String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            backend,
            unsettled: Box::new(unsettled),
        }
    }

    /// Opens the directory `root`.
    ///
    /// # Errors
    ///
    /// As [`FsStorage::open`].
    pub async fn open(root: PathBuf) -> Result<Self, StorageError> {
        let files = Arc::new(FsStorage::open(root, DEFAULT_GRACE).await?);
        if !files.replaces_in_one_step() {
            tracing::warn!(
                target: "stuffcloud::hosting",
                "the file system of STUFFCLOUD_SITES_DIR cannot swap two directories: whenever a new version of a site goes online the site is missing for a moment"
            );
        }
        let list = Arc::clone(&files);
        Ok(Self::new(files, move || {
            list.unsettled()
                .iter()
                .map(|entry| format!("{entry:?}"))
                .collect()
        }))
    }

    /// The files.
    #[must_use]
    pub fn files(&self) -> &dyn StorageBackend {
        &*self.backend
    }

    /// The interrupted publishes that need the operator.
    #[must_use]
    pub fn unsettled(&self) -> Vec<String> {
        (self.unsettled)()
    }
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Store")
    }
}

/// Hosting as this process does it.
#[derive(Debug)]
pub struct Hosting {
    directory: Option<PathBuf>,
    store: OnceLock<Store>,
    uploads: UploadLimits,
    /// The uploads that run.
    uploading: Arc<Places>,
    /// The other calls of the store that run.
    calling: Arc<Places>,
    copies: CopyLimits,
    /// The copies with files that are being sent.
    copying: Arc<Places>,
    /// The memory they take ([`CopyLimits::memory_bytes`]).
    copy_memory: Arc<AtomicUsize>,
    /// The sites a task is publishing at this moment.
    publishing: Mutex<BTreeSet<i64>>,
    creations: TokenPaces,
    files_to_remove: Notify,
    failures: LogSampler,
    left_out: LogSampler,
}

impl Default for Hosting {
    fn default() -> Self {
        Self::new(None)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Both hold plain numbers; a panic elsewhere cannot leave them half written.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hosting {
    /// Hosting with the files in `directory`, which is not opened yet; `None`: off.
    #[must_use]
    pub fn new(directory: Option<PathBuf>) -> Self {
        Self {
            directory,
            store: OnceLock::new(),
            uploads: UploadLimits::default(),
            uploading: Arc::default(),
            calling: Arc::default(),
            copies: CopyLimits::default(),
            copying: Arc::default(),
            copy_memory: Arc::default(),
            publishing: Mutex::default(),
            creations: TokenPaces::new(CREATION_PACE),
            files_to_remove: Notify::new(),
            failures: LogSampler::new(LOG_INTERVAL),
            left_out: LogSampler::new(LOG_INTERVAL),
        }
    }

    /// The same with other limits for uploads.
    #[must_use]
    pub const fn with_upload_limits(mut self, uploads: UploadLimits) -> Self {
        self.uploads = uploads;
        self
    }

    /// The limits for uploads.
    #[must_use]
    pub const fn upload_limits(&self) -> UploadLimits {
        self.uploads
    }

    /// The same with other limits for copies of accounts.
    #[must_use]
    pub const fn with_copy_limits(mut self, copies: CopyLimits) -> Self {
        self.copies = copies;
        self
    }

    /// The limits for copies of accounts.
    #[must_use]
    pub const fn copy_limits(&self) -> CopyLimits {
        self.copies
    }

    /// Whether the operator wants hosting.
    #[must_use]
    pub const fn is_configured(&self) -> bool {
        self.directory.is_some()
    }

    /// The directory that is still to be opened.
    pub(crate) fn to_open(&self) -> Option<PathBuf> {
        self.directory
            .clone()
            .filter(|_directory| self.store.get().is_none())
    }

    /// Takes the open store into use. `false`: there is one already.
    pub fn put_store(&self, store: Store) -> bool {
        self.store.set(store).is_ok()
    }

    /// The store, if it is open.
    #[must_use]
    pub fn opened(&self) -> Option<&Store> {
        self.store.get()
    }

    /// The files, for a client.
    ///
    /// # Errors
    ///
    /// 409 (`hosting-not-configured`) when hosting is off, 503 (`storage-unavailable`) while the store is not open.
    pub fn files(&self) -> Result<&dyn StorageBackend, Problem> {
        match self.opened() {
            Some(store) => Ok(store.files()),
            None if self.is_configured() => Err(Problem::with_detail(
                ProblemKind::StorageUnavailable,
                "the storage of the sites is not open: the server has just started and is still looking through it, or cannot open it. It tries every minute, and the reason is in its log",
            )),
            None => Err(Problem::with_detail(
                ProblemKind::HostingNotConfigured,
                "this instance hosts no sites: its operator has not set STUFFCLOUD_SITES_DIR",
            )),
        }
    }

    /// Counts a site that the account is about to make.
    ///
    /// # Errors
    ///
    /// 429 when it made too many.
    pub(crate) fn admit_creation(&self, user_id: i64, now: i64) -> Result<(), Problem> {
        self.creations
            .admit(user_id, now)
            .map_err(Problem::site_rate)
    }

    /// Forgets the accounts that made no site for a while.
    pub(crate) fn sweep_creations(&self, now: i64) {
        let _idle = self.creations.sweep(now);
    }

    /// A place for an upload of the account, given back when it is dropped.
    ///
    /// # Errors
    ///
    /// 429 when too many run, of this account or in all.
    pub(crate) fn begin_upload(&self, user_id: i64) -> Result<Place, Problem> {
        let UploadLimits {
            total, per_account, ..
        } = self.uploads;
        self.uploading
            .take(user_id, (total, per_account), "uploads")
    }

    /// A place for a request of the account that uses the store and is no upload. It has to be dropped by whoever waits for the
    /// store to the end, never by the request.
    ///
    /// # Errors
    ///
    /// As [`Hosting::begin_upload`].
    pub(crate) fn begin_call(&self, user_id: i64) -> Result<Place, Problem> {
        self.calling.take(
            user_id,
            (MAX_CALLS, MAX_CALLS_PER_ACCOUNT),
            "requests for files",
        )
    }

    /// A place for a copy of the account with the files of its sites. Whoever sends it keeps it to the end.
    ///
    /// # Errors
    ///
    /// As [`Hosting::begin_upload`].
    pub(crate) fn begin_copy(&self, user_id: i64) -> Result<Place, Problem> {
        let CopyLimits {
            total, per_account, ..
        } = self.copies;
        self.copying
            .take(user_id, (total, per_account), "copies with files")
    }

    /// `bytes` of the memory that all copies share, until the answer is dropped. `None`: the others have taken too much of it.
    pub(crate) fn copy_memory(&self, bytes: usize) -> Option<Memory> {
        let most = self.copies.memory_bytes;
        self.copy_memory
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes).filter(|used| *used <= most)
            })
            .ok()
            .map(|_before| Memory {
                shared: Arc::clone(&self.copy_memory),
                bytes,
            })
    }

    /// The right to publish the site, for one task at a time. `None`: another one is at it.
    pub(crate) fn begin_publish(self: &Arc<Self>, site: i64) -> Option<PublishPlace> {
        lock(&self.publishing).insert(site).then(|| PublishPlace {
            hosting: Arc::clone(self),
            site,
        })
    }

    /// Says that files wait to be deleted.
    pub(crate) fn wake(&self) {
        self.files_to_remove.notify_one();
    }

    /// Waits until [`Hosting::wake`] was called since the last time.
    pub(crate) async fn woken(&self) {
        self.files_to_remove.notified().await;
    }

    /// Logs that a copy went on without a site that did not come to rest, at most once a minute.
    pub(crate) fn note_left_out(&self, publishing: bool) {
        if let Some(suppressed) = self.left_out.admit() {
            tracing::warn!(
                target: "stuffcloud::hosting",
                publishing,
                suppressed,
                "the copy of an account goes on without the files of a site: it kept changing, or a publish of it does not finish"
            );
        }
    }

    /// Logs that the store failed, at most once a minute.
    pub(crate) fn note_failure(&self, doing: &'static str, error: &StorageError) {
        if let Some(suppressed) = self.failures.admit() {
            tracing::error!(
                target: "stuffcloud::hosting",
                doing,
                error = %error,
                cause = cause(error).as_deref(),
                suppressed,
                "the storage of the sites failed"
            );
        }
    }
}

/// Memory that belongs to a copy ([`Hosting::copy_memory`]).
#[derive(Debug)]
pub(crate) struct Memory {
    shared: Arc<AtomicUsize>,
    bytes: usize,
}

impl Drop for Memory {
    fn drop(&mut self) {
        let _before = self.shared.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

/// What the operating system said, without the path that some errors carry.
fn cause(error: &StorageError) -> Option<String> {
    match error {
        StorageError::Io { source, .. } => Some(source.kind().to_string()),
        _ => None,
    }
}

/// What runs of one kind, by account.
#[derive(Debug, Default)]
struct Places {
    running: Mutex<BTreeMap<i64, usize>>,
}

impl Places {
    fn take(
        self: &Arc<Self>,
        user_id: i64,
        (total, per_account): (usize, usize),
        what: &str,
    ) -> Result<Place, Problem> {
        let mut running = lock(&self.running);
        let own = running.get(&user_id).copied().unwrap_or_default();
        let all: usize = running.values().sum();
        if own >= per_account {
            return Err(Problem::places(&format!(
                "{own} {what} of this account are running, and no more can at once"
            )));
        }
        if all >= total {
            return Err(Problem::places(&format!(
                "as many {what} are running as the server takes at once"
            )));
        }
        let _before = running.insert(user_id, own.saturating_add(1));
        drop(running);
        Ok(Place {
            places: Arc::clone(self),
            user_id,
        })
    }
}

/// See [`Hosting::begin_upload`], [`Hosting::begin_call`] and [`Hosting::begin_copy`].
#[derive(Debug)]
pub(crate) struct Place {
    places: Arc<Places>,
    user_id: i64,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut running = lock(&self.places.running);
        if let Some(own) = running.get_mut(&self.user_id) {
            *own = own.saturating_sub(1);
            if *own == 0 {
                let _none = running.remove(&self.user_id);
            }
        }
    }
}

/// See [`Hosting::begin_publish`].
#[derive(Debug)]
pub(crate) struct PublishPlace {
    hosting: Arc<Hosting>,
    site: i64,
}

impl Drop for PublishPlace {
    fn drop(&mut self) {
        let _was_there = lock(&self.hosting.publishing).remove(&self.site);
    }
}

/// The limits of one site.
#[must_use]
pub fn site_limits(quotas: &Quotas) -> Limits {
    Limits {
        bytes: quotas.site_bytes(),
        files: u64::from(quotas.site_files),
        folders: u64::from(quotas.site_folders),
    }
}

/// The numbers of the store as the database has them.
pub(crate) const fn noted(usage: Usage) -> SiteUsage {
    SiteUsage {
        bytes: usage.bytes,
        files: usage.files,
        folders: usage.folders,
    }
}

/// The difference that a change made.
pub(crate) fn difference(change: Changed) -> UsageChange {
    // No disk has more bytes than SQLite can count.
    let stored = |number: u64| i64::try_from(number).unwrap_or(i64::MAX);
    let step = |before: u64, after: u64| stored(after).saturating_sub(stored(before));
    let (before, after) = (change.before, change.after);
    UsageChange {
        bytes: step(before.bytes, after.bytes),
        files: step(before.files, after.files),
        folders: step(before.folders, after.folders),
    }
}

/// The answer to an error of the store. `limits` are those the call had.
pub(crate) fn storage_problem(error: &StorageError, limits: &Limits) -> Problem {
    let unavailable =
        |detail: &str| Problem::with_detail(ProblemKind::StorageUnavailable, detail.to_owned());
    match error {
        StorageError::DraftNotFound => Problem::with_detail(
            ProblemKind::Conflict,
            "the files of this version are not there any more: drop it and start a new one",
        ),
        StorageError::Collision { existing } => Problem::with_detail(
            ProblemKind::Conflict,
            format!(
                "the name collides with {existing:?}, which is there already: both are the same where upper and lower case are, or one is a file and the other a directory"
            ),
        ),
        StorageError::Limit(kind) => {
            let most = match kind {
                LimitKind::Bytes => limits.bytes,
                LimitKind::Files => limits.files,
                LimitKind::Folders => limits.folders,
            };
            Problem::with_detail(
                ProblemKind::LimitReached,
                format!("a site can have {most} {kind} at most"),
            )
        }
        StorageError::Full => unavailable("the storage of the sites is full"),
        _ => unavailable("the storage of the sites failed; the reason is in the log of the server"),
    }
}

#[cfg(test)]
#[path = "hosting_tests.rs"]
mod tests;
