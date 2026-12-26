//! The route files that tell Caddy which sites there are (ADR 0049), kept as the database says (ADR 0050).
//!
//! The database decides. [`SiteRoutes::apply`] reads what should be there and what is there, and changes only the
//! difference: everything that closes a site first, then everything that opens one. It runs
//!
//! - at the start, before the first request,
//! - after every committed write to a zone or a site, before the answer to it. [`crate::state::AppState::db_outcome`] sees
//!   to that, so a handler does nothing for it; a host command does the same ([`crate::cli`]),
//! - every [`CHECK_EVERY`] ticks of [`TICK`], and at the next tick after a failure ([`spawn_keeper`]).
//!
//! A write therefore says "done" only when a site that it takes away is gone. A crash before that leaves the old
//! state until the next start, and nobody was told otherwise.
//!
//! The file of `edge` ([`EdgeFile`], ADR 0063) follows in the same pass, from the same read of the database, before the routes. So a
//! site with a password is never served without the question for it, whatever fails or is cut off.
//!
//! Processes take turns with a lock. A pass that does not get it takes files away and makes none, and it counts as
//! not checked: whoever has the lock may have read the database before the change, and open a site again.
//!
//! Each file stands for itself: one that cannot be removed or made does not hold up the others, and taking
//! away needs no space on the disk. Only names that Caddy would look up are touched
//! ([`is_site_base`], [`is_route_file`]), so a wrong directory in the configuration loses nothing.

use std::collections::BTreeSet;
use std::fmt;
use std::fs::{File, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use stuffcloud_core::site_route::{Change, Routes, changes, is_route_file, is_site_base};
use stuffcloud_db::{Database, Served, Serving, served};
use stuffcloud_edge_db::FILE_NAME;
use tokio::task::JoinHandle;

use crate::edge_file::{EdgeFile, Left};
use crate::sampler::LogSampler;
use crate::state::AppState;
use crate::text_reads::Looked;

/// How often the keeper looks whether something is left to do.
pub const TICK: Duration = Duration::from_secs(5);

/// Every how many ticks it compares everything, also when nothing failed.
pub const CHECK_EVERY: u32 = 12;

/// How long a pass waits for the one of another process.
const LOCK_PATIENCE: Duration = Duration::from_secs(5);

/// At most one line in this time says that the routes are not as they should be, as long as that lasts.
const LOG_INTERVAL: Duration = Duration::from_mins(1);

/// What is in a directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    /// A symbolic link, or whatever else. The app makes none.
    Other,
}

/// The steps on the disk, so that tests can make each of them fail.
trait Disk: Send + Sync + fmt::Debug {
    fn list(&self, directory: &Path) -> io::Result<Vec<(String, Kind)>>;
    fn make_directory(&self, path: &Path) -> io::Result<()>;
    /// Makes an empty file; one that is there already is an error.
    fn make_file(&self, path: &Path) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    /// Removes an empty directory.
    fn remove_directory(&self, path: &Path) -> io::Result<()>;
    /// Makes the changes in a directory last.
    fn sync(&self, directory: &Path) -> io::Result<()>;
}

#[derive(Debug)]
struct RealDisk;

impl Disk for RealDisk {
    fn list(&self, directory: &Path) -> io::Result<Vec<(String, Kind)>> {
        std::fs::read_dir(directory)?
            .map(|entry| {
                let entry = entry?;
                let kind = entry.file_type()?;
                let kind = if kind.is_file() {
                    Kind::File
                } else if kind.is_dir() {
                    Kind::Directory
                } else {
                    Kind::Other
                };
                Ok((entry.file_name().to_string_lossy().into_owned(), kind))
            })
            .collect()
    }

    fn make_directory(&self, path: &Path) -> io::Result<()> {
        let mut builder = std::fs::DirBuilder::new();
        // The web server reads with the group of the app, nobody else needs to know the names (ADR 0048).
        #[cfg(unix)]
        let _same = std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o750);
        builder.create(path)
    }

    fn make_file(&self, path: &Path) -> io::Result<()> {
        let mut options = File::options();
        let _same = options.write(true).create_new(true);
        #[cfg(unix)]
        let _same = std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o640);
        options.open(path).map(drop)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn remove_directory(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }

    fn sync(&self, directory: &Path) -> io::Result<()> {
        // Windows cannot open a directory like this, and is no platform to run a server on.
        if cfg!(unix) {
            File::open(directory)?.sync_all()
        } else {
            Ok(())
        }
    }
}

