//! The file that tells `edge` which sites have a password (ADR 0060, ADR 0063), kept as the database says.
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

use stuffcloud_core::site_pass::{KEY_BYTES, PassKey};
use stuffcloud_db::{Database, DbError, EdgeMarks, GuardedSite};
use stuffcloud_edge_db::{
    Contents, DatedKey, EdgeDbError, FILE_NAME, MARK_BYTES, Mark, ProtectedSite,
};

use crate::site_routes::SiteRoutes;
use crate::state::{Clock, SystemClock};

/// After how many days another key signs.
pub const KEY_DAYS: u64 = 7;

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
    directory: PathBuf,
    clock: Arc<dyn Clock>,
    files: Box<dyn Files>,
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
        password_hash: site.password.hash,
        version: site.password.version,
    }
}

impl EdgeFile {
    /// The file in `directory`, which has to be there.
    #[must_use]
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            clock: Arc::new(SystemClock),
            files: Box::new(RealFiles),
        }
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
                return self.give_up(reason, None, &wanted);
            }
        };
        let known = old.as_ref().filter(|old| marks.know(&old.mark.0));
        match self.bring(db, &marks, known, &wanted) {
            Ok(()) => Left::default(),
            Err(Failure::Unsettled(reason)) => Left {
                error: Some(reason),
                ..Left::default()
            },
            Err(Failure::Unwritten(reason)) => self.give_up(reason, known, &wanted),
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

    /// The new file could not be written. `known` is the old one, if it was made from this database.
    fn give_up(&self, reason: String, known: Option<&Contents>, wanted: &[ProtectedSite]) -> Left {
        if let Some(old) = known
            && old.sites.iter().all(|site| wanted.contains(site))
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
