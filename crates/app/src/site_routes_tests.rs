//! Tests of [`crate::site_routes`]. Those that make a step fail run on a disk in memory that shows what a visitor
//! would get after each step.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::http::StatusCode;
use proptest::prelude::*;
use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::site_route::{NO_INTERSTITIAL, SiteKind};
use stuffcloud_core::zone::{Domain, Zone};
use stuffcloud_db::{
    DbError, NewSite, Preconditions, SiteCreation, SiteHost, SiteName, SiteOwner, SiteStep, Whose,
    WriteContext, ZoneWrite,
};

use super::*;
use crate::problem::ProblemKind;

type Files = BTreeMap<String, BTreeSet<String>>;

/// Which step fails: its number, 0 for reading a directory, and what it is.
type Fault = Box<dyn Fn(usize, &str) -> bool + Send + Sync>;

/// A disk in memory: directories one level deep, their files, and what they held after every step.
struct Memory {
    files: Mutex<Files>,
    history: Mutex<Vec<Files>>,
    fault: Fault,
}

impl fmt::Debug for Memory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Memory")
    }
}

const ROOT: &str = "root";

/// The base and the file of a path.
fn parts(path: &Path) -> (String, String) {
    let mut names = path
        .strip_prefix(ROOT)
        .unwrap()
        .iter()
        .map(|part| part.to_str().unwrap().to_owned());
    (
        names.next().unwrap_or_default(),
        names.next().unwrap_or_default(),
    )
}

impl Memory {
    fn new(files: Files, fault: impl Fn(usize, &str) -> bool + Send + Sync + 'static) -> Self {
        Self {
            history: Mutex::new(vec![files.clone()]),
            files: Mutex::new(files),
            fault: Box::new(fault),
        }
    }

    fn step(&self, what: &str, work: impl FnOnce(&mut Files) -> bool) -> io::Result<()> {
        let mut files = self.files.lock().unwrap();
        let mut history = self.history.lock().unwrap();
        if (self.fault)(history.len(), what) {
            history.push(files.clone());
            return Err(ErrorKind::StorageFull.into());
        }
        let done = work(&mut files);
        history.push(files.clone());
        if done {
            Ok(())
        } else {
            Err(ErrorKind::NotFound.into())
        }
    }

    fn files(&self) -> Files {
        self.files.lock().unwrap().clone()
    }
}

impl Disk for Memory {
    fn list(&self, directory: &Path) -> io::Result<Vec<(String, Kind)>> {
        let files = self.files.lock().unwrap();
        let (base, _) = parts(directory);
        if (self.fault)(0, &format!("list {base}")) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok(if base.is_empty() {
            files
                .keys()
                .map(|name| (name.clone(), Kind::Directory))
                .collect()
        } else {
            files[&base]
                .iter()
                .map(|name| (name.clone(), Kind::File))
                .collect()
        })
    }

    fn make_directory(&self, path: &Path) -> io::Result<()> {
        self.step("make_directory", |files| {
            files.insert(parts(path).0, BTreeSet::new()).is_none()
        })
    }

    fn make_file(&self, path: &Path) -> io::Result<()> {
        let (base, file) = parts(path);
        self.step("make_file", |files| {
            files.get_mut(&base).unwrap().insert(file)
        })
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let ((base, from), (_, to)) = (parts(from), parts(to));
        self.step("rename", |files| {
            let files = files.get_mut(&base).unwrap();
            files.remove(&from) && files.insert(to)
        })
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let (base, file) = parts(path);
        self.step("remove_file", |files| {
            files.get_mut(&base).unwrap().remove(&file)
        })
    }

    fn remove_directory(&self, path: &Path) -> io::Result<()> {
        let (base, _) = parts(path);
        self.step("remove_directory", |files| {
            files[&base].is_empty() && files.remove(&base).is_some()
        })
    }

    fn sync(&self, _directory: &Path) -> io::Result<()> {
        self.step("sync", |_files| true)
    }
}

fn files(bases: &[(&str, &[&str])]) -> Files {
    bases
        .iter()
        .map(|(base, names)| {
            (
                (*base).to_owned(),
                names.iter().map(|name| (*name).to_owned()).collect(),
            )
        })
        .collect()
}

fn pass(disk: &dyn Disk, root: &Path, wanted: &Routes) -> Standing {
    pass_with(disk, root, wanted, true)
}

fn pass_with(disk: &dyn Disk, root: &Path, wanted: &Routes, locked: bool) -> Standing {
    Pass {
        disk,
        root,
        locked,
        standing: Standing::default(),
    }
    .run(wanted)
}

/// What the generated Caddy configuration serves of the site `name`: on the LAN, and from the internet
/// (`stuffcloud_core::caddy`).
fn served(files: &Files, name: &str) -> [Option<SiteKind>; 2] {
    let there = |kind: &SiteKind| {
        files
            .get(BASE)
            .is_some_and(|files| files.contains(&format!("{name}.{}", kind.suffix())))
    };
    let internal = |kind: &SiteKind| kind.visibility() == Visibility::Internal;
    let first = SiteKind::ALL.into_iter().find(there);
    let contradiction = SiteKind::ALL
        .iter()
        .any(|kind| internal(kind) && there(kind));
    [first, first.filter(|_| !contradiction)]
}