/// How the routes compare with the database after a pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Standing {
    /// Why it is not known what is still served: the database or a directory cannot be read, or another process has the
    /// lock.
    pub unchecked: Option<String>,
    /// Files that have to go and are still there: below the directory of the routes, and the one of `edge` by its name.
    pub left_open: BTreeSet<PathBuf>,
    /// Files that should be there and are not, and sites with a password that `edge` does not know.
    pub missing: usize,
    /// The first thing that went wrong.
    pub error: Option<String>,
    /// Whether the marks of `edge` cannot be read: nobody knows which texts were read that can be read once, and their content stays.
    pub marks_unread: bool,
    /// Texts that nobody gets until the operator says whether they were read. No pass can do anything about them.
    pub unknown_texts: usize,
}

impl Standing {
    /// Whether something may be served that the database does not want served.
    #[must_use]
    pub fn is_unsafe(&self) -> bool {
        self.unchecked.is_some() || !self.left_open.is_empty()
    }

    /// Whether another pass has something to do.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.is_unsafe() || self.missing > 0 || self.error.is_some()
    }

    /// Whether a write that led from `before` to this did not take away what it should have.
    fn worse_than(&self, before: &Self) -> bool {
        self.unchecked.is_some() || !self.left_open.is_subset(&before.left_open)
    }

    /// Keeps the first error: the later ones are mostly the same.
    fn note(&mut self, error: impl fmt::Display) {
        let _first = self.error.get_or_insert_with(|| error.to_string());
    }
}

/// One pass over the directory.
struct Pass<'a> {
    disk: &'a dyn Disk,
    root: &'a Path,
    /// Whether this pass has the lock. Without it files only go: what the database said may be old by now, and a file
    /// that is made or renamed could bring a site back that another process has just taken away.
    locked: bool,
    standing: Standing,
}

/// What a pass found out about one site base.
struct Base {
    name: String,
    exists: bool,
    removed: bool,
    changes: Vec<Change>,
}

