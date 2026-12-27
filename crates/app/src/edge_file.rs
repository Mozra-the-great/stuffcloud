//! The file that tells `edge` which sites have a password, and which texts can be read once (ADR 0060, ADR 0063), kept as the database says.
//!
//! [`crate::site_routes`] calls `EdgeFile::follow` in each of its passes, with its lock and with what it has read from the
//! database, **before** it changes a route. So every site with a password is known to `edge` when Caddy begins to ask for it, and one
//! that is over is forgotten first: in between, or after a crash there, it answers `404` and is never open.
//!
//! - **The file is written only when something changed,** as a whole ([`stuffcloud_edge_db::write`]).
//! - **What cannot be written must not stay wrong.** When the old file still says something that is over (a site that is gone,
//!   an old password, keys that were replaced), it is deleted, which closes every site with a password until a
//!   pass succeeds. When it only lacks something new, it stays: a full disk alone closes no site.
//! - **The keys are in this file only.** A new one signs every [`KEY_DAYS`] days; the one before counts for as long as a pass that it
//!   signed. A file that is missing, cannot be read, or was not made from this database ([`EdgeMarks`]) gives no
//!   keys, so new ones are made and every visitor has to give the password again.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use stuffcloud_core::read_once::ReadId;
use stuffcloud_core::site_pass::{KEY_BYTES, PassKey};
use stuffcloud_db::{Database, DbError, EdgeMarks, EdgeOrigin, GuardedSite, GuardedText};
use stuffcloud_edge_db::{
    Contents, DatedKey, EdgeDbError, FILE_NAME, MARK_BYTES, Mark, Once, Password, ProtectedSite,
    marks,
};

use crate::sampler::LogSampler;
use crate::site_routes::SiteRoutes;
use crate::state::{Clock, SystemClock};

/// After how many days another key signs.
pub const KEY_DAYS: u64 = 7;

/// How often one line about the marks may be in the log.
const LOG_INTERVAL: Duration = Duration::from_mins(1);

const KEY_MS: u64 = KEY_DAYS * 24 * 60 * 60 * 1000;

/// For how long a key counts after the next one was made: a pass that it signed last ends then
/// ([`stuffcloud_core::site_pass::PASS_SECONDS`]).
const OLD_KEY_MS: u64 = 12 * 60 * 60 * 1000;

/// What happens to the file, so that tests can make each step fail.
pub(crate) trait Files: Send + Sync + fmt::Debug {
    fn read(&self, directory: &Path) -> Result<Contents, EdgeDbError>;
    fn write(&self, directory: &Path, contents: &Contents) -> Result<(), EdgeDbError>;
    fn settle(&self, directory: &Path) -> io::Result<()>;
    fn remove(&self, directory: &Path) -> io::Result<()>;

    fn mark_of(&self, directory: &Path) -> Result<Option<Mark>, EdgeDbError> {
        stuffcloud_edge_db::mark_of(directory)
    }

    fn marked_at(&self, marks: &Path, id: ReadId) -> io::Result<Option<i64>> {
        marks::marked_at(marks, id)
    }

    fn list_marks(&self, marks: &Path, limit: usize) -> io::Result<(Vec<ReadId>, usize)> {
        marks::list(marks, limit)
    }

    fn remove_mark(&self, marks: &Path, id: ReadId) -> io::Result<()> {
        marks::remove(marks, id)
    }

    /// Whether `edge` gets the file through the group of the directory.
    fn has_its_group(&self, directory: &Path) -> bool {
        stuffcloud_edge_db::has_its_group(directory)
    }
}

#[derive(Debug)]
struct RealFiles;

impl Files for RealFiles {
    fn read(&self, directory: &Path) -> Result<Contents, EdgeDbError> {
        stuffcloud_edge_db::read(directory)
    }

    fn write(&self, directory: &Path, contents: &Contents) -> Result<(), EdgeDbError> {
        stuffcloud_edge_db::write(directory, contents)
    }

    fn settle(&self, directory: &Path) -> io::Result<()> {
        stuffcloud_edge_db::settle(directory)
    }

    fn remove(&self, directory: &Path) -> io::Result<()> {
        stuffcloud_edge_db::remove(directory)
    }
}

/// How the file compares with the database after a pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Left {
    /// What went wrong. Names no site.
    pub(crate) error: Option<String>,
    /// The file may still say something that is over, and could not be deleted.
    pub(crate) stale: Option<PathBuf>,
    /// Sites with a password that `edge` does not know, or not as they are: nobody gets in.
    pub(crate) closed: usize,
}