const BASE: &str = "example.org";

#[test]
fn everything_that_closes_a_site_comes_before_what_opens_one() {
    let before = files(&[
        ("a.example", &["new.internal-account"]),
        ("b.example", &["gone.public-account", NO_INTERSTITIAL]),
        (
            "c.example",
            &["moved.public-account", "same.internal-account"],
        ),
    ]);
    let wanted = files(&[
        (
            "a.example",
            &["new.internal-account", "other.public-account"],
        ),
        (
            "c.example",
            &["moved.internal-account", "same.internal-account"],
        ),
        ("d.example", &[NO_INTERSTITIAL]),
    ]);
    let disk = Memory::new(before, |_, _| false);
    assert_eq!(pass(&disk, Path::new(ROOT), &wanted), Standing::default());
    assert_eq!(disk.files(), wanted);
    let opened = |files: &Files| files["a.example"].len() > 1 || files.contains_key("d.example");
    let closed = |files: &Files| {
        files.get("b.example").is_none_or(BTreeSet::is_empty)
            && files["c.example"].contains("moved.internal-account")
    };
    let history = disk.history.lock().unwrap();
    assert!(history.iter().all(|files| !opened(files) || closed(files)));
}

#[test]
fn what_is_right_is_left_alone() {
    let right = files(&[(BASE, &["a.public-account", NO_INTERSTITIAL])]);
    let disk = Memory::new(right.clone(), |_, _| false);
    assert_eq!(pass(&disk, Path::new(ROOT), &right), Standing::default());
    assert_eq!(disk.history.lock().unwrap().len(), 1);
}

/// A full disk makes no files, and on some file systems renames nothing either. Whatever has to go still goes.
#[test]
fn a_full_disk_keeps_no_site_open() {
    let before = files(&[
        (BASE, &["gone.public-account", "moved.public-account"]),
        ("off.example", &["x.public-account"]),
    ]);
    let wanted = files(&[
        (BASE, &["moved.internal-account", "new.internal-account"]),
        ("new.example", &["y.internal-account", NO_INTERSTITIAL]),
    ]);
    let disk = Memory::new(before, |_, what| {
        ["make_file", "make_directory", "rename"].contains(&what)
    });
    let standing = pass(&disk, Path::new(ROOT), &wanted);
    assert_eq!(disk.files(), files(&[(BASE, &[])]));
    assert_eq!(standing.left_open, BTreeSet::new());
    assert_eq!(standing.missing, 4);
    assert_eq!(standing.unchecked, None);
    assert!(!standing.is_unsafe() && standing.failed());
    assert_eq!(standing.error, Some(ErrorKind::StorageFull.to_string()));
}

/// Nothing can be changed: every file that has to go is reported, the ones behind a stuck one too.
#[test]
fn a_directory_that_cannot_be_written_is_reported_file_by_file() {
    let before = files(&[(
        BASE,
        &[
            "a.internal-account",
            "a.public-account",
            "b.public-account",
            "c.internal-account",
        ],
    )]);
    let wanted = files(&[(BASE, &["b.internal-account", "c.internal-account"])]);
    let disk = Memory::new(before.clone(), |step, _| step > 0);
    let standing = pass(&disk, Path::new(ROOT), &wanted);
    assert_eq!(disk.files(), before);
    let left = ["a.internal-account", "a.public-account", "b.public-account"]
        .map(|file| Path::new(BASE).join(file));
    assert_eq!(standing.left_open, left.into());
    assert_eq!(standing.missing, 1);
    assert!(standing.is_unsafe());
}

/// A disk that still lists a file that somebody else has removed by then.
#[derive(Debug)]
struct Stale(Memory);

impl Disk for Stale {
    fn list(&self, directory: &Path) -> io::Result<Vec<(String, Kind)>> {
        let mut entries = self.0.list(directory)?;
        if directory.ends_with(BASE) {
            entries.push(("removed.public-account".to_owned(), Kind::File));
        }
        Ok(entries)
    }

    fn make_directory(&self, path: &Path) -> io::Result<()> {
        self.0.make_directory(path)
    }

