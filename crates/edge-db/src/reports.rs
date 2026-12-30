//! The reports about sites on their way from `edge` to `app` (H-11, #55; ADR 0060, decision 14; ADR 0082).
//!
//! - **`edge` puts a file into a directory of their own, `app` takes it away** once it is in its database. So nothing is lost while `app` is down.
//! - **A file with a whole name is whole.** It is written under another name, brought to the disk and renamed.
//! - **The directory has an end.** [`PER_HOST`] reports about one site wait at most, and [`GENERAL`] altogether. A site about which none waits
//!   gets a place up to [`MOST`], so many reports about some sites do not keep the first one about another out. Nothing that waits is ever
//!   pushed out.
//!
//! `app` reads the directory as something that a stranger wrote; that is in `app`.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use stuffcloud_core::site_report::{MAX_FILE_BYTES, Report, ReportId};

use crate::settle;

/// Reports about one site that wait for `app`.
pub const PER_HOST: usize = 20;

/// Files in the directory, beyond which only the first report about a site gets in.
pub const GENERAL: usize = 1_000;

/// Files in the directory. With [`MAX_FILE_BYTES`] for each that is 8 MiB.
pub const MOST: usize = 2_000;

/// What came of [`Mailbox::put`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// The report is on the disk.
    Kept,
    /// There is no place for it.
    Full,
}

/// The directory, for one side of `edge`. The other side has another one of these, so when both take the last place at the same moment there is one file more.
#[derive(Debug)]
pub struct Mailbox {
    directory: PathBuf,
    /// The host of each report that waits, so that no file is read twice. Held for a whole delivery: two at once would both get the last place.
    waiting: Mutex<HashMap<ReportId, String>>,
}

/// The host in the file of a report. One that cannot be read belongs to no site, and takes a place all the same.
fn host_in(file: &Path) -> String {
    let mut bytes = Vec::new();
    let most = u64::try_from(MAX_FILE_BYTES).unwrap_or(u64::MAX);
    let _read = fs::File::open(file)
        .and_then(|file| file.take(most.saturating_add(1)).read_to_end(&mut bytes));
    Report::from_file(&bytes).map_or_else(String::new, |report| report.host)
}

/// Brings `bytes` to the disk as a new file that the group of the directory can read: `app` is in it (ADR 0060).
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(fs::Permissions::from_mode(0o640))?;
    }
    file.write_all(bytes)?;
    file.sync_all()
}