/// Why a pass did not end as it should, as a sentence.
#[derive(Debug)]
enum Failure {
    /// The file is not as it should be.
    Unwritten(String),
    /// The file is right. What is missing is that it lasts, or that the database knows it.
    Unsettled(String),
}

fn unwritten(error: impl fmt::Display) -> Failure {
    Failure::Unwritten(format!("the file of edge cannot be written: {error}"))
}

fn unsettled(error: impl fmt::Display) -> Failure {
    Failure::Unsettled(format!(
        "the file of edge is written, but not everything about it is saved: {error}"
    ))
}

/// The file in its directory.
#[derive(Debug)]
pub struct EdgeFile {
    /// `STUFFCLOUD_EDGE_DIR`.
    pub(crate) directory: PathBuf,
    /// `STUFFCLOUD_EDGE_MARKS_DIR`; `None`: no text can be read once.
    pub(crate) marks: Option<PathBuf>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) files: Box<dyn Files>,
    /// For what `crate::text_reads` says about the marks.
    pub(crate) log: LogSampler,
}

fn random<const N: usize>() -> Result<[u8; N], Failure> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(unwritten)?;
    Ok(bytes)
}

/// The keys that belong into the file at `now` (Unix milliseconds), made from those that are in it. The clock can have been wrong
/// in either direction, so what counts is how far apart two times are.
fn keys(old: &[DatedKey], now: i64) -> Result<Vec<DatedKey>, Failure> {
    let mut keys = old.to_vec();
    if keys
        .last()
        .is_none_or(|newest| newest.made_at.abs_diff(now) >= KEY_MS)
    {
        keys.push(DatedKey {
            key: PassKey::new(random::<KEY_BYTES>()?),
            made_at: now,
        });
    }
    let next: Vec<i64> = keys.iter().skip(1).map(|key| key.made_at).collect();
    let next = next.into_iter().map(Some).chain([None]);
    Ok(keys
        .into_iter()
        .zip(next)
        .filter(|(_key, next)| next.is_none_or(|made_at| made_at.abs_diff(now) < OLD_KEY_MS))
        .map(|(key, _next)| key)
        .collect())
}

fn protected(site: GuardedSite) -> ProtectedSite {
    ProtectedSite {
        host: site.host,
        public: site.public,
        password: site.password.map(|password| Password {
            hash: password.hash,
            version: password.version,
        }),
        once: site.once.map(|once| match once {
            GuardedText::Unread(id) => Once::Unread(id),
            GuardedText::Read => Once::Read,
            GuardedText::Unknown => Once::Unknown,
        }),
    }
}