    fn make_file(&self, path: &Path) -> io::Result<()> {
        self.0.make_file(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.0.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.0.remove_file(path)
    }

    fn remove_directory(&self, path: &Path) -> io::Result<()> {
        self.0.remove_directory(path)
    }

    fn sync(&self, directory: &Path) -> io::Result<()> {
        self.0.sync(directory)
    }
}

/// Gone is gone, whoever removed it: no site is reported as open, and nothing as failed.
#[test]
fn a_file_that_is_gone_already_is_no_failure() {
    let wanted = files(&[(BASE, &["a.public-account"])]);
    let disk = Stale(Memory::new(wanted.clone(), |_, _| false));
    let standing = pass(&disk, Path::new(ROOT), &wanted);
    assert_eq!(disk.0.files(), wanted);
    assert_eq!(standing.error, None);
    assert_eq!(standing.left_open, BTreeSet::new());
    assert!(!standing.failed());
}

/// One zone that cannot be read holds up no other.
#[test]
fn what_cannot_be_read_is_not_taken_for_empty() {
    let before = files(&[
        ("a.example", &["x.public-account"]),
        ("b.example", &["x.public-account"]),
    ]);
    let disk = Memory::new(before, |_, what| what == "list a.example");
    let standing = pass(&disk, Path::new(ROOT), &Routes::new());
    assert_eq!(disk.files(), files(&[("a.example", &["x.public-account"])]));
    let reason = standing.unchecked.unwrap();
    assert!(
        reason.starts_with("the routes of a zone cannot be read: "),
        "{reason}"
    );

    let disk = Memory::new(Files::new(), |_, what| what == "list ");
    let wanted = files(&[
        (BASE, &["a.public-account"]),
        ("b.example", &["a.b", "c.d"]),
    ]);
    let standing = pass(&disk, Path::new(ROOT), &wanted);
    let reason = standing.unchecked.unwrap();
    assert!(
        reason.starts_with("the directory of the routes cannot be read: "),
        "{reason}"
    );
    assert_eq!(standing.missing, 3);
}

/// A change that may not outlast a power failure is an error, but not an open site.
#[test]
fn a_change_that_does_not_last_is_tried_again() {
    let wanted = files(&[(BASE, &["a.public-account"])]);
    let disk = Memory::new(Files::new(), |_, what| what == "sync");
    let standing = pass(&disk, Path::new(ROOT), &wanted);
    assert_eq!(disk.files(), wanted);
    assert!(standing.failed() && !standing.is_unsafe());
    assert_eq!(standing.missing, 0);
}

fn some_files() -> impl Strategy<Value = Vec<(u8, usize)>> {
    prop::collection::vec((0..3_u8, 0..SiteKind::ALL.len()), 0..8)
}

/// These files, of the sites `s0` to `s2`.
fn of_sites(list: &[(u8, usize)]) -> Files {
    let mut files = Files::new();
    for (site, kind) in list {
        let name = format!("s{site}.{}", SiteKind::ALL[*kind].suffix());
        let _new = files.entry(BASE.to_owned()).or_default().insert(name);
    }
    files
}

/// At most one file for each site, as the database gives them.
fn one_each(list: &[(u8, usize)]) -> Files {
    let kinds: BTreeMap<u8, usize> = list.iter().copied().collect();
    of_sites(&kinds.into_iter().collect::<Vec<_>>())
}

/// Checks what a visitor gets after every step: what was served before, what is wanted, or nothing. Never
/// something in between, wherever the pass breaks off and whichever steps fail.
fn nothing_else_was_served(disk: &Memory, before: &Files, wanted: &Files, lan_too: bool) {
    for site in ["s0", "s1", "s2"] {
        let (old, new) = (served(before, site), served(wanted, site));
        for files in disk.history.lock().unwrap().iter() {
            let now = served(files, site);
            for listener in if lan_too { 0..2 } else { 1..2 } {
                assert!(
                    now[listener].is_none()
                        || now[listener] == old[listener]
                        || now[listener] == new[listener],
                    "{site}: {files:?}"
                );
            }
        }
    }
}

proptest! {
    #[test]
    fn no_failure_opens_a_site(
        found in some_files(),
        wanted in some_files(),
        faults in any::<u32>(),
        single in any::<bool>(),
    ) {
        let before = if single { one_each(&found) } else { of_sites(&found) };
        let wanted = one_each(&wanted);
        let disk = Memory::new(before.clone(), move |step, _| {
            step > 0 && faults.checked_shr(u32::try_from(step).unwrap()).unwrap_or(0) & 1 == 1
        });
        let standing = pass(&disk, Path::new(ROOT), &wanted);
        nothing_else_was_served(&disk, &before, &wanted, single);

        // The report is what is there.
        let nothing = BTreeSet::new();
        let after = disk.files();
        let (is, should) = (
            after.get(BASE).unwrap_or(&nothing),
            wanted.get(BASE).unwrap_or(&nothing),
        );
        let left: BTreeSet<PathBuf> =
            is.difference(should).map(|file| Path::new(BASE).join(file)).collect();
        prop_assert_eq!(&standing.left_open, &left);
        prop_assert_eq!(standing.missing, should.difference(is).count());

        // The next pass, without a fault, ends right.
        let disk = Memory::new(after, |_, _| false);
        prop_assert_eq!(pass(&disk, Path::new(ROOT), &wanted), Standing::default());
        let mut after = disk.files();
        after.retain(|_, files| !files.is_empty());
        prop_assert_eq!(after, wanted);
    }

    /// #492: without the lock files only go, whatever is wanted, and what is missing is counted.
    #[test]
    fn without_the_lock_files_only_go(found in some_files(), wanted in some_files()) {
        let (before, wanted) = (of_sites(&found), one_each(&wanted));
        let disk = Memory::new(before.clone(), |_, _| false);
        let standing = pass_with(&disk, Path::new(ROOT), &wanted, false);
        let nothing = BTreeSet::new();
        let of = |files: &Files| files.get(BASE).unwrap_or(&nothing).clone();
        for files in disk.history.lock().unwrap().iter() {
            prop_assert!(files.keys().eq(before.keys()));
            prop_assert!(of(files).is_subset(&of(&before)));
        }
        let stays: BTreeSet<String> = of(&before).intersection(&of(&wanted)).cloned().collect();
        prop_assert_eq!(of(&disk.files()), stays.clone());
        prop_assert_eq!(standing.left_open, BTreeSet::new());
        prop_assert_eq!(standing.missing, of(&wanted).difference(&stays).count());
        prop_assert_eq!(standing.error, None);
    }

    #[test]
    fn a_crash_at_any_step_opens_nothing(found in some_files(), wanted in some_files()) {
        let (before, wanted) = (one_each(&found), one_each(&wanted));
        let whole = Memory::new(before.clone(), |_, _| false);
        let _standing = pass(&whole, Path::new(ROOT), &wanted);
        nothing_else_was_served(&whole, &before, &wanted, true);
        // The start after the crash finds one of these.
        let history = whole.history.lock().unwrap().clone();
        for files in history {
            let disk = Memory::new(files, |_, _| false);
            prop_assert_eq!(pass(&disk, Path::new(ROOT), &wanted), Standing::default());
            let mut after = disk.files();
            after.retain(|_, files| !files.is_empty());
            prop_assert_eq!(&after, &wanted);
        }
    }
}

// ── The real disk ─────────────────────────────────────────────────────────────────────────

/// A directory for the routes and an instance beside it.
struct Scene {
    dir: tempfile::TempDir,
    db: Database,
    alice: i64,
}

const ZONE: &str = "example.org";

fn context() -> WriteContext {
    WriteContext {
        now: 1_800_000_000_000,
        actor: None,
        dry_run: false,
    }
}

fn put_zone(db: &Database, zone: &Zone) {
    let domain = Domain::parse(ZONE).unwrap();
    let written = db
        .put_zone(&domain, zone, None, &Preconditions::default(), &context())
        .unwrap();
    assert!(matches!(written, ZoneWrite::Written(_)));
}

fn public_zone() -> Zone {
    Zone {
        public_sites: true,
        ..Zone::default()
    }
}

/// A site without content.
fn new_site(db: &Database, owner: i64, name: &str) {
    let created = db
        .create_site(
            &NewSite {
                zone: &Domain::parse(ZONE).unwrap(),
                name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                visibility: Visibility::Internal,
                app_host: "app.example.com",
            },
            &SiteHost::Session { user_id: owner },
            &context(),
        )
        .unwrap();
    assert!(matches!(created, SiteCreation::Created { .. }));
}

/// A published site.
fn make_site(db: &Database, owner: i64, name: &str) {
    new_site(db, owner, name);
    crate::stranded::tests::publish(
        db,
        &Domain::parse(ZONE).unwrap(),
        &Subdomain::parse(name).unwrap(),
        context().now,
    );
}

fn make_visible(db: &Database, owner: i64, name: &str, visibility: Visibility) {
    let (zone, name) = (
        Domain::parse(ZONE).unwrap(),
        Subdomain::parse(name).unwrap(),
    );
    let id = db
        .site(&zone, &name, Whose::Account(owner))
        .unwrap()
        .unwrap()
        .id;
    let owner = SiteOwner::Session { user_id: owner };
    let changed = db
        .change_visibility(id, &owner, visibility, &context())
        .unwrap();
    assert!(matches!(changed, SiteStep::Done(..)));
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("routes")).unwrap();
        let db = Database::open(&dir.path().join("test.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let alice = db
            .create_user("alice", UserKind::Person, Role::User, None, 1)
            .unwrap()
            .id;
        put_zone(&db, &public_zone());
        Self { dir, db, alice }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("routes")
    }

    fn routes(&self) -> SiteRoutes {
        SiteRoutes::new(Some(self.root()), self.dir.path().join("lock"))
    }

    fn files(&self) -> Files {
        on_disk(&self.root())
    }
}

fn on_disk(root: &Path) -> Files {
    let names = |directory: &Path| -> Vec<String> {
        std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    names(root)
        .into_iter()
        .map(|base| {
            let files = names(&root.join(&base)).into_iter().collect();
            (base, files)
        })
        .collect()
}

#[test]
fn the_directory_follows_the_database() {
    let scene = Scene::new();
    let routes = scene.routes();
    assert!(routes.enabled());
    assert_eq!(routes.apply(&scene.db), Ok(()));
    assert_eq!(scene.files(), Files::new());
    make_site(&scene.db, scene.alice, "garden");
    assert_eq!(routes.apply(&scene.db), Ok(()));
    assert_eq!(
        scene.files(),
        files(&[(ZONE, &["garden.internal-account"])])
    );
    make_visible(&scene.db, scene.alice, "garden", Visibility::Public);
    put_zone(
        &scene.db,
        &Zone {
            interstitial: false,
            ..public_zone()
        },
    );
    assert_eq!(routes.apply(&scene.db), Ok(()));
    assert_eq!(
        scene.files(),
        files(&[(ZONE, &["garden.public-account", NO_INTERSTITIAL])])
    );
    put_zone(
        &scene.db,
        &Zone {
            enabled: false,
            ..public_zone()
        },
    );
    assert_eq!(routes.apply(&scene.db), Ok(()));
    assert_eq!(scene.files(), Files::new());
    assert_eq!(routes.standing(), Standing::default());
}

#[test]
fn an_instance_without_a_directory_writes_nothing() {
    let scene = Scene::new();
    let routes = SiteRoutes::default();
    assert!(!routes.enabled());
    assert_eq!(routes.apply(&scene.db), Ok(()));
    assert_eq!(routes.standing(), Standing::default());
}

/// Only what Caddy would look up is the app's. A wrong directory in the configuration loses nothing.
#[test]
fn strange_files_stay_and_unexpected_routes_go() {
    let scene = Scene::new();
    let root = scene.root();
    for directory in ["old.example", "empty.example", "Not_ours", "notes.example"] {
        std::fs::create_dir(root.join(directory)).unwrap();
    }
    std::fs::create_dir(root.join("notes.example/a.public-account")).unwrap();
    for file in [
        "readme.txt",
        "old.example/a.public-account",
        "old.example/.no-interstitial",
        "Not_ours/a.public-account",
        "notes.example/b.internal-account",
        "notes.example/letter.txt",
    ] {
        std::fs::write(root.join(file), "text").unwrap();
    }
    assert_eq!(scene.routes().apply(&scene.db), Ok(()));
    std::fs::remove_file(root.join("readme.txt")).unwrap();
    assert_eq!(
        scene.files(),
        files(&[
            ("Not_ours", &["a.public-account"]),
            ("empty.example", &[]),
            ("notes.example", &["a.public-account", "letter.txt"]),
        ])
    );
}

/// A directory where the file should be, and a file where the directory should be.
#[test]
fn something_else_in_the_place_of_a_route_is_reported() {
    let scene = Scene::new();
    make_site(&scene.db, scene.alice, "garden");
    let place = scene.root().join(ZONE);
    std::fs::write(&place, "").unwrap();
    let routes = scene.routes();
    assert_eq!(routes.apply(&scene.db), Ok(()));
    assert_eq!(routes.standing().missing, 1);
    std::fs::remove_file(&place).unwrap();
    std::fs::create_dir_all(place.join("garden.internal-account")).unwrap();
    assert_eq!(routes.apply(&scene.db), Ok(()));
    let standing = routes.standing();
    assert_eq!((standing.missing, standing.is_unsafe()), (1, false));
    std::fs::remove_dir(place.join("garden.internal-account")).unwrap();
    assert_eq!(routes.apply(&scene.db), Ok(()));
    assert_eq!(routes.standing(), Standing::default());
}

#[cfg(unix)]
#[test]
fn links_are_removed_and_never_followed() {
    use std::os::unix::fs::symlink;
    let scene = Scene::new();
    make_site(&scene.db, scene.alice, "garden");
    let (root, outside) = (scene.root(), scene.dir.path().join("outside"));
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("a.public-account"), "").unwrap();
    symlink(&outside, root.join("other.example")).unwrap();
    std::fs::create_dir(root.join(ZONE)).unwrap();
    for name in ["garden.internal-account", "b.public-account"] {
        symlink(outside.join("a.public-account"), root.join(ZONE).join(name)).unwrap();
    }
    std::fs::create_dir(root.join("third.example")).unwrap();
    for name in ["a.public-account", NO_INTERSTITIAL] {
        symlink("nowhere", root.join("third.example").join(name)).unwrap();
    }
    assert_eq!(scene.routes().apply(&scene.db), Ok(()));
    assert_eq!(
        scene.files(),
        files(&[(ZONE, &["garden.internal-account"])])
    );
    let made = root.join(ZONE).join("garden.internal-account");
    assert!(made.symlink_metadata().unwrap().is_file());
    assert!(outside.join("a.public-account").exists());
}

#[cfg(unix)]
#[test]
fn a_directory_that_cannot_be_synced_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(RealDisk.sync(dir.path()).is_ok());
    assert!(RealDisk.sync(&dir.path().join("missing")).is_err());
}