impl Pass<'_> {
    /// Brings the files below `root` to `wanted`.
    fn run(mut self, wanted: &Routes) -> Standing {
        let entries = match self.disk.list(self.root) {
            Ok(entries) => entries,
            Err(error) => {
                self.standing.missing = wanted.values().map(BTreeSet::len).sum();
                self.standing.unchecked = Some(format!(
                    "the directory of the routes cannot be read: {error}"
                ));
                return self.standing;
            }
        };
        let mut there = BTreeSet::new();
        for (name, kind) in entries {
            if !is_site_base(&name) {
                continue;
            }
            match kind {
                Kind::Directory => {
                    let _new = there.insert(name);
                }
                // Caddy would follow a link; a file here leads nowhere.
                Kind::Other => {
                    if self.take_away(Path::new(&name)) {
                        self.settle("");
                    }
                }
                Kind::File => {}
            }
        }
        let names: BTreeSet<&String> = there.iter().chain(wanted.keys()).collect();
        let mut bases: Vec<Base> = names
            .into_iter()
            .filter_map(|name| self.compare(name, there.contains(name), wanted))
            .collect();
        for base in &mut bases {
            self.close(base);
        }
        for base in &bases {
            self.open(base);
        }
        self.standing
    }

    /// Reads the directory of a site base. What is no regular file goes at once.
    fn compare(&mut self, name: &str, exists: bool, wanted: &Routes) -> Option<Base> {
        let mut found = BTreeSet::new();
        let mut removed = false;
        if exists {
            let entries = match self.disk.list(&self.root.join(name)) {
                Ok(entries) => entries,
                Err(error) => {
                    let reason = format!("the routes of a zone cannot be read: {error}");
                    let _first = self.standing.unchecked.get_or_insert(reason);
                    return None;
                }
            };
            for (file, kind) in entries {
                if !is_route_file(&file) {
                    continue;
                }
                match kind {
                    Kind::File => {
                        let _new = found.insert(file);
                    }
                    Kind::Other => removed |= self.take_away(&Path::new(name).join(file)),
                    // Caddy asks for a file. When the file is wanted, making it fails and says so.
                    Kind::Directory => {}
                }
            }
        }
        let nothing = BTreeSet::new();
        Some(Base {
            name: name.to_owned(),
            exists,
            removed,
            changes: changes(wanted.get(name).unwrap_or(&nothing), &found),
        })
    }

    /// Removes a file that has to go; whether it is gone.
    fn take_away(&mut self, file: &Path) -> bool {
        match self.disk.remove_file(&self.root.join(file)) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                self.standing.note(error);
                let _new = self.standing.left_open.insert(file.to_owned());
                false
            }
            _ => true,
        }
    }

    /// Everything that takes a site away or closes it further. A file that opens a site less than another one waits
    /// for that one: Caddy follows the strictest.
    fn close(&mut self, base: &mut Base) {
        let directory = PathBuf::from(&base.name);
        for change in &mut base.changes {
            let mut extra = std::mem::take(&mut change.extra).into_iter().peekable();
            if self.locked
                && let (Some(from), Some(to)) = (extra.peek(), &change.missing)
            {
                let (from, to) = (directory.join(from), directory.join(to));
                match self.disk.rename(&self.root.join(from), &self.root.join(to)) {
                    Ok(()) => {
                        base.removed = true;
                        change.missing = None;
                        let _renamed = extra.next();
                    }
                    // Removing it is the other way, and needs less.
                    Err(error) => self.standing.note(error),
                }
            }
            while let Some(file) = extra.next() {
                if self.take_away(&directory.join(file)) {
                    base.removed = true;
                } else {
                    let rest = extra.by_ref().map(|file| directory.join(file));
                    self.standing.left_open.extend(rest);
                }
            }
        }
        if base.removed {
            self.settle(&base.name);
        }
    }

    /// Makes the files that are still missing.
    fn open(&mut self, base: &Base) {
        let files: Vec<&String> = base
            .changes
            .iter()
            .filter_map(|change| change.missing.as_ref())
            .collect();
        if !self.locked {
            // An empty directory stays too: whoever has the lock may be about to use it.
            self.standing.missing = self.standing.missing.saturating_add(files.len());
            return;
        }
        let directory = self.root.join(&base.name);
        if files.is_empty() {
            // Only after a file of ours went: an empty directory with a strange name may be somebody else's.
            if base.removed {
                let _not_empty = self.disk.remove_directory(&directory);
            }
            return;
        }
        if !base.exists {
            if let Err(error) = self.disk.make_directory(&directory) {
                self.standing.note(error);
                self.standing.missing = self.standing.missing.saturating_add(files.len());
                return;
            }
            self.settle("");
        }
        for file in files {
            if let Err(error) = self.disk.make_file(&directory.join(file)) {
                self.standing.note(error);
                self.standing.missing = self.standing.missing.saturating_add(1);
            }
        }
        self.settle(&base.name);
    }

    fn settle(&mut self, directory: &str) {
        if let Err(error) = self.disk.sync(&self.root.join(directory)) {
            self.standing.note(error);
        }
    }
}

/// The directory of the routes and how it stands.
#[derive(Debug)]
pub struct SiteRoutes {
    /// `STUFFCLOUD_ROUTES_DIR`; `None`: this instance serves no sites.
    directory: Option<PathBuf>,
    /// Held during a pass, so that two processes do not work against each other.
    lock_file: PathBuf,
    /// How long a pass waits for it.
    patience: Duration,
    disk: Box<dyn Disk>,
    /// The file of `edge`; `None`: no site can get a password.
    edge: Option<EdgeFile>,
    /// One pass at a time in this process.
    turn: Mutex<()>,
    standing: Mutex<Standing>,
    log: LogSampler,
}

impl Default for SiteRoutes {
    fn default() -> Self {
        Self::new(None, PathBuf::new())
    }
}

fn unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets nobody but the app open the file of the lock: whoever can read it can hold the lock too, and then no route goes away. One from
/// before #104 was readable for everybody. If the mode cannot be changed, the lock works all the same.
fn keep_to_ourselves(file: &File) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _best_effort = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _the_directory_decides = file;
}

/// The lock of the routes, or why there is none to be had: the disk is full, or another process holds it too long.
fn locked(path: &Path, patience: Duration) -> Result<File, String> {
    let failed = |error: io::Error| format!("the lock of the routes cannot be had: {error}");
    let mut options = File::options();
    let _same = options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    let _same = std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path).map_err(failed)?;
    keep_to_ourselves(&file);
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if patience.checked_sub(start.elapsed()).is_some() => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(TryLockError::WouldBlock) => return Err(LOCK_HELD.to_owned()),
            Err(TryLockError::Error(error)) => return Err(failed(error)),
        }
    }
}

/// Why it is not known what is served when another process has the lock.
const LOCK_HELD: &str =
    "another process holds the lock of the routes and may open a site again that was taken away";

