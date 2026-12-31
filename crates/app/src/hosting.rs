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
//! - **Room is kept on the disk** (`begin_room`): the database is often on the same one. What needs room is refused
//!   while less than the reserve would be left; what gives room back never is.
//! - Only this process touches the store, and only [`crate::site_work`] deletes sites in it, one after the other.
//! - An error of the store may have the name of a file in it. The log gets its sentence ([`StorageError`]'s `Display`), which
//!   has none, never its `Debug`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::settings::Quotas;
use stuffcloud_core::throttle::Pace;
use stuffcloud_db::{SiteFiles, SiteUsage, UsageChange};
use stuffcloud_storage::{
    Changed, DEFAULT_GRACE, Free, FsStorage, LimitKind, Limits, StorageBackend, StorageError,
    Usage, free_space,
};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};

use crate::held_time::{HeldTime, Holder};
use crate::problem::{Problem, ProblemKind};
use crate::sampler::LogSampler;
use crate::strangers::{Stranger, StrangerPlace, Strangers};
use crate::text_answers::{AnswerLimits, TextAnswers};
use crate::text_shares::{RENDERING_PERMITS, Room as TextRoom, Shares};
use crate::tokens::TokenPaces;

/// How fast one account makes sites: 20 at once, then one a minute.
pub const CREATION_PACE: Pace = Pace {
    interval_ms: 60_000,
    burst: 20,
    overdraft: 0,
};

/// How fast one account changes its sites and their versions, whatever the change: 300 at once, then two a minute (#503). Taking
/// a site offline, deleting it and dropping a version never count: whoever wants something gone must not wait because
/// somebody else, with a stolen token, keeps the account busy.
pub const WRITE_PACE: Pace = Pace {
    interval_ms: 30_000,
    burst: 300,
    overdraft: 0,
};

/// How fast one account sends and removes files: 90 000 at once, then ten a second, so uploads one after the other do not wait.
/// It is a pace of its own. Out of a shared one, files that come all the time would leave nothing for a change.
///
/// Every directory that is made counts like a file, because it costs the disk as much. An archive begins when one file could be sent, and
/// is not stopped by the pace: what it takes beyond the burst is the overdraft, and nothing else is taken before that is made up for (#544).
/// So it needs no number from the quotas, and the ten a second hold over the days, whatever is sent again, fails or is cancelled. The
/// files of a text count too, and a text never waits for them: [`WRITE_PACE`] lets fewer of them through than ten a second. What comes
/// through an edit link does not count for the account; the pace of the changes through its links keeps that below this pace.
///
/// The overdraft is the most that can come beyond the burst, so nothing is forgotten: as many archives as one account can have at once, each with
/// the largest site that an admin can allow and the folder around it, and all texts that [`WRITE_PACE`] lets through at once.
///
/// It goes by [`crate::state::AppState::steady_millis`]: with the time of the day, a clock that is set back would make an account wait for hours.
pub const FILE_PACE: Pace = Pace {
    interval_ms: 100,
    burst: 90_000,
    overdraft: 860_604,
};

/// The free space that uploads leave alone when the operator says nothing: a thousand megabytes.
pub const DEFAULT_RESERVE_BYTES: u64 = 1_000_000_000;

/// For so many bytes of the reserve one free file (inode) is kept too: what ext4 has by default.
const BYTES_PER_FREE_FILE: u64 = 16 * 1024;

/// The answer of a disk that nobody could ask.
const UNKNOWN: Free = Free {
    bytes: None,
    entries: None,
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
    /// How long a client may be slower than [`UploadLimits::bytes_per_second`].
    pub grace: Duration,
    /// How much a client has to send in a second, on average over the time that the upload waited for it.
    pub bytes_per_second: u64,
}

impl UploadLimits {
    /// As [`Patience::too_slow`], for a client that sent `bytes`.
    #[must_use]
    pub fn too_slow(&self, waited: Duration, bytes: u64) -> bool {
        too_slow((self.grace, self.bytes_per_second), waited, bytes)
    }
}