/// Caddy reads with the group; nobody else learns the names, and nobody but the app writes.
#[cfg(unix)]
#[test]
fn others_cannot_read_the_routes() {
    use std::os::unix::fs::PermissionsExt;
    let scene = Scene::new();
    make_site(&scene.db, scene.alice, "garden");
    assert_eq!(scene.routes().apply(&scene.db), Ok(()));
    let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o7777;
    let base = scene.root().join(ZONE);
    // The umask of whoever runs the test can only take away.
    assert_eq!(mode(&base) & !0o750, 0);
    assert_eq!(mode(&base) & 0o700, 0o700);
    let file = mode(&base.join("garden.internal-account"));
    assert_eq!(file & !0o640, 0);
    assert_eq!(file & 0o600, 0o600);
}

#[test]
fn thousands_of_sites_come_and_go() {
    let scene = Scene::new();
    make_site(&scene.db, scene.alice, "first");
    let alice = scene.alice;
    let made = rusqlite::Connection::open(scene.dir.path().join("test.sqlite3"))
        .unwrap()
        .execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
             INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at, state)
             SELECT (SELECT id FROM zones), 'site-' || i, 1, ?1, 'public', 1, 1, 'published' FROM n",
            [alice],
        )
        .unwrap();
    assert_eq!(made, 5000);
    let routes = scene.routes();
    assert_eq!(routes.apply(&scene.db), Ok(()));
    assert_eq!(scene.files()[ZONE].len(), 5001);
    put_zone(
        &scene.db,
        &Zone {
            enabled: false,
            ..public_zone()
        },
    );
    assert_eq!(routes.apply(&scene.db), Ok(()));
    assert_eq!(scene.files(), Files::new());
}