impl SiteRoutes {
    /// The routes in `directory`, or none at all; `lock_file` is made when it is not there.
    #[must_use]
    pub fn new(directory: Option<PathBuf>, lock_file: PathBuf) -> Self {
        Self {
            directory,
            lock_file,
            patience: LOCK_PATIENCE,
            disk: Box::new(RealDisk),
            edge: None,
            turn: Mutex::new(()),
            standing: Mutex::default(),
            log: LogSampler::new(LOG_INTERVAL),
        }
    }

    /// The same with a file for `edge`.
    #[must_use]
    pub fn with_edge(mut self, edge: Option<EdgeFile>) -> Self {
        self.edge = edge;
        self
    }

    /// Whether sites can have a password: this instance writes routes, and tells `edge` about them.
    #[must_use]
    pub const fn can_protect(&self) -> bool {
        self.enabled() && self.edge.is_some()
    }

    /// Whether texts can be read once: `edge` can say that somebody did.
    #[must_use]
    pub fn can_read_once(&self) -> bool {
        self.enabled() && self.edge.as_ref().is_some_and(|edge| edge.marks.is_some())
    }

    /// Notes the texts that were read since the last pass, for whoever is about to look at one. What cannot be read is a matter of the next pass.
    pub(crate) fn take_reads(&self, db: &Database) {
        if let Some(edge) = &self.edge {
            let _taken = edge.take_reads(db);
        }
    }

    /// Whether this instance writes routes.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.directory.is_some()
    }

    /// How the last pass ended.
    #[must_use]
    pub fn standing(&self) -> Standing {
        unpoisoned(&self.standing).clone()
    }

    /// Brings the files to what the database says now. Blocks; runs one after the other. Whoever changes a zone
    /// or a site through [`AppState::db`] needs no call, it is made there.
    ///
    /// # Errors
    ///
    /// When something is still served, or may be, that was not before: a sentence for whoever made the change. The
    /// change is in the database, and [`spawn_keeper`] tries again.
    pub fn apply(&self, db: &Database) -> Result<(), &'static str> {
        match self.compare(db) {
            Some((_, true)) => Err(STILL_SERVED),
            _ => Ok(()),
        }
    }

    /// [`SiteRoutes::apply`] after a piece of work of this thread, if it had to do with zones or sites; `before` is
    /// [`served`] from before it.
    ///
    /// # Errors
    ///
    /// When the work took something away that stays, and also when it said how a zone or a site is now while any site
    /// stays, whoever left it: the same request sent again changes nothing, and must not look like a success. Whose
    /// site a file was is not known any more once its row is gone, so every one counts.
    pub fn follow(&self, db: &Database, before: Served) -> Result<(), &'static str> {
        let now = served();
        if now == before {
            return Ok(());
        }
        match self.compare(db) {
            Some((standing, worse))
                if worse || (now.answers != before.answers && standing.is_unsafe()) =>
            {
                Err(if now.writes == before.writes {
                    STILL_THERE
                } else {
                    STILL_SERVED
                })
            }
            _ => Ok(()),
        }
    }

    /// One pass: how it ended, and whether something stays that was not left open before. `None` when this instance
    /// writes no routes.
    fn compare(&self, db: &Database) -> Option<(Standing, bool)> {
        let root = self.directory.as_ref()?;
        let _turn = unpoisoned(&self.turn);
        let lock = locked(&self.lock_file, self.patience);
        // Before the database is read: what `edge` has noted belongs into this pass. Without the lock another process does it.
        let looked = match (&self.edge, &lock) {
            (Some(edge), Ok(_locked)) => edge.look(db),
            _ => Looked::All,
        };
        let marks_unread = matches!(looked, Looked::MarksUnread(_));
        // Read with the lock: whoever comes last has seen every write that came before.
        let mut standing = match db.serving() {
            Ok(serving) => self.pass(db, root, serving, (lock.is_ok(), looked)),
            Err(error) => Standing {
                unchecked: Some(format!(
                    "the sites cannot be read from the database: {error}"
                )),
                ..Standing::default()
            },
        };
        if let Err(reason) = &lock {
            // What has to go is gone for now. Nobody can promise that it stays so, so nobody gets a success.
            let _first = standing.unchecked.get_or_insert_with(|| reason.clone());
        }
        standing.marks_unread = marks_unread;
        standing.unknown_texts = db.unknown_texts().unwrap_or_default();
        let _line = self.report(&standing);
        let before = std::mem::replace(&mut *unpoisoned(&self.standing), standing.clone());
        let worse = standing.worse_than(&before);
        Some((standing, worse))
    }

    fn pass(
        &self,
        db: &Database,
        root: &Path,
        serving: Serving,
        (locked, reads): (bool, Looked),
    ) -> Standing {
        let Serving { routes, guarded } = serving;
        // Without the lock another process may write a newer file at this moment, so this one stays as it is.
        let left = match (&self.edge, reads) {
            (Some(_edge), Looked::FileUnknown(reason)) => Left {
                error: Some(reason),
                stale: Some(PathBuf::from(FILE_NAME)),
                closed: guarded.len(),
            },
            (Some(edge), reads) if locked => {
                let left = edge.follow(db, guarded.clone());
                if left == Left::default() {
                    edge.clear(db, &guarded);
                }
                match reads {
                    Looked::MarksUnread(reason) => Left {
                        error: Some(left.error.unwrap_or(reason)),
                        ..left
                    },
                    _ => left,
                }
            }
            _ => Left::default(),
        };
        let mut standing = Pass {
            disk: &*self.disk,
            root,
            locked,
            standing: Standing::default(),
        }
        .run(&routes);
        standing.left_open.extend(left.stale);
        standing.missing = standing.missing.saturating_add(left.closed);
        if let Some(error) = left.error {
            standing.note(error);
        }
        standing
    }

    /// Says in the log what is wrong, again and again while it lasts, and once that it is over. Names of sites are
    /// not in it: some are known only to those who have the link. Returns whether there was a line.
    fn report(&self, standing: &Standing) -> bool {
        if !standing.failed() {
            let over = unpoisoned(&self.standing).failed();
            if over {
                tracing::info!(target: "stuffcloud::routes", "the web server serves what the database says again");
            }
            return over;
        }
        let Some(suppressed) = self.log.admit() else {
            return false;
        };
        let reason = standing.unchecked.as_ref().or(standing.error.as_ref());
        tracing::error!(
            target: "stuffcloud::routes",
            still_served = standing.left_open.len(),
            not_served = standing.missing,
            reason = reason.map_or("", String::as_str),
            suppressed,
            "the web server does not serve what the database says; trying again (docs/adr/0050-routes-follow-the-database.md)"
        );
        true
    }
}

