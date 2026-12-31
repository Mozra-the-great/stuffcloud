//! Tests of [`crate::report_files`].

use std::time::UNIX_EPOCH;

use stuffcloud_core::site_report::Reason;

use super::*;
use crate::cli_sites::tests::instance;

const NOW: i64 = 1_800_000_000_000;
const HOST: &str = "garden.example.org";

struct Scene {
    dir: tempfile::TempDir,
    db: Database,
    reports: PathBuf,
    files: ReportFiles,
}

fn id(number: u128) -> ReportId {
    ReportId::from_bytes(number.to_be_bytes())
}

fn about(host: &str) -> Report {
    Report {
        host: host.to_owned(),
        reason: Reason::Malware,
        note: "a note".to_owned(),
        at: NOW,
    }
}

const fn passed(taken: usize, damaged: usize, stuck: usize) -> Pass {
    Pass {
        taken,
        damaged,
        stuck,
    }
}

impl Scene {
    fn new() -> Self {
        let (dir, _env, db) = instance();
        let reports = dir.path().join("reports");
        fs::create_dir(&reports).unwrap();
        Self {
            dir,
            db,
            files: ReportFiles::new(Some(reports.clone())),
            reports,
        }
    }

    fn leave(&self, number: u128, report: &Report) {
        fs::write(self.reports.join(id(number).file_name()), report.to_file()).unwrap();
    }

    fn pass(&self) -> Pass {
        let clock = SystemTime::now();
        self.files.take_over(&self.db, NOW, clock).unwrap()
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.reports)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// How many reports about the garden there are: kept, and only counted.
    fn known(&self) -> (usize, u64) {
        self.db.report_case(1).unwrap().map_or((0, 0), |case| {
            let counted = case.reports.iter().map(|report| report.not_kept).sum();
            (case.reports.len(), counted)
        })
    }
}

#[test]
fn a_report_is_taken_over_once_and_its_file_goes() {
    let scene = Scene::new();
    assert_eq!(scene.pass(), Pass::default());
    scene.leave(1, &about(HOST));
    scene.leave(2, &about(HOST));
    scene.leave(3, &about("nobody.example.org"));
    assert_eq!(scene.pass(), passed(3, 0, 0));
    assert_eq!((scene.names(), scene.known()), (Vec::new(), (2, 0)));
    // The app stopped between the database and the file.
    scene.leave(1, &about(HOST));
    assert_eq!(scene.pass(), passed(1, 0, 0));
    assert_eq!((scene.names(), scene.known()), (Vec::new(), (2, 0)));
}

#[test]
fn what_is_no_report_goes_and_what_has_another_name_stays() {
    let scene = Scene::new();
    let file = |name: &str, content: &[u8]| fs::write(scene.reports.join(name), content).unwrap();
    file(&id(1).file_name(), b"{");
    file(&id(2).file_name(), b"");
    let long = [&about(HOST).to_file()[..], &b" ".repeat(MAX_FILE_BYTES)].concat();
    file(&id(3).file_name(), &long);
    file("notes.txt", b"of the operator");
    file("0.json", b"{");
    fs::create_dir(scene.reports.join("lost+found")).unwrap();
    assert_eq!(scene.pass(), passed(0, 3, 0));
    assert_eq!(scene.names(), ["0.json", "lost+found", "notes.txt"]);
    assert_eq!(scene.known(), (0, 0));
}

#[test]
fn a_file_that_was_not_finished_is_given_up_after_an_hour() {
    let scene = Scene::new();
    let path = scene.reports.join(id(1).new_file_name());
    fs::write(&path, "{").unwrap();
    let begun = fs::metadata(&path).unwrap().modified().unwrap();
    let hour = Duration::from_hours(1);
    let at = |clock| {
        let pass = scene.files.take_over(&scene.db, NOW, clock).unwrap();
        assert_eq!(pass, Pass::default());
        path.exists()
    };
    assert!(at(UNIX_EPOCH));
    assert!(at(begun + hour - Duration::from_millis(1)));
    assert!(!at(begun + hour));
}