/// Whether `bytes` in the time `waited` are less than so many a second, after the grace.
fn too_slow((grace, bytes_per_second): (Duration, u64), waited: Duration, bytes: u64) -> bool {
    let fair = bytes.checked_div(bytes_per_second).unwrap_or(u64::MAX);
    waited > grace.saturating_add(Duration::from_secs(fair))
}

impl Default for UploadLimits {
    fn default() -> Self {
        Self {
            total: 32,
            per_account: 4,
            idle: Duration::from_secs(30),
            longest: Duration::from_hours(1),
            grace: Duration::from_mins(1),
            bytes_per_second: 8 * 1024,
        }
    }
}

/// The memory that all archives together may keep while they are unpacked, whatever the settings say: the names of their files, as
/// `Trial::memory` in `archive_trial.rs` reckons them. Sixteen ordinary sites of 5000 files need 140 MB.
pub const ARCHIVE_MEMORY: usize = 520_000_000;

/// How much of [`ARCHIVE_MEMORY`] the archives of one account may keep together: one archive of the largest site that an admin can allow
/// fits, and there is always something left for the others.
pub const ACCOUNT_ARCHIVE_MEMORY: usize = 400_000_000;

/// How many requests use the store at once for something else than an upload: to list files, to remove one, to start a
/// version, to publish one. Each can go through a whole site and has a thread of the pool that the database needs too, so
/// with those of the uploads they have to stay far below what the pool has (512).
pub const MAX_CALLS: usize = 16;

/// How many of them for one account.
pub const MAX_CALLS_PER_ACCOUNT: usize = 4;

/// How long an account may be at sending texts after a quiet time, for each share of the largest text ([`crate::text_shares`]). Whoever sent for longer
/// has to pause. That is four of the usual ones as slow as they may be, so nobody on a slow line notices it.
pub const TEXT_BODY_RESERVE: Duration = Duration::from_mins(2);

/// After how many seconds it has one of them back.
const TEXT_BODY_REGAIN: u32 = 5;

/// How long it waits at most.
const TEXT_BODY_PAUSE: Duration = Duration::from_mins(5);

/// How slow a client may be that something is sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Patience {
    /// How long it may take nothing.
    pub stalled: Duration,
    /// How long it may be slower than [`Patience::bytes_per_second`].
    pub grace: Duration,
    /// How much it has to take in a second, on average over the time that the server waited for it.
    pub bytes_per_second: u64,
}