/// Two processes, each with its own connection: whoever has written and applied sees its own change, and the end
/// is what the database says.
#[test]
fn two_instances_do_not_undo_each_other() {
    let scene = Scene::new();
    for name in ["left", "right"] {
        make_site(&scene.db, scene.alice, name);
    }
    std::thread::scope(|scope| {
        for name in ["left", "right"] {
            let scene = &scene;
            let _handle = scope.spawn(move || {
                let db = Database::open(&scene.dir.path().join("test.sqlite3")).unwrap();
                let routes = scene.routes();
                for round in 0..40 {
                    let (visibility, kind) = if round % 2 == 0 {
                        (Visibility::Public, "public")
                    } else {
                        (Visibility::Internal, "internal")
                    };
                    make_visible(&db, scene.alice, name, visibility);
                    assert_eq!(routes.apply(&db), Ok(()));
                    let mine: Vec<String> = scene.files()[ZONE]
                        .iter()
                        .filter(|file| file.starts_with(name))
                        .cloned()
                        .collect();
                    assert_eq!(mine, [format!("{name}.{kind}-account")]);
                }
            });
        }
    });
    assert_eq!(
        scene.files(),
        files(&[(ZONE, &["left.internal-account", "right.internal-account"])])
    );
}

#[test]
fn the_lock_is_waited_for_but_not_for_ever() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let long = Duration::from_mins(1);
    let held = locked(&path, long).unwrap();
    let start = Instant::now();
    // On a thread of its own, so that a lock that is waited for without an end fails this test and does not hang it.
    let (sender, receiver) = std::sync::mpsc::channel();
    let contested = path.clone();
    let _waiter = std::thread::spawn(move || {
        sender.send(locked(&contested, Duration::from_millis(50)).map(drop))
    });
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(10)),
        Ok(Err(LOCK_HELD.to_owned()))
    );
    assert!(start.elapsed() >= Duration::from_millis(50));
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| locked(&path, long).is_ok());
        std::thread::sleep(Duration::from_millis(30));
        drop(held);
        assert!(waiting.join().unwrap());
    });
    let reason = locked(&dir.path().join("missing/lock"), long).unwrap_err();
    assert!(
        reason.starts_with("the lock of the routes cannot be had: "),
        "{reason}"
    );
}

