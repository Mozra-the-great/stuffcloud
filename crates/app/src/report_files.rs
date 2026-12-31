//! Takes the reports about sites over that `edge` left in `STUFFCLOUD_EDGE_REPORTS_DIR` (H-11, #55, ADR 0082).
//!
//! - **A report is in the database before its file goes.** So nothing is lost when the app stops in between, and the random name of the file says
//!   that a report is there already. One that was only counted could be counted twice then; nothing else can happen.
//! - **What is in the directory was written by somebody who may have broken into `edge`.** Only a regular file with the name of a report is opened, no
//!   link is followed, and at most [`MAX_FILE_BYTES`] of it are read. What is no report is deleted when it has the name of one, and left alone otherwise:
//!   the variable may name the wrong directory.
//! - **One pass has an end** ([`FILES_PER_PASS`]), and the database is free between two reports.
//! - The log has numbers only: no address, no name of a file and not a word of a report.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use stuffcloud_core::site_report::{MAX_FILE_BYTES, Report, ReportId};
use stuffcloud_db::{Database, DbError, Taken};
use tokio::task::JoinHandle;
use utoipa::ToSchema;

use crate::sampler::LogSampler;
use crate::state::AppState;

/// How often the app looks for new reports.
pub const TAKE_EVERY: Duration = Duration::from_secs(5);

/// The most files that one pass deals with.
pub const FILES_PER_PASS: usize = 200;

/// The most names that one pass looks at, twice as many as `edge` ever leaves there ([`stuffcloud_edge_db::reports::MOST`]).
const NAMES_PER_PASS: usize = 4_000;

/// A file that `edge` began and did not finish is given up after this time.
const UNFINISHED_FOR: Duration = Duration::from_hours(1);

/// At most one log line per this interval about what goes wrong.
const LOG_INTERVAL: Duration = Duration::from_mins(10);

/// Whether reports about sites arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Intake {
    /// This instance takes no reports: its operator has not set `STUFFCLOUD_EDGE_REPORTS_DIR`.
    Off,
    /// They arrive.
    On,
    /// The directory of the reports cannot be read. `edge` keeps some of them, and turns people away once there are too many.
    Failing,
}

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pass {
    /// Reports that the database has now, those included that are only counted and those about no site.
    pub taken: usize,
    /// Files with the name of a report that were none.
    pub damaged: usize,
    /// Files that could not be read or not be deleted, or for which the database has no place. They stay, and the next pass tries again. One more when there are so many names that the pass
    /// did not look at all of them.
    pub stuck: usize,
}

/// The files that are still there after a pass.
#[derive(Debug, Default)]
struct Known {
    /// Those that are dealt with and could not be deleted, so that no report counts twice.
    done: HashSet<ReportId>,
    /// Those that the database had no place for.
    waiting: HashSet<ReportId>,
}

/// The directory of the reports.
#[derive(Debug)]
pub struct ReportFiles {
    directory: Option<PathBuf>,
    known: Mutex<Known>,
    log: LogSampler,
}

impl Default for ReportFiles {
    fn default() -> Self {
        Self::new(None)
    }
}

/// What a file turned out to be.
#[derive(Debug, PartialEq, Eq)]
enum Content {
    Report(Report),
    Damaged,
    /// Somebody has deleted it since the directory was read.
    Gone,
}

/// Opens a file, never a link. A pipe does not hold the pass up either.
fn open(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, open};
        // Read-only is the default (`RDONLY` is 0).
        let flags = OFlags::NOFOLLOW
            .union(OFlags::NONBLOCK)
            .union(OFlags::CLOEXEC);
        Ok(File::from(open(path, flags, Mode::empty())?))
    }
    #[cfg(not(unix))]
    File::open(path)
}

/// Reads one file.
fn read(path: &Path) -> io::Result<Content> {
    content_of(path).or_else(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            Ok(Content::Gone)
        } else {
            Err(error)
        }
    })
}

/// What is in a file that is there.
fn content_of(path: &Path) -> io::Result<Content> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Ok(Content::Damaged);
    }
    let file = open(path)?;
    // It may be another one by now.
    if !file.metadata()?.is_file() {
        return Ok(Content::Damaged);
    }
    let most = u64::try_from(MAX_FILE_BYTES).unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    let _read = file.take(most.saturating_add(1)).read_to_end(&mut bytes)?;
    Ok(Report::from_file(&bytes).map_or(Content::Damaged, Content::Report))
}

/// Whether `edge` began this file so long ago that it will not finish it.
fn is_given_up(path: &Path, now: SystemTime) -> bool {
    fs::symlink_metadata(path)
        .and_then(|data| data.modified())
        .ok()
        .and_then(|begun| now.duration_since(begun).ok())
        .is_some_and(|age| age >= UNFINISHED_FOR)
}

/// Deletes a file; one that is gone already is no error.
fn delete(path: &Path) -> bool {
    fs::remove_file(path).map_or_else(|error| error.kind() == io::ErrorKind::NotFound, |()| true)
}

impl ReportFiles {
    /// The reports lie in `directory`; `None`: there are none on this instance.
    #[must_use]
    pub fn new(directory: Option<PathBuf>) -> Self {
        Self {
            directory,
            known: Mutex::default(),
            log: LogSampler::new(LOG_INTERVAL),
        }
    }