#[test]
fn a_pass_has_an_end() {
    let scene = Scene::new();
    for number in 0..201 {
        scene.leave(number, &about(HOST));
    }
    assert_eq!(scene.pass(), passed(200, 0, 0));
    assert_eq!(scene.names().len(), 1);
    assert_eq!(scene.pass(), passed(1, 0, 0));
    // Twenty are kept.
    assert_eq!((scene.names(), scene.known()), (Vec::new(), (20, 181)));
}

/// More names than `edge` would ever leave there may hide a report.
#[test]
fn too_many_names_are_said() {
    let scene = Scene::new();
    for number in 0..3_999 {
        fs::write(scene.reports.join(format!("x{number}")), "").unwrap();
    }
    assert_eq!(scene.pass(), Pass::default());
    fs::write(scene.reports.join("one-more"), "").unwrap();
    assert_eq!(scene.pass(), passed(0, 0, 1));
}

#[test]
fn a_directory_that_cannot_be_read_is_said() {
    let scene = Scene::new();
    assert_eq!(scene.files.intake(), Intake::On);
    let off = ReportFiles::default();
    assert_eq!(off.intake(), Intake::Off);
    let clock = SystemTime::now();
    assert_eq!(off.take_over(&scene.db, NOW, clock), Ok(Pass::default()));
    fs::remove_dir(&scene.reports).unwrap();
    assert_eq!(scene.files.intake(), Intake::Failing);
    let reason = scene.files.take_over(&scene.db, NOW, clock).unwrap_err();
    assert!(
        reason.starts_with("the directory cannot be read: "),
        "{reason}"
    );
}

/// A report stays while the database cannot take it.
#[test]
fn nothing_goes_that_the_database_does_not_have() {
    let scene = Scene::new();
    scene.leave(1, &about(HOST));
    let empty = tempfile::tempdir().unwrap();
    // No migration ran here.
    let other = Database::open(&empty.path().join("empty.sqlite3")).unwrap();
    let clock = SystemTime::now();
    assert!(scene.files.take_over(&other, NOW, clock).is_err());
    assert_eq!(scene.names(), [id(1).file_name()]);
    assert_eq!(scene.pass(), passed(1, 0, 0));
    assert_eq!(scene.known(), (1, 0));
}

/// Neither a link nor a pipe nor a directory is opened, whatever its name is.
#[cfg(unix)]
#[test]
fn only_files_are_read() {
    let scene = Scene::new();
    let outside = scene.reports.parent().unwrap().join("outside");
    fs::write(&outside, about(HOST).to_file()).unwrap();
    let path = |number| scene.reports.join(id(number).file_name());
    std::os::unix::fs::symlink(&outside, path(1)).unwrap();
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        path(2),
        rustix::fs::Mode::from_raw_mode(0o600),
    )
    .unwrap();
    // Nobody can delete this one as a file.
    fs::create_dir(path(3)).unwrap();
    assert_eq!(scene.pass(), passed(0, 3, 1));
    assert_eq!(scene.names(), [id(3).file_name()]);
    assert!(outside.exists());
    assert_eq!(scene.known(), (0, 0));
    // It is known now, and only its deletion is tried again.
    assert_eq!(scene.pass(), passed(0, 0, 1));
    fs::remove_dir(path(3)).unwrap();
    assert_eq!(scene.pass(), Pass::default());
    // The name is free again.
    scene.leave(3, &about(HOST));
    assert_eq!(scene.pass(), passed(1, 0, 0));

    // When it changes under the hands of the app, the link is not followed either.
    std::os::unix::fs::symlink(&outside, path(4)).unwrap();
    assert!(open(&path(4)).is_err());
}

/// Without the first flag a pipe that nobody writes into would hold the app up for ever.
#[cfg(unix)]
#[test]
fn a_file_is_opened_without_waiting_and_not_for_other_programs() {
    use rustix::fs::{OFlags, fcntl_getfl};
    use rustix::io::{FdFlags, fcntl_getfd};
    let scene = Scene::new();
    scene.leave(1, &about(HOST));
    let file = open(&scene.reports.join(id(1).file_name())).unwrap();
    assert!(fcntl_getfl(&file).unwrap().contains(OFlags::NONBLOCK));
    assert!(fcntl_getfd(&file).unwrap().contains(FdFlags::CLOEXEC));
}