/// #492: whoever has the lock may have read the database before a site was taken away. A pass without the lock takes
/// the site away all the same, promises nothing, and opens nothing. The next one with the lock is right again.
#[tokio::test]
async fn without_the_lock_a_site_goes_and_nobody_is_told_that_it_is_done() {
    let scene = Scene::new();
    let lock = scene.dir.path().join("lock");
    let routes = SiteRoutes {
        patience: Duration::from_millis(20),
        ..scene.routes()
    };
    let state = crate::state::tests::state().with_site_routes(Arc::new(routes));
    let ready = async || {
        crate::health::ready(axum::extract::State(state.clone()))
            .await
            .status()
    };
    let db = state.database();
    let alice = db
        .create_user("alice", UserKind::Person, Role::User, None, 1)
        .unwrap()
        .id;
    put_zone(&db, &public_zone());
    for name in ["garden", "shed"] {
        make_site(&db, alice, name);
    }
    make_visible(&db, alice, "garden", Visibility::Public);
    assert!(keep(&state, true).await);
    let before = files(&[(ZONE, &["garden.public-account", "shed.internal-account"])]);
    assert_eq!(scene.files(), before);
    assert_eq!(ready().await, StatusCode::OK);

    let held = locked(&lock, Duration::ZERO).unwrap();
    let swap = move |db: &Database| {
        make_visible(db, alice, "garden", Visibility::Internal);
        make_visible(db, alice, "shed", Visibility::Public);
        Ok(())
    };
    // Bounded: a lock that is waited for without an end has to fail here, not to keep the test going (#372).
    let problem = tokio::time::timeout(Duration::from_secs(10), state.db(swap))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::StillServed);
    assert_eq!(problem.body().detail.as_deref(), Some(STILL_SERVED));
    assert_eq!(scene.files(), files(&[(ZONE, &[])]));
    let standing = state.site_routes().standing();
    assert_eq!(standing.unchecked.as_deref(), Some(LOCK_HELD));
    assert_eq!((standing.left_open.len(), standing.missing), (0, 2));
    assert_eq!(ready().await, StatusCode::SERVICE_UNAVAILABLE);

    // The other one goes on with what it read before the change.
    std::fs::write(scene.root().join(ZONE).join("garden.public-account"), "").unwrap();
    drop(held);
    assert!(keep(&state, false).await, "it is tried again at once");
    let after = files(&[(ZONE, &["garden.internal-account", "shed.public-account"])]);
    assert_eq!(scene.files(), after);
    assert_eq!(state.site_routes().standing(), Standing::default());
    assert_eq!(ready().await, StatusCode::OK);
}