impl Patience {
    /// Whether a client that took `bytes`, and that the server waited for this long, holds its place for too long. The time that the
    /// server needed itself does not count.
    #[must_use]
    pub fn too_slow(&self, waited: Duration, bytes: u64) -> bool {
        too_slow((self.grace, self.bytes_per_second), waited, bytes)
    }
}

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
    /// How slow a client may be.
    #[must_use]
    pub const fn patience(&self) -> Patience {
        Patience {
            stalled: self.stalled,
            grace: self.grace,
            bytes_per_second: self.bytes_per_second,
        }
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
    /// The archives that are being unpacked.
    unpacking: Arc<Places>,
    /// How much memory they may keep, all together and those of one account ([`ARCHIVE_MEMORY`], [`ACCOUNT_ARCHIVE_MEMORY`]).
    archive_memory_bytes: (usize, usize),
    /// What those of each account keep.
    archive_memory: Arc<Mutex<BTreeMap<i64, usize>>>,
    /// The other calls of the store that run.
    calling: Arc<Places>,
    copies: CopyLimits,
    /// The copies with files that are being sent.
    copying: Arc<Places>,
    /// The memory they take ([`CopyLimits::memory_bytes`]).
    copy_memory: Arc<AtomicUsize>,
    /// The sites a task is publishing at this moment.
    publishing: Mutex<BTreeSet<i64>>,
    rendering: Arc<Semaphore>,
    text_bodies: Arc<Places>,
    /// How long the accounts were at sending them.
    text_sending: Arc<HeldTime>,
    text_body_reserve: Duration,
    pub(crate) text_answers: TextAnswers,
    creations: TokenPaces,
    writes: TokenPaces,
    /// The changes through the edit links of the texts of an account.
    link_writes: TokenPaces,
    file_writes: TokenPaces,
    /// The clients without an account.
    strangers: Strangers,
    /// The free space that uploads leave alone; 0: nobody looks.
    reserve_bytes: u64,
    /// What the uploads that run may still need.
    needed: Arc<Mutex<Needed>>,
    files_to_remove: Notify,
    /// One for each sort of error at each occasion.
    failures: Mutex<BTreeMap<(&'static str, &'static str), LogSampler>>,
    too_full: LogSampler,
    unreadable_zones: LogSampler,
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
            unpacking: Arc::default(),
            archive_memory_bytes: (ARCHIVE_MEMORY, ACCOUNT_ARCHIVE_MEMORY),
            archive_memory: Arc::default(),
            calling: Arc::default(),
            copies: CopyLimits::default(),
            copying: Arc::default(),
            copy_memory: Arc::default(),
            publishing: Mutex::default(),
            rendering: Arc::new(Semaphore::new(
                usize::try_from(RENDERING_PERMITS).unwrap_or(usize::MAX),
            )),
            text_bodies: Arc::default(),
            text_sending: Arc::new(HeldTime::new(TEXT_BODY_REGAIN, TEXT_BODY_PAUSE)),
            text_body_reserve: TEXT_BODY_RESERVE,
            text_answers: TextAnswers::default(),
            creations: TokenPaces::new(CREATION_PACE),
            writes: TokenPaces::new(WRITE_PACE),
            link_writes: TokenPaces::new(WRITE_PACE),
            file_writes: TokenPaces::new(FILE_PACE),
            strangers: Strangers::default(),
            reserve_bytes: DEFAULT_RESERVE_BYTES,
            needed: Arc::default(),
            files_to_remove: Notify::new(),
            failures: Mutex::default(),
            too_full: LogSampler::new(LOG_INTERVAL),
            unreadable_zones: LogSampler::new(LOG_INTERVAL),
            left_out: LogSampler::new(LOG_INTERVAL),
        }
    }

    /// The same with other limits for uploads.
    #[must_use]
    pub const fn with_upload_limits(mut self, uploads: UploadLimits) -> Self {
        self.uploads = uploads;
        self
    }

    /// The same with another pace than [`FILE_PACE`].
    #[must_use]
    pub fn with_file_pace(mut self, pace: Pace) -> Self {
        self.file_writes = TokenPaces::new(pace);
        self
    }

    /// The same with this many bytes of free space that uploads leave alone; 0: they fill the disk.
    #[must_use]
    pub const fn with_reserve(mut self, bytes: u64) -> Self {
        self.reserve_bytes = bytes;
        self
    }

    /// The limits for uploads.
    #[must_use]
    pub const fn upload_limits(&self) -> UploadLimits {
        self.uploads
    }

    /// The same with other memory for archives than [`ARCHIVE_MEMORY`] and [`ACCOUNT_ARCHIVE_MEMORY`].
    #[must_use]
    pub const fn with_archive_memory(mut self, total: usize, per_account: usize) -> Self {
        self.archive_memory_bytes = (total, per_account);
        self
    }

    /// The same with other limits for copies of accounts.
    #[must_use]
    pub const fn with_copy_limits(mut self, copies: CopyLimits) -> Self {
        self.copies = copies;
        self
    }

    /// The same with other limits for answers with a text.
    #[must_use]
    pub fn with_answer_limits(mut self, limits: AnswerLimits) -> Self {
        self.text_answers = TextAnswers::new(limits);
        self
    }

    /// The same with another reserve than [`TEXT_BODY_RESERVE`].
    #[must_use]
    pub const fn with_text_body_reserve(mut self, reserve: Duration) -> Self {
        self.text_body_reserve = reserve;
        self
    }

    /// The limits for copies of accounts.
    #[must_use]
    pub const fn copy_limits(&self) -> CopyLimits {
        self.copies
    }

    /// The free space that uploads leave alone; 0: nobody looks.
    #[must_use]
    pub const fn reserve_bytes(&self) -> u64 {
        self.reserve_bytes
    }

    /// Whether the operator wants hosting.
    #[must_use]
    pub const fn is_configured(&self) -> bool {
        self.directory.is_some()
    }

    /// What becomes of the files of an account that is deleted now. A storage that is configured and cannot be used at the moment
    /// only makes it later; without one nobody deletes them.
    #[must_use]
    pub const fn site_files(&self) -> SiteFiles {
        if self.is_configured() {
            SiteFiles::Go
        } else {
            SiteFiles::Stay
        }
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

    /// What the disk with the sites has left, for whoever looks at it: from the store, or from its directory while the store is
    /// not open. An error is logged, and then nobody knows.
    pub(crate) async fn free(self: &Arc<Self>) -> Free {
        let Some(store) = self.opened() else {
            let hosting = Arc::clone(self);
            let asked = tokio::task::spawn_blocking(move || hosting.free_of_disk());
            return asked.await.unwrap_or(UNKNOWN);
        };
        store.files().free().await.unwrap_or_else(|error| {
            self.note_failure("asking for the free space", &error);
            UNKNOWN
        })
    }

    /// The same from the directory alone, without the store.
    pub(crate) fn free_of_disk(&self) -> Free {
        self.directory
            .as_deref()
            .and_then(|directory| free_space(directory).ok())
            .unwrap_or(UNKNOWN)
    }

    /// Whether uploads are refused because of this much free space. Without a reserve they never are.
    pub(crate) fn is_nearly_full(&self, free: &Free) -> bool {
        !leaves_reserve(free, self.reserve_bytes, Needed::default())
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

    /// Counts a change of a site or of a version that the account asks for, also one that is refused later or only tried.
    ///
    /// # Errors
    ///
    /// 429 when it asked for too many ([`WRITE_PACE`]).
    pub(crate) fn admit_write(&self, user_id: i64, now: i64) -> Result<(), Problem> {
        self.writes
            .admit(user_id, now)
            .map_err(Problem::site_write_rate)
    }

    /// Counts a change of a text through an edit link, for all links of the texts of the account `owner_id` together: the same pace, and one
    /// of its own, so nobody with a link keeps the account from its sites.
    ///
    /// # Errors
    ///
    /// 429 when there were too many ([`WRITE_PACE`]).
    pub(crate) fn admit_link_write(&self, owner_id: i64, now: i64) -> Result<(), Problem> {
        self.link_writes
            .admit(owner_id, now)
            .map_err(Problem::edit_link_rate)
    }

    /// The same for a file that the account sends or removes ([`FILE_PACE`]). `steady` is the time that only passes, here and below.
    ///
    /// # Errors
    ///
    /// 429 when there were too many.
    pub(crate) fn admit_file(&self, user_id: i64, steady: i64) -> Result<(), Problem> {
        self.file_writes
            .admit(user_id, steady)
            .map_err(Problem::file_write_rate)
    }

    /// Whether an archive of the account may begin. What comes out of it is counted by [`Hosting::count_entries`].
    ///
    /// # Errors
    ///
    /// 429 while the account has to wait for its next file.
    pub(crate) fn check_archive(&self, user_id: i64, steady: i64) -> Result<(), Problem> {
        self.file_writes
            .check(user_id, steady)
            .map_err(Problem::archive_rate)
    }

    /// Counts files and directories that the store makes for the account, by work that has begun and goes on ([`FILE_PACE`]).
    pub(crate) fn count_entries(&self, user_id: i64, steady: i64, entries: u64) {
        let entries = i64::try_from(entries).unwrap_or(i64::MAX);
        self.file_writes.charge(user_id, steady, entries);
    }

    /// Forgets the accounts that made or changed no site for a while.
    pub(crate) fn sweep_paces(&self, now: i64, steady: i64) {
        let _idle = self.creations.sweep(now);
        let _idle = self.writes.sweep(now);
        let _idle = self.link_writes.sweep(now);
        let _idle = self.file_writes.sweep(steady);
        self.strangers.sweep(now, steady);
        self.text_answers.sweep(Instant::now());
        self.text_sending.sweep(Instant::now());
    }

    /// Whether the disk has room for `needs` and for what the uploads that run may still need, without the reserve. The room is
    /// taken until the answer is dropped. What of an upload has arrived counts twice for that time, so a disk that is nearly
    /// full refuses early rather than late.
    ///
    /// # Errors
    ///
    /// 503 (`storage-unavailable`) when it has not, or cannot say.
    pub(crate) async fn begin_room(&self, needs: SiteUsage) -> Result<Room, Problem> {
        let room = Room::take(&self.needed, needs);
        if self.reserve_bytes == 0 {
            return Ok(room);
        }
        let free = self.files()?.free().await.map_err(|error| {
            self.note_failure("asking for the free space", &error);
            storage_problem(&error, &Limits::NONE)
        })?;
        let needed = *lock(&self.needed);
        if leaves_reserve(&free, self.reserve_bytes, needed) {
            return Ok(room);
        }
        if let Some(suppressed) = self.too_full.admit() {
            tracing::error!(
                target: "stuffcloud::hosting",
                free_bytes = free.bytes,
                free_files = free.entries,
                reserve_bytes = self.reserve_bytes,
                suppressed,
                "the disk of STUFFCLOUD_SITES_DIR is nearly full: uploads are refused until more than STUFFCLOUD_SITES_RESERVE_MB is free again"
            );
        }
        Err(Problem::with_detail(
            ProblemKind::StorageUnavailable,
            "the disk of the server is nearly full, so it takes no files at the moment. Publishing and deleting still work; its operator has to make room",
        ))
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

    /// Somebody without an account at this address, as the limits tell them apart.
    #[must_use]
    pub fn stranger(&self, address: IpAddr) -> Stranger {
        self.strangers.of(address)
    }

    /// What the clients without an account do.
    pub(crate) const fn strangers(&self) -> &Strangers {
        &self.strangers
    }

    /// As [`Hosting::begin_upload`], for a client without an account.
    pub(crate) fn begin_stranger_upload(
        &self,
        stranger: Stranger,
    ) -> Result<StrangerPlace, Problem> {
        let shared = (&self.uploading, self.uploads.total);
        self.strangers.begin_upload(stranger, shared)
    }

    /// As [`Hosting::begin_call`], for a client without an account.
    pub(crate) fn begin_stranger_call(&self, stranger: Stranger) -> Result<StrangerPlace, Problem> {
        let shared = (&self.calling, MAX_CALLS);
        self.strangers.begin_call(stranger, shared)
    }

    /// A place for an archive of the account that is unpacked, on top of the one for an upload. `settings` are those of this moment: after
    /// a lower number the archives that run keep their places, and no other gets one until there are few enough.
    ///
    /// # Errors
    ///
    /// As [`Hosting::begin_upload`].
    pub(crate) fn begin_archive(
        &self,
        user_id: i64,
        settings: &ArchiveSettings,
    ) -> Result<Place, Problem> {
        // The settings have small bounds. A number that does not fit is no place rather than any number of them.
        let places = |number: u32| usize::try_from(number).unwrap_or_default();
        let limits = (
            places(settings.at_once),
            places(settings.at_once_per_account),
        );
        self.unpacking.take(user_id, limits, "archives")
    }

    /// A place for a request of the account that uses the store and is no upload. It has to be dropped by whoever waits for the
    /// store to the end, never by the request.
    ///
    /// # Errors
    ///
    /// As [`Hosting::begin_upload`].
    pub(crate) fn begin_call(&self, holder: impl Into<Holder>) -> Result<Place, Problem> {
        self.calling.take(
            holder,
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
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes).filter(|used| *used <= most)
            })
            .ok()
            .map(|_before| Memory {
                shared: Arc::clone(&self.copy_memory),
                bytes,
            })
    }

    /// The memory of an archive of the account, none at first. It belongs to the archive until it is dropped.
    pub(crate) fn begin_archive_memory(&self, user_id: i64) -> ArchiveMemory {
        ArchiveMemory {
            kept: Arc::clone(&self.archive_memory),
            user_id,
            bytes: 0,
        }
    }

    /// Sees to it that `memory` is at least `bytes`. It never becomes less before the end.
    ///
    /// # Errors
    ///
    /// 429 when the other archives, or the others of the account, have taken too much of it; nothing has changed then.
    pub(crate) fn hold_archive_memory(
        &self,
        memory: &mut ArchiveMemory,
        bytes: usize,
    ) -> Result<(), Problem> {
        let (total, per_account) = self.archive_memory_bytes;
        let more = bytes.saturating_sub(memory.bytes);
        let mut kept = lock(&self.archive_memory);
        let own = kept.get(&memory.user_id).copied().unwrap_or_default();
        let own = own.saturating_add(more);
        if own > per_account {
            return Err(Problem::places(
                "the archives of this account that are being unpacked have so many files that the server has no memory left for this one",
            ));
        }
        if kept.values().sum::<usize>().saturating_add(more) > total {
            return Err(Problem::places(
                "the archives that are being unpacked have so many files that the server has no memory left for this one",
            ));
        }
        let _before = kept.insert(memory.user_id, own);
        memory.bytes = memory.bytes.saturating_add(more);
        Ok(())
    }

    /// The right to publish the site, for one task at a time. `None`: another one is at it.
    pub(crate) fn begin_publish(self: &Arc<Self>, site: i64) -> Option<PublishPlace> {
        lock(&self.publishing).insert(site).then(|| PublishPlace {
            hosting: Arc::clone(self),
            site,
        })
    }

    /// The right to render a text and to keep its page in memory, as soon as enough is free ([`TextRoom::renderings`]). They come in the order
    /// in which they ask, so many small texts do not keep a large one waiting. Whoever waits has a place already
    /// ([`Hosting::begin_call`]), so not many do.
    ///
    /// # Errors
    ///
    /// None: nobody closes it.
    pub(crate) async fn begin_rendering(
        &self,
        room: TextRoom,
        shares: Shares,
    ) -> Result<OwnedSemaphorePermit, Problem> {
        Arc::clone(&self.rendering)
            .acquire_many_owned(room.permits(shares))
            .await
            .map_err(|error| Problem::internal(&error))
    }

    /// As [`Hosting::begin_rendering`], for work that nobody waits for: `None` when others render.
    pub(crate) fn try_rendering(
        &self,
        room: TextRoom,
        shares: Shares,
    ) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.rendering)
            .try_acquire_many_owned(room.permits(shares))
            .ok()
    }

    /// A place for the body of a request with a text, on its way in and until the text is read out of it. These are places of their own: a
    /// client that sends slowly must not keep others from the store. Nor from these places: how long its texts are on their way counts
    /// ([`Hosting::begin_sending`]).
    ///
    /// # Errors
    ///
    /// As [`Hosting::begin_upload`], and 429 when the account was at sending for too long.
    pub(crate) fn begin_text_body(
        &self,
        holder: impl Into<Holder>,
        room: TextRoom,
        shares: Shares,
    ) -> Result<Place, Problem> {
        self.begin_text_body_at(holder.into(), room, shares, Instant::now())
    }

    /// [`Hosting::begin_text_body`] at the time `now`.
    fn begin_text_body_at(
        &self,
        holder: Holder,
        room: TextRoom,
        shares: Shares,
        now: Instant,
    ) -> Result<Place, Problem> {
        let pause = self.text_sending.pause(holder, now);
        if !pause.is_zero() {
            return Err(Problem::text_body_rate(
                holder,
                i64::try_from(pause.as_millis()).unwrap_or(i64::MAX),
            ));
        }
        self.text_bodies.take_shares(
            (holder.pooled(), shares),
            room.bodies(),
            "requests with a text",
        )
    }

    /// Counts the time until it is dropped for the account that sends a text, once for each of its `shares`. What the server
    /// needs for the text afterwards is no matter of the client.
    pub(crate) fn begin_sending(
        &self,
        holder: impl Into<Holder>,
        room: TextRoom,
        shares: Shares,
    ) -> Sending {
        Sending {
            holder: holder.into(),
            shares,
            reserve: self
                .text_body_reserve
                .saturating_mul(room.largest().times()),
            since: Instant::now(),
            time: Arc::clone(&self.text_sending),
        }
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

    /// Logs which zones cannot be read, at most once a minute: every account can ask what it can host.
    pub(crate) fn note_unreadable_zones(&self, ids: &[i64]) {
        if ids.is_empty() {
            return;
        }
        if let Some(suppressed) = self.unreadable_zones.admit() {
            tracing::error!(target: "stuffcloud::hosting", ?ids, suppressed, "these zones cannot be read, so nobody can host there");
        }
    }

    /// Whether this line about a directory that is not taken into use may be logged now, at most once a minute: every deletion
    /// starts another try to open it. The number is that of the lines held back since the last one.
    pub(crate) fn may_say(&self, line: &'static str) -> Option<u64> {
        self.admit_line("opening the directory", line)
    }

    fn admit_line(&self, doing: &'static str, sort: &'static str) -> Option<u64> {
        lock(&self.failures)
            .entry((doing, sort))
            .or_insert_with(|| LogSampler::new(LOG_INTERVAL))
            .admit()
    }

    /// Logs that the store failed, at most once a minute for each sort of error at each occasion: one that happens often
    /// hides no other. What a client causes is no failure and only there for debugging.
    pub(crate) fn note_failure(&self, doing: &'static str, error: &StorageError) {
        let (sort, by_client) = sort(error);
        let Some(suppressed) = self.admit_line(doing, sort) else {
            return;
        };
        if by_client {
            tracing::debug!(
                target: "stuffcloud::hosting",
                doing,
                error = %error,
                suppressed,
                "the storage of the sites refused something"
            );
        } else {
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

/// The sort of an error for [`Hosting::note_failure`], and whether a client can cause it at will: with a request at the wrong
/// moment, such as a list of files during a publish, or with files that are too many.
const fn sort(error: &StorageError) -> (&'static str, bool) {
    match error {
        StorageError::DraftNotFound => ("no draft", true),
        StorageError::SiteNotFound => ("no site", true),
        StorageError::FileNotFound => ("no file", true),
        StorageError::Collision { .. } => ("collision", true),
        StorageError::Limit(_) => ("limit", true),
        StorageError::Source(_) => ("source", true),
        StorageError::DraftExists => ("draft exists", false),
        StorageError::Full => ("full", false),
        StorageError::Foreign { .. } => ("foreign", false),
        StorageError::Missing { .. } => ("missing", false),
        StorageError::InUse => ("in use", false),
        StorageError::Io { .. } => ("io", false),
        _ => ("other", false),
    }
}

/// What the uploads that run may still need on the disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Needed {
    bytes: u64,
    entries: u64,
}

impl Needed {
    fn of(usage: SiteUsage) -> Self {
        Self {
            bytes: usage.storage(),
            entries: usage.files.saturating_add(usage.folders),
        }
    }
}

/// The free files that belong to a reserve of so many bytes.
pub(crate) const fn reserve_files(reserve_bytes: u64) -> u64 {
    reserve_bytes.div_euclid(BYTES_PER_FREE_FILE)
}

/// Whether the reserve is still there after `needed` was written. What the file system does not say is no reason to refuse.
fn leaves_reserve(free: &Free, reserve_bytes: u64, needed: Needed) -> bool {
    let enough = |free: Option<u64>, reserve: u64, needed: u64| {
        free.is_none_or(|free| free >= reserve.saturating_add(needed))
    };
    enough(free.bytes, reserve_bytes, needed.bytes)
        && enough(free.entries, reserve_files(reserve_bytes), needed.entries)
}

/// See [`Hosting::begin_room`].
#[derive(Debug)]
pub(crate) struct Room {
    needed: Arc<Mutex<Needed>>,
    own: Needed,
}

impl Room {
    fn take(needed: &Arc<Mutex<Needed>>, needs: SiteUsage) -> Self {
        let own = Needed::of(needs);
        let mut all = lock(needed);
        // Each is within the storage of an account, and there are few.
        all.bytes = all.bytes.saturating_add(own.bytes);
        all.entries = all.entries.saturating_add(own.entries);
        Self {
            needed: Arc::clone(needed),
            own,
        }
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let mut all = lock(&self.needed);
        all.bytes = all.bytes.saturating_sub(self.own.bytes);
        all.entries = all.entries.saturating_sub(self.own.entries);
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

/// Memory that belongs to an archive ([`Hosting::hold_archive_memory`]).
#[derive(Debug)]
pub(crate) struct ArchiveMemory {
    /// What the archives of each account keep.
    kept: Arc<Mutex<BTreeMap<i64, usize>>>,
    user_id: i64,
    bytes: usize,
}

impl Drop for ArchiveMemory {
    fn drop(&mut self) {
        let mut kept = lock(&self.kept);
        let own = kept.get(&self.user_id).copied().unwrap_or_default();
        match own.saturating_sub(self.bytes) {
            0 => drop(kept.remove(&self.user_id)),
            left => drop(kept.insert(self.user_id, left)),
        }
    }
}

/// What the operating system said, without the path that some errors carry.
fn cause(error: &StorageError) -> Option<String> {
    match error {
        StorageError::Io { source, .. } => Some(source.kind().to_string()),
        _ => None,
    }
}

/// What an account has of one kind.
#[derive(Debug, Clone, Copy, Default)]
struct Taken {
    count: usize,
    shares: usize,
}

/// What runs of one kind, by account.
#[derive(Debug, Default)]
pub(crate) struct Places {
    running: Mutex<BTreeMap<Holder, Taken>>,
}

/// Why there is no place.
enum Full {
    /// The account has so many already.
    Own(usize),
    /// All accounts together have so many shares.
    All(usize),
}

impl Places {
    /// One place, of so many in all and for one account. Each is one of them, so a refusal can say how many there are.
    pub(crate) fn take(
        self: &Arc<Self>,
        holder: impl Into<Holder>,
        (total, per_account): (usize, usize),
        what: &str,
    ) -> Result<Place, Problem> {
        let holder = holder.into();
        self.place((holder, Shares::ONE), (total, per_account))
            .map_err(|full| {
                Problem::places(&match full {
                    Full::Own(own) => format!(
                        "{own} {what} of {holder} are running, and {per_account} can at once"
                    ),
                    Full::All(all) => {
                        format!("{all} {what} are running, and the server takes {total} at once")
                    }
                })
            })
    }

    /// The same for something that takes more than one of them. Those that run keep what they have, also when there are fewer now.
    pub(crate) fn take_shares(
        self: &Arc<Self>,
        taker: (Holder, Shares),
        most: (usize, usize),
        what: &str,
    ) -> Result<Place, Problem> {
        let holder = taker.0;
        self.place(taker, most).map_err(|full| {
            Problem::places(&match full {
                Full::Own(own) => {
                    format!("{own} {what} of {holder} are running, and no more can at once")
                }
                Full::All(_) => {
                    format!("as many {what} are running as the server takes at once")
                }
            })
        })
    }

    fn place(
        self: &Arc<Self>,
        (holder, shares): (Holder, Shares),
        (total, per_account): (usize, usize),
    ) -> Result<Place, Full> {
        let mut running = lock(&self.running);
        let own = running.get(&holder).copied().unwrap_or_default();
        let all = running
            .values()
            .fold(0_usize, |sum, taken| sum.saturating_add(taken.shares));
        if own.shares.saturating_add(shares.count()) > per_account {
            return Err(Full::Own(own.count));
        }
        if all.saturating_add(shares.count()) > total {
            return Err(Full::All(all));
        }
        let taken = Taken {
            count: own.count.saturating_add(1),
            shares: own.shares.saturating_add(shares.count()),
        };
        let _before = running.insert(holder, taken);
        drop(running);
        Ok(Place {
            places: Arc::clone(self),
            holder,
            shares,
        })
    }
}

/// See [`Hosting::begin_upload`], [`Hosting::begin_call`] and [`Hosting::begin_copy`].
#[derive(Debug)]
pub(crate) struct Place {
    places: Arc<Places>,
    holder: Holder,
    shares: Shares,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut running = lock(&self.places.running);
        if let Some(own) = running.get_mut(&self.holder) {
            own.count = own.count.saturating_sub(1);
            own.shares = own.shares.saturating_sub(self.shares.count());
            if own.count == 0 {
                let _none = running.remove(&self.holder);
            }
        }
    }
}

/// See [`Hosting::begin_sending`].
#[derive(Debug)]
pub(crate) struct Sending {
    holder: Holder,
    shares: Shares,
    reserve: Duration,
    since: Instant,
    time: Arc<HeldTime>,
}

impl Sending {
    /// Counts the time until `now`.
    fn count(&self, now: Instant) {
        let own = now
            .saturating_duration_since(self.since)
            .saturating_mul(self.shares.times());
        self.time.count(self.holder, own, self.reserve, now);
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.count(Instant::now());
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