impl EdgeFile {
    /// The file in `directory`, which has to be there.
    #[must_use]
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            marks: None,
            clock: Arc::new(SystemClock),
            files: Box::new(RealFiles),
            log: LogSampler::new(LOG_INTERVAL),
        }
    }

    /// The same with a directory for the marks of texts that were read.
    #[must_use]
    pub fn with_marks(mut self, marks: Option<PathBuf>) -> Self {
        self.marks = marks;
        self
    }

    /// The same with another clock.
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// The same with other steps.
    #[cfg(test)]
    pub(crate) fn with_files(mut self, files: Box<dyn Files>) -> Self {
        self.files = files;
        self
    }

    /// Brings the file to the sites `wanted`, which are sorted by host. Whoever calls this has the lock of the routes, and had it
    /// before it read `wanted` (ADR 0060, decision 4).
    pub(crate) fn follow(&self, db: &Database, wanted: Vec<GuardedSite>) -> Left {
        let wanted: Vec<ProtectedSite> = wanted.into_iter().map(protected).collect();
        // Whatever is wrong with the old one: it is replaced.
        let old = self.files.read(&self.directory).ok();
        let marks = match db.edge_marks() {
            Ok(marks) => marks,
            Err(error) => {
                let reason =
                    format!("the database does not say which file of edge is its own: {error}");
                return self.give_up(db, reason, None, &wanted);
            }
        };
        let known = old.as_ref().filter(|old| marks.know(&old.mark.0));
        match self.bring(db, &marks, known, &wanted) {
            Ok(()) => Left::default(),
            Err(Failure::Unsettled(reason)) => Left {
                error: Some(reason),
                ..Left::default()
            },
            Err(Failure::Unwritten(reason)) => self.give_up(db, reason, known, &wanted),
        }
    }

    fn bring(
        &self,
        db: &Database,
        marks: &EdgeMarks,
        known: Option<&Contents>,
        wanted: &[ProtectedSite],
    ) -> Result<(), Failure> {
        let old_keys = known.map_or(&[][..], |old| &old.keys);
        let keys = keys(old_keys, self.clock.now_millis())?;
        let last = known.map(|old| old.mark.0);
        if let Some(old) = known
            && old.sites == wanted
            && old.keys == keys
            // An operator gave the directory to another group: the same once more, so that `edge` can read it.
            && self.files.has_its_group(&self.directory)
        {
            let settled = EdgeMarks { last, next: None };
            // The last writer was cut off, or could not finish.
            if *marks != settled {
                self.files.settle(&self.directory).map_err(unsettled)?;
                let _moved = db.move_edge_marks(marks, &settled).map_err(unsettled)?;
            }
            return Ok(());
        }
        let mark = random::<MARK_BYTES>()?;
        let on_its_way = EdgeMarks {
            last,
            next: Some(mark),
        };
        // First the database: a file that it does not know counts as one of another database.
        if !db.move_edge_marks(marks, &on_its_way).map_err(unwritten)? {
            return Err(unwritten("new keys were asked for at the same moment"));
        }
        let contents = Contents {
            mark: Mark(mark),
            sites: wanted.to_vec(),
            keys,
        };
        self.files
            .write(&self.directory, &contents)
            .map_err(unwritten)?;
        // When somebody asked for new keys meanwhile, nothing moves: this file is one of another database then, and whoever asked
        // makes the next pass.
        let _moved = db
            .move_edge_marks(
                &on_its_way,
                &EdgeMarks {
                    last: Some(mark),
                    next: None,
                },
            )
            .map_err(unsettled)?;
        Ok(())
    }

    /// Whether the old entry `site` is right but for a text that counts as read since, and shows nobody that text: the mark of `edge` is there, or
    /// it was locked already.
    fn only_lacks_a_read(&self, site: &ProtectedSite, wanted: &[ProtectedSite]) -> bool {
        let is_closed = match (site.once, &self.marks) {
            (Some(Once::Unknown), _) => true,
            (Some(Once::Unread(id)), Some(marks)) => {
                matches!(self.files.marked_at(marks, id), Ok(Some(_)))
            }
            _ => false,
        };
        let read = ProtectedSite {
            once: Some(Once::Read),
            ..site.clone()
        };
        is_closed && wanted.contains(&read)
    }

    /// The new file could not be written. `known` is the old one, if it was made from this database.
    fn give_up(
        &self,
        db: &Database,
        reason: String,
        known: Option<&Contents>,
        wanted: &[ProtectedSite],
    ) -> Left {
        if let Some(old) = known
            && old
                .sites
                .iter()
                .all(|site| wanted.contains(site) || self.only_lacks_a_read(site, wanted))
        {
            return Left {
                error: Some(reason),
                stale: None,
                // Without its group `edge` can read none of it.
                closed: if self.files.has_its_group(&self.directory) {
                    wanted.len().saturating_sub(old.sites.len())
                } else {
                    wanted.len()
                },
            };
        }
        // So nobody takes it for lost. Should that fail, nobody gets the texts that can be read once until the operator says what they are, and the file goes all the same.
        let _noted = db.edge_origin().and_then(|origin| {
            db.set_edge_origin(&EdgeOrigin {
                deleted: true,
                ..origin
            })
        });
        match self.files.remove(&self.directory) {
            Ok(()) => Left {
                error: Some(reason),
                stale: None,
                closed: wanted.len(),
            },
            Err(cause) => Left {
                error: Some(format!("{reason}; nor can the old one be deleted: {cause}")),
                stale: Some(PathBuf::from(FILE_NAME)),
                closed: wanted.len(),
            },
        }
    }
}

/// Whether `edge` can only read its file with the group of `app`: the directory has no other one, as before #104. Then nothing but the
/// mounts keeps `edge` from whatever else that group may read.
pub(crate) fn lends_own_group(directory: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(directory)
            .is_ok_and(|found| found.gid() == rustix::process::getegid().as_raw())
    }
    #[cfg(not(unix))]
    {
        let _no_groups = directory;
        false
    }
}

/// Whether somebody besides `app` may write into the directory, and so put another file there or take ours away.
pub(crate) fn others_may_write(directory: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(directory).is_ok_and(|found| found.mode() & 0o022 != 0)
    }
    #[cfg(not(unix))]
    {
        let _no_modes = directory;
        false
    }
}

/// Whether this database has something to say to `edge`, and `routes` does not know where. A database that cannot be read may have.
pub(crate) fn lacks_edge(routes: &SiteRoutes, db: &Database) -> bool {
    let needed = || -> Result<bool, DbError> {
        Ok(db.edge_marks()? != EdgeMarks::default() || !db.serving()?.guarded.is_empty())
    };
    !routes.can_protect() && needed().unwrap_or(true)
}

#[cfg(test)]
#[path = "edge_file_tests.rs"]
pub(crate) mod tests;