/// What a request or a command says that took a site away in the database only.
pub const STILL_SERVED: &str = "the change is saved, but a site may still be served as it was: its route could not be removed or checked; the server tries again until it is done, and the reason is in its log";

/// The same when the database was already as it was asked to be.
pub const STILL_THERE: &str = "nothing had to be changed, but a site may still be served that should not be: its route could not be removed or checked; the server tries again until it is done, and the reason is in its log";

/// One look of the keeper: a pass when one is due, the last one failed, or somebody has read a text that can be read once. Returns whether there was one.
async fn keep(state: &AppState, due: bool) -> bool {
    let (db, routes) = (state.database(), std::sync::Arc::clone(state.site_routes()));
    let now = state.now_millis();
    let look = move || {
        let read = || routes.edge.as_ref().is_some_and(|edge| edge.has_reads(&db));
        let due = due || routes.standing().failed() || read();
        if due {
            // What is wrong is in the log, the metrics and the readiness already.
            let _said = routes.apply(&db);
        }
        let wipe = db.next_wipe().ok().flatten();
        (due, wipe.is_some_and(|at| at <= now))
    };
    let (passed, wipe) = tokio::task::spawn_blocking(look).await.unwrap_or_default();
    if wipe {
        // The files of a text that was read have waited long enough.
        state.hosting().wake();
    }
    passed
}

/// Compares the routes with the database every `every` ticks, and at each tick while something is wrong, until the
/// task is aborted or the runtime stops. `None` when this instance writes no routes.
#[must_use]
pub fn spawn_keeper(state: AppState, tick: Duration, every: u32) -> Option<JoinHandle<()>> {
    if !state.site_routes().enabled() {
        return None;
    }
    Some(tokio::spawn(async move {
        let mut ticks = tokio::time::interval(tick);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // The start made a pass already.
        let _immediate = ticks.tick().await;
        let mut ticked: u32 = 0;
        loop {
            let _tick = ticks.tick().await;
            ticked = ticked.wrapping_add(1);
            let _passed = keep(&state, ticked.is_multiple_of(every)).await;
        }
    }))
}

#[cfg(test)]
#[path = "site_routes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "protected_sites_tests.rs"]
mod protected_tests;