    /// Whether reports arrive, as it is right now.
    #[must_use]
    pub fn intake(&self) -> Intake {
        match &self.directory {
            None => Intake::Off,
            Some(directory) if fs::read_dir(directory).is_ok() => Intake::On,
            Some(_unreadable) => Intake::Failing,
        }
    }

    /// Takes the reports over that wait. `now` is in Unix milliseconds, `clock` the time that the file system has.
    ///
    /// # Errors
    ///
    /// The directory cannot be read, or the database cannot take a report: the reason. What is not taken over stays.
    pub fn take_over(&self, db: &Database, now: i64, clock: SystemTime) -> Result<Pass, String> {
        let mut pass = Pass::default();
        let Some(directory) = &self.directory else {
            return Ok(pass);
        };
        let names: Vec<String> = fs::read_dir(directory)
            .and_then(|entries| {
                entries
                    .take(NAMES_PER_PASS)
                    .map(|entry| Ok(entry?.file_name()))
                    .collect::<io::Result<Vec<_>>>()
            })
            .map_err(|error| format!("the directory cannot be read: {error}"))?
            .into_iter()
            .filter_map(|name| name.into_string().ok())
            .collect();
        if names.len() >= NAMES_PER_PASS {
            // There may be reports among the others.
            pass.stuck = 1;
        }
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let Known { done, waiting } = &mut *known;
        let ids: Vec<ReportId> = names
            .iter()
            .filter_map(|name| ReportId::of_file(name))
            .collect();
        let there: HashSet<ReportId> = ids.iter().copied().collect();
        done.retain(|id| there.contains(id));
        waiting.retain(|id| there.contains(id));
        // Those that stay every time must not take the places of the others: of one that is only counted, too.
        let (old, new): (Vec<_>, Vec<_>) = ids.into_iter().partition(|id| done.contains(id));
        let (full, new): (Vec<_>, Vec<_>) = new.into_iter().partition(|id| waiting.contains(id));
        for id in new.into_iter().chain(full).chain(old).take(FILES_PER_PASS) {
            let path = directory.join(id.file_name());
            if !done.contains(&id) {
                match read(&path) {
                    Ok(Content::Report(report)) => {
                        let taken = db
                            .take_report(id, &report, now)
                            .map_err(|error: DbError| error.to_string())?;
                        if taken == Taken::Full {
                            // The directory fills up then, and visitors read that their report was not saved.
                            pass.stuck = pass.stuck.saturating_add(1);
                            let _new = waiting.insert(id);
                            continue;
                        }
                        pass.taken = pass.taken.saturating_add(1);
                    }
                    Ok(Content::Damaged) => pass.damaged = pass.damaged.saturating_add(1),
                    Ok(Content::Gone) => continue,
                    Err(_unreadable) => {
                        pass.stuck = pass.stuck.saturating_add(1);
                        continue;
                    }
                }
            }
            if delete(&path) {
                let _was_there = done.remove(&id);
            } else {
                pass.stuck = pass.stuck.saturating_add(1);
                let _new = done.insert(id);
            }
        }
        for name in names
            .iter()
            .filter(|name| ReportId::of_new_file(name).is_some())
        {
            let path = directory.join(name);
            if is_given_up(&path, clock) && !delete(&path) {
                pass.stuck = pass.stuck.saturating_add(1);
            }
        }
        Ok(pass)
    }

    /// Says in the log what a pass could not do, not every time.
    fn note(&self, outcome: &Result<Pass, String>) {
        let reason = match outcome {
            Ok(Pass {
                stuck: 0,
                damaged: 0,
                ..
            }) => return,
            Ok(pass) => format!(
                "{} files could not be read or deleted, or wait because there are too many reports, and {} were damaged and are gone",
                pass.stuck, pass.damaged
            ),
            Err(reason) => reason.clone(),
        };
        if let Some(suppressed) = self.log.admit() {
            tracing::warn!(target: "stuffcloud::reports", %reason, suppressed, "not every report about a site was taken over from edge (docs/EDGE.md)");
        }
    }
}

/// One pass, and what the metrics say about the reports. `None`: the database does not answer.
pub async fn take_over_once(state: &AppState) -> Option<Result<Pass, String>> {
    let files = std::sync::Arc::clone(state.report_files());
    let now = state.now_millis();
    let passed = state
        .db(move |db| {
            let outcome = files.take_over(db, now, SystemTime::now());
            Ok((outcome, db.open_cases()?))
        })
        .await;
    match passed {
        Ok((outcome, open)) => {
            state.report_files().note(&outcome);
            let is_stuck = outcome.as_ref().map_or(true, |pass| pass.stuck > 0);
            state.metrics().set_reports(open, is_stuck);
            Some(outcome)
        }
        Err(_logged) => None,
    }
}

/// Takes the reports over every `interval` until the task is aborted or the runtime stops.
#[must_use]
pub fn spawn_report_keeper(state: AppState, interval: Duration) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(interval);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let _tick = ticks.tick().await;
            // What went wrong is in the log already.
            let _said = take_over_once(&state).await;
        }
    })
}

#[cfg(test)]
#[path = "report_files_tests.rs"]
mod tests;