#[test]
fn only_what_got_worse_is_an_error_for_whoever_wrote() {
    let open = |names: &[&str]| Standing {
        left_open: names.iter().map(PathBuf::from).collect(),
        ..Standing::default()
    };
    let unchecked = Standing {
        unchecked: Some("why".to_owned()),
        ..Standing::default()
    };
    assert!(open(&["a"]).worse_than(&open(&[])));
    assert!(open(&["a", "b"]).worse_than(&open(&["a"])));
    assert!(!open(&["a"]).worse_than(&open(&["a", "b"])));
    assert!(!open(&[]).worse_than(&open(&[])));
    assert!(unchecked.worse_than(&unchecked));
    assert!(!open(&[]).worse_than(&unchecked));
    let missing = Standing {
        missing: 1,
        ..Standing::default()
    };
    assert!(missing.failed() && !missing.is_unsafe() && !missing.worse_than(&open(&[])));
    assert!(!Standing::default().failed());
}

/// The routes of an instance whose disk refuses to remove files while `stuck` is set.
fn stuck_routes(scene: &Scene, stuck: &Arc<AtomicBool>) -> SiteRoutes {
    let stuck = Arc::clone(stuck);
    SiteRoutes {
        directory: Some(PathBuf::from(ROOT)),
        disk: Box::new(Memory::new(Files::new(), move |_, what| {
            ["remove_file", "rename"].contains(&what) && stuck.load(Ordering::SeqCst)
        })),
        ..scene.routes()
    }
}

#[test]
fn a_failure_is_logged_again_and_again_and_its_end_once() {
    let scene = Scene::new();
    let mut routes = scene.routes();
    routes.log = LogSampler::new(Duration::ZERO);
    let wrong = Standing {
        missing: 1,
        ..Standing::default()
    };
    assert!(!routes.report(&Standing::default()));
    assert!(routes.report(&wrong));
    assert!(routes.report(&wrong));
    *routes.standing.lock().unwrap() = wrong.clone();
    assert!(routes.report(&Standing::default()));
    *routes.standing.lock().unwrap() = Standing::default();
    assert!(!routes.report(&Standing::default()));
    routes.log = LogSampler::new(Duration::from_hours(1));
    assert!(routes.report(&wrong));
    assert!(!routes.report(&wrong));
}

#[test]
fn a_database_that_cannot_be_read_is_no_empty_one() {
    let scene = Scene::new();
    let routes = scene.routes();
    std::fs::create_dir(scene.root().join(ZONE)).unwrap();
    let file = scene.root().join(ZONE).join("garden.public-account");
    std::fs::write(&file, "").unwrap();
    let raw = Database::open(&scene.dir.path().join("empty.sqlite3")).unwrap();
    assert_eq!(routes.apply(&raw), Err(STILL_SERVED));
    assert!(file.exists());
    let reason = routes.standing().unchecked.unwrap();
    assert!(
        reason.starts_with("the sites cannot be read from the database: "),
        "{reason}"
    );
}

// ── With the state of the app ─────────────────────────────────────────────────────────────

/// A write that takes a site away does not say "done" while the site is served.
#[tokio::test]
async fn a_write_waits_for_the_routes_and_says_when_a_site_stays() {
    let scene = Scene::new();
    let stuck = Arc::new(AtomicBool::new(false));
    let state =
        crate::state::tests::state().with_site_routes(Arc::new(stuck_routes(&scene, &stuck)));
    let db = state.database();
    let alice = db
        .create_user("alice", UserKind::Person, Role::User, None, 1)
        .unwrap()
        .id;
    state
        .db(move |db| {
            put_zone(db, &public_zone());
            make_site(db, alice, "garden");
            make_visible(db, alice, "garden", Visibility::Public);
            Ok(())
        })
        .await
        .unwrap();
    assert!(!state.site_routes().standing().failed());

    stuck.store(true, Ordering::SeqCst);
    let hide = move |db: &Database| {
        make_visible(db, alice, "garden", Visibility::Internal);
        Ok(())
    };
    let problem = state.db(hide).await.unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::StillServed);
    assert_eq!(problem.body().detail.as_deref(), Some(STILL_SERVED));
    let left = Path::new(ZONE).join("garden.public-account");
    assert_eq!(state.site_routes().standing().left_open, [left].into());
    // The same again changes nothing and is still no success, whoever sends it; nor is a deletion of what is gone.
    let again = state.db(hide).await.unwrap_err();
    assert_eq!(again.kind(), ProblemKind::StillServed);
    assert_eq!(again.body().detail.as_deref(), Some(STILL_THERE));
    let gone = |db: &Database| db.delete_site(99, Whose::Everybody, &context());
    let missing = state.db(gone).await.unwrap_err();
    assert_eq!(missing.body().detail.as_deref(), Some(STILL_THERE));
    // Another write is saved and says so too; a new site takes nothing away.
    let more = state
        .db(|db| {
            put_zone(
                db,
                &Zone {
                    interstitial: false,
                    ..public_zone()
                },
            );
            Ok(())
        })
        .await
        .unwrap_err();
    assert_eq!(more.body().detail.as_deref(), Some(STILL_SERVED));
    let new = move |db: &Database| {
        new_site(db, alice, "new");
        Ok(())
    };
    state.db(new).await.unwrap();
    // It is saved, reads work, and an operation that failed itself keeps its own error.
    state.db(|db| db.serving().map(drop)).await.unwrap();
    let own = state
        .db_outcome(move |db| -> Result<(), DbError> {
            make_site(db, alice, "second");
            make_visible(db, alice, "second", Visibility::Public);
            Err(DbError::Poisoned)
        })
        .await
        .unwrap();
    assert!(matches!(own, Err(DbError::Poisoned)));

    stuck.store(false, Ordering::SeqCst);
    assert!(keep(&state, false).await, "a failure is tried again");
    assert!(!state.site_routes().standing().failed());
    assert!(!keep(&state, false).await, "nothing is left to do");
    state.db(hide).await.unwrap();
    let _none = state.db(gone).await.unwrap();
    assert!(keep(&state, true).await);
}