impl Mailbox {
    /// The reports go into `directory`.
    #[must_use]
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            waiting: Mutex::default(),
        }
    }

    /// The names in the directory, as many as there may be at most, and the hosts of the reports among them.
    fn look(&self, waiting: &mut HashMap<ReportId, String>) -> io::Result<usize> {
        let names: Vec<OsString> = fs::read_dir(&self.directory)?
            .take(MOST)
            .map(|entry| Ok(entry?.file_name()))
            .collect::<io::Result<_>>()?;
        let ids: Vec<ReportId> = names
            .iter()
            .filter_map(|name| ReportId::of_file(name.to_str()?))
            .collect();
        let now = ids.into_iter().map(|id| {
            let host = waiting
                .remove(&id)
                .unwrap_or_else(|| host_in(&self.directory.join(id.file_name())));
            (id, host)
        });
        let now: HashMap<_, _> = now.collect();
        *waiting = now;
        Ok(names.len())
    }

    /// Hands a report on. `id` is random.
    ///
    /// # Errors
    ///
    /// What the file system says. When only the last step failed the report may be there all the same.
    pub fn put(&self, id: ReportId, report: &Report) -> io::Result<Delivery> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let files = self.look(&mut waiting)?;
        let about_it = waiting.values().filter(|host| **host == report.host);
        let most = match about_it.count() {
            0 => MOST,
            1..PER_HOST => GENERAL,
            _ => 0,
        };
        if files >= most {
            return Ok(Delivery::Full);
        }
        let new = self.directory.join(id.new_file_name());
        let whole = write_new(&new, &report.to_file())
            .and_then(|()| fs::rename(&new, self.directory.join(id.file_name())));
        if let Err(error) = whole {
            // What cannot be removed now, `app` removes later.
            let _gone = fs::remove_file(&new);
            return Err(error);
        }
        let _new = waiting.insert(id, report.host.clone());
        settle(&self.directory)?;
        Ok(Delivery::Kept)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use stuffcloud_core::site_report::Reason;

    use super::*;

    fn id(number: u128) -> ReportId {
        ReportId::from_bytes(number.to_be_bytes())
    }

    fn about(host: &str) -> Report {
        Report {
            host: host.to_owned(),
            reason: Reason::Malware,
            note: "a note".to_owned(),
            at: 7,
        }
    }

    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Puts so many files into the directory that are no reports.
    fn fill(directory: &Path, files: usize) {
        for number in 0..files {
            fs::write(directory.join(format!("x{number}")), "").unwrap();
        }
    }

    #[test]
    fn a_report_is_one_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let report = about("a.example.org");
        let mailbox = Mailbox::new(dir.path().to_owned());
        assert_eq!(mailbox.put(id(5), &report).unwrap(), Delivery::Kept);
        assert_eq!(names(dir.path()), [id(5).file_name()]);
        let file = dir.path().join(id(5).file_name());
        assert_eq!(Report::from_file(&fs::read(&file).unwrap()), Some(report));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o7777, 0o640);
        }
    }

    #[test]
    fn a_site_has_so_many_places_also_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut mailbox = Mailbox::new(dir.path().to_owned());
        for number in 0..PER_HOST {
            if number == 10 {
                mailbox = Mailbox::new(dir.path().to_owned());
            }
            let number = u128::try_from(number).unwrap();
            let put = mailbox.put(id(number), &about("a.example.org")).unwrap();
            assert_eq!(put, Delivery::Kept);
        }
        let again = |mailbox: &Mailbox| mailbox.put(id(99), &about("a.example.org")).unwrap();
        assert_eq!(again(&mailbox), Delivery::Full);
        assert_eq!(again(&Mailbox::new(dir.path().to_owned())), Delivery::Full);
        assert_eq!(names(dir.path()).len(), PER_HOST);
        let other = mailbox.put(id(50), &about("b.example.org")).unwrap();
        assert_eq!(other, Delivery::Kept);
        // `app` has taken one over.
        fs::remove_file(dir.path().join(id(3).file_name())).unwrap();
        assert_eq!(again(&mailbox), Delivery::Kept);
        assert_eq!(again(&mailbox), Delivery::Full);
    }

    #[test]
    fn the_first_report_about_a_site_gets_in_longer() {
        let dir = tempfile::tempdir().unwrap();
        let mailbox = Mailbox::new(dir.path().to_owned());
        fill(dir.path(), GENERAL - 2);
        for (number, host, delivery) in [
            (1, "a.example.org", Delivery::Kept),
            (2, "a.example.org", Delivery::Kept),
            (3, "a.example.org", Delivery::Full),
            (4, "b.example.org", Delivery::Kept),
            (5, "b.example.org", Delivery::Full),
        ] {
            let put = mailbox.put(id(number), &about(host)).unwrap();
            assert_eq!(put, delivery, "{number}");
        }
        fill(dir.path(), MOST - 4);
        for (number, delivery) in [(6, Delivery::Kept), (7, Delivery::Full)] {
            let host = format!("c{number}.example.org");
            let put = mailbox.put(id(number), &about(&host)).unwrap();
            assert_eq!(put, delivery, "{number}");
        }
        assert_eq!(names(dir.path()).len(), MOST);
    }

    #[test]
    fn a_file_that_is_no_report_takes_a_place_of_no_site() {
        let dir = tempfile::tempdir().unwrap();
        for number in 0..30 {
            fs::write(dir.path().join(id(number).file_name()), "{").unwrap();
        }
        let mailbox = Mailbox::new(dir.path().to_owned());
        let put = mailbox.put(id(77), &about("a.example.org")).unwrap();
        assert_eq!(put, Delivery::Kept);
    }

    #[test]
    fn of_many_at_once_no_more_get_in_than_there_are_places() {
        let dir = tempfile::tempdir().unwrap();
        let mailbox = Mailbox::new(dir.path().to_owned());
        let start = Barrier::new(30);
        let kept: usize = std::thread::scope(|scope| {
            let all: Vec<_> = (0..30)
                .map(|number| {
                    let (mailbox, start) = (&mailbox, &start);
                    scope.spawn(move || {
                        let _all = start.wait();
                        mailbox.put(id(number), &about("a.example.org")).unwrap()
                    })
                })
                .collect();
            all.into_iter()
                .map(|one| usize::from(one.join().unwrap() == Delivery::Kept))
                .sum()
        });
        assert_eq!(kept, PER_HOST);
        assert_eq!(names(dir.path()).len(), PER_HOST);
    }

    #[test]
    fn what_cannot_be_written_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let gone = Mailbox::new(dir.path().join("gone"));
        assert!(gone.put(id(1), &about("a.example.org")).is_err());
        // Something has its name already, so the last step fails.
        fs::create_dir(dir.path().join(id(1).file_name())).unwrap();
        let mailbox = Mailbox::new(dir.path().to_owned());
        assert!(mailbox.put(id(1), &about("a.example.org")).is_err());
        assert_eq!(names(dir.path()), [id(1).file_name()]);
    }
}