/// `edge` or the operator may delete a file while a pass is at work.
#[test]
fn a_file_that_is_gone_is_no_error() {
    let scene = Scene::new();
    let path = scene.reports.join(id(1).file_name());
    assert_eq!(read(&path).unwrap(), Content::Gone);
    assert!(delete(&path));
    fs::create_dir(&path).unwrap();
    assert_eq!(read(&path).unwrap(), Content::Damaged);
    assert!(!delete(&path));
}

/// The root of a container can write everywhere, so this one asks the file system.
#[cfg(unix)]
fn is_held_by(mode: u32, directory: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(directory, fs::Permissions::from_mode(mode)).unwrap();
    fs::write(directory.join("probe"), "").is_err()
}

/// A report whose file cannot be deleted counts once.
#[cfg(unix)]
#[test]
fn a_file_that_stays_does_not_count_twice() {
    use std::os::unix::fs::PermissionsExt as _;
    let scene = Scene::new();
    for number in 0..22 {
        scene.leave(number, &about(HOST));
    }
    if !is_held_by(0o500, &scene.reports) {
        return;
    }
    assert_eq!(scene.pass(), passed(22, 0, 22));
    assert_eq!(scene.known(), (20, 2));
    assert_eq!(scene.pass(), passed(0, 0, 22));
    assert_eq!(scene.known(), (20, 2));
    fs::set_permissions(&scene.reports, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(scene.pass(), Pass::default());
    assert_eq!(scene.names(), Vec::<String>::new());
    assert_eq!(scene.known(), (20, 2));
}

/// A file that cannot be read stays, and those after it do not wait for it.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_stays() {
    use std::os::unix::fs::PermissionsExt as _;
    let scene = Scene::new();
    scene.leave(1, &about(HOST));
    scene.leave(2, &about(HOST));
    let path = scene.reports.join(id(1).file_name());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&path).is_ok() {
        return;
    }
    assert_eq!(scene.pass(), passed(1, 0, 1));
    assert_eq!(scene.names(), [id(1).file_name()]);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(scene.pass(), passed(1, 0, 0));
}

/// The log has a line when something is wrong, and then none for a while.
#[test]
fn only_what_is_wrong_is_logged() {
    let files = ReportFiles::default();
    let is_quiet = |files: &ReportFiles| files.log.flush(true).is_none();
    files.note(&Ok(passed(5, 0, 0)));
    // Nothing was admitted so far, so the first one of these is.
    assert_eq!(files.log.admit(), Some(0));
    files.note(&Ok(passed(5, 0, 0)));
    assert!(is_quiet(&files));
    for wrong in [
        Ok(passed(0, 1, 0)),
        Ok(passed(0, 0, 1)),
        Err("reason".to_owned()),
    ] {
        files.note(&wrong);
        assert_eq!(files.log.flush(true), Some(1), "{wrong:?}");
    }
}

/// The fourth open point of #55: 200 reports without a place, and one more that has one.
#[test]
fn what_has_no_place_does_not_take_the_turn_of_others() {
    let scene = Scene::new();
    scene.leave(0, &about("garden.example.org"));
    assert_eq!(scene.pass(), passed(1, 0, 0));
    let conn =
        rusqlite::Connection::open(scene.dir.path().join("data/stuffcloud.sqlite3")).unwrap();
    // The queue has all the reports that it keeps.
    conn.execute_batch(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 19999)
         INSERT INTO site_reports (case_id, file_id, reason, note, reported_at)
         SELECT 1, CAST(printf('%016d', i) AS BLOB), 'malware', '', 1 FROM n",
    )
    .unwrap();
    let other = Report {
        reason: Reason::Phishing,
        ..about("garden.example.org")
    };
    for number in 1..=200 {
        scene.leave(number, &other);
    }
    assert_eq!(scene.pass(), passed(0, 0, FILES_PER_PASS));
    // One that is only counted, because there are enough of its reason.
    scene.leave(201, &about("garden.example.org"));
    assert_eq!(scene.pass(), passed(1, 0, FILES_PER_PASS - 1));
    assert_eq!(scene.names().len(), 200);
}