/// #525: the days of a site are over, and that cannot be written, say because the disk is full. The next look of the keeper takes its route
/// away all the same, and the one after a pass that succeeds goes by the database again.
#[tokio::test]
async fn the_keeper_takes_away_what_is_over_when_that_cannot_be_written() {
    let scene = Scene::new();
    make_site(&scene.db, scene.alice, "garden");
    let path = scene.dir.path().join("test.sqlite3");
    let state = crate::state::tests::state_on(
        Database::open(&path).unwrap(),
        Arc::new(crate::state::SystemClock),
    )
    .with_site_routes(Arc::new(scene.routes()));
    let staff = Zone {
        hosting_roles: vec![Role::Admin],
        ..public_zone()
    };
    put_zone(&scene.db, &staff);
    let there = files(&[(ZONE, &["garden.internal-account"])]);
    assert!(keep(&state, true).await);
    assert_eq!(scene.files(), there);

    let other = rusqlite::Connection::open(&path).unwrap();
    let full = "CREATE TRIGGER full BEFORE UPDATE ON hosting_periods BEGIN SELECT RAISE(ABORT, 'full'); END";
    other.execute_batch(full).unwrap();
    let until = context().now + 604_800_000;
    let settle = |now| state.database().settle_hosting(now, true);
    assert!(settle(until).is_err());
    assert!(keep(&state, true).await);
    assert!(
        !scene
            .files()
            .values()
            .flatten()
            .any(|file| file.starts_with("garden"))
    );
    // That clock was ahead.
    assert!(settle(until - 1).is_ok());
    assert!(keep(&state, true).await);
    assert_eq!(scene.files(), there);
}

/// Nobody knows what is served then, so a write that promises nothing is no success either: it may be one that takes
/// a site away and was never noted as such.
#[tokio::test]
async fn no_write_is_a_success_while_the_directory_cannot_be_read() {
    let scene = Scene::new();
    let routes = Arc::new(scene.routes());
    let state = crate::state::tests::state().with_site_routes(routes);
    let alice = state
        .database()
        .create_user("alice", UserKind::Person, Role::User, None, 1)
        .unwrap()
        .id;
    put_zone(&state.database(), &public_zone());
    std::fs::remove_dir(scene.root()).unwrap();
    let new = move |db: &Database| {
        make_site(db, alice, "garden");
        Ok(())
    };
    let problem = state.db(new).await.unwrap_err();
    assert_eq!(problem.body().detail.as_deref(), Some(STILL_SERVED));
}

/// What changed without the app noticing is found by the comparison, and a failure at once.
#[tokio::test]
async fn the_keeper_compares_from_time_to_time() {
    let scene = Scene::new();
    let state = crate::state::tests::state();
    let tick = Duration::from_millis(5);
    assert!(spawn_keeper(state.clone(), tick, 1).is_none());
    put_zone(
        &state.database(),
        &Zone {
            interstitial: false,
            ..public_zone()
        },
    );
    let state = state.with_site_routes(Arc::new(scene.routes()));
    let seldom = spawn_keeper(state.clone(), tick, u32::MAX).unwrap();
    tokio::time::sleep(tick * 20).await;
    assert_eq!(scene.files(), Files::new(), "not due yet");
    seldom.abort();
    let keeper = spawn_keeper(state, tick, 3).unwrap();
    let wanted = files(&[(ZONE, &[NO_INTERSTITIAL])]);
    tokio::time::timeout(Duration::from_secs(30), async {
        while scene.files() != wanted {
            tokio::time::sleep(tick).await;
        }
    })
    .await
    .unwrap();
    keeper.abort();
    assert!(keeper.await.unwrap_err().is_cancelled());
}

/// #104: whoever can open the file can hold the lock.
#[cfg(unix)]
#[test]
fn nobody_else_can_open_the_lock() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let mode = || std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    drop(locked(&path, Duration::ZERO).unwrap());
    assert_eq!(mode(), 0o600);
    // As it was made before.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    drop(locked(&path, Duration::ZERO).unwrap());
    assert_eq!(mode(), 0o600);
}
