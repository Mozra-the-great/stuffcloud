//! Tests of [`crate::edge_file`]. What it does together with the routes: `protected_sites_tests.rs`.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, MutexGuard};

use proptest::prelude::*;
use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::site_pass::{PASS_SECONDS, PasswordVersion, VERSION_BYTES, is_valid, issue};
use stuffcloud_core::zone::{Domain, Zone};
use stuffcloud_db::{
    NewSite, Preconditions, SiteCreation, SiteHost, SiteName, SiteOwner, SitePassword, SiteStep,
    Whose, WriteContext, ZoneWrite,
};

use super::*;

pub(crate) const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;
const ZONE: &str = "example.org";

pub(crate) const CTX: WriteContext = WriteContext {
    now: NOW,
    actor: None,
    dry_run: false,
};

pub(crate) fn password(byte: u8) -> SitePassword {
    SitePassword {
        hash: format!("hash {byte}"),
        version: PasswordVersion([byte; VERSION_BYTES]),
    }
}

/// A database with one account and a zone where it may do everything, and a directory for the file.
#[derive(Debug)]
pub(crate) struct Instance {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) db: Database,
    pub(crate) owner: SiteOwner<'static>,
}

impl Instance {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in ["edge", "marks", "routes"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        let db = Database::open(&dir.path().join("test.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let user_id = db
            .create_user("alice", UserKind::Person, Role::User, None, 1)
            .unwrap()
            .id;
        let zone = Zone {
            public_sites: true,
            interstitial: true,
            ..Zone::default()
        };
        let written = db
            .put_zone(
                &Domain::parse(ZONE).unwrap(),
                &zone,
                None,
                &Preconditions::default(),
                &CTX,
            )
            .unwrap();
        assert!(matches!(written, ZoneWrite::Written(_)));
        Self {
            dir,
            db,
            owner: SiteOwner::Session { user_id },
        }
    }

    pub(crate) fn edge(&self) -> PathBuf {
        self.dir.path().join("edge")
    }

    pub(crate) fn marks(&self) -> PathBuf {
        self.dir.path().join("marks")
    }

    /// A site without content.
    pub(crate) fn draft(&self, name: &str, visibility: Visibility) -> i64 {
        let made = self
            .db
            .create_site(
                &NewSite {
                    zone: &Domain::parse(ZONE).unwrap(),
                    name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                    visibility,
                    app_host: "app.example.com",
                },
                &SiteHost::from(self.owner),
                &CTX,
            )
            .unwrap();
        let SiteCreation::Created { site, .. } = made else {
            panic!("the site was refused");
        };
        site.id
    }

    pub(crate) fn publish(&self, name: &str) {
        crate::stranded::tests::publish(
            &self.db,
            &Domain::parse(ZONE).unwrap(),
            &Subdomain::parse(name).unwrap(),
            NOW,
        );
    }

    /// A published site.
    pub(crate) fn site(&self, name: &str, visibility: Visibility) -> i64 {
        let id = self.draft(name, visibility);
        self.publish(name);
        id
    }

    pub(crate) fn set(&self, id: i64, byte: u8) {
        let step = self
            .db
            .set_site_password(id, &password(byte), Whose::Everybody, &CTX);
        assert!(matches!(step.unwrap(), SiteStep::Done(..)));
    }

    pub(crate) fn remove(&self, id: i64) {
        let step = self.db.remove_site_password(id, None, &CTX);
        assert!(matches!(step.unwrap(), SiteStep::Done(..)));
    }

    pub(crate) fn take_down(&self, id: i64) {
        let step = self.db.take_site_down(id, Whose::Everybody, &CTX);
        assert!(matches!(step.unwrap(), SiteStep::Done(..)));
    }

    /// One pass over the file alone.
    fn follow(&self, file: &EdgeFile) -> Left {
        file.follow(&self.db, self.db.serving().unwrap().guarded)
    }

    /// What `edge` reads: the hosts, each with its password.
    pub(crate) fn told(&self) -> Vec<(String, bool, SitePassword)> {
        told(&stuffcloud_edge_db::read(&self.edge()).unwrap())
    }

    fn contents(&self) -> Contents {
        stuffcloud_edge_db::read(&self.edge()).unwrap()
    }

    fn there(&self) -> bool {
        self.edge().join(FILE_NAME).exists()
    }
}

pub(crate) fn told(contents: &Contents) -> Vec<(String, bool, SitePassword)> {
    let sites = contents.sites.iter().cloned();
    sites
        .map(|site| {
            let password = site.password.unwrap();
            let password = SitePassword {
                hash: password.hash,
                version: password.version,
            };
            (site.host, site.public, password)
        })
        .collect()
}

fn site(name: &str, public: bool, byte: u8) -> (String, bool, SitePassword) {
    (format!("{name}.{ZONE}"), public, password(byte))
}

/// A clock that stands still until it is moved.
#[derive(Debug, Clone)]
pub(crate) struct Hand(Arc<AtomicI64>);

impl Hand {
    pub(crate) fn at(now: i64) -> Self {
        Self(Arc::new(AtomicI64::new(now)))
    }

    fn set(&self, now: i64) {
        self.0.store(now, Ordering::SeqCst);
    }
}

impl Clock for Hand {
    fn steady_millis(&self) -> i64 {
        self.now_millis()
    }

    fn now_millis(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The real files, where the steps named here fail. `"after write"`: the file is there, and then something fails.
#[derive(Debug, Clone, Default)]
struct Failing(Arc<Mutex<Vec<&'static str>>>);

impl Failing {
    fn steps(&self) -> MutexGuard<'_, Vec<&'static str>> {
        self.0.lock().unwrap()
    }

    fn check(&self, step: &str) -> io::Result<()> {
        if self.steps().contains(&step) {
            Err(io::ErrorKind::StorageFull.into())
        } else {
            Ok(())
        }
    }
}

impl Files for Failing {
    fn read(&self, directory: &Path) -> Result<Contents, EdgeDbError> {
        self.check("read")?;
        RealFiles.read(directory)
    }

    fn write(&self, directory: &Path, contents: &Contents) -> Result<(), EdgeDbError> {
        self.check("write")?;
        RealFiles.write(directory, contents)?;
        Ok(self.check("after write")?)
    }

    fn settle(&self, directory: &Path) -> io::Result<()> {
        self.check("settle")?;
        RealFiles.settle(directory)
    }

    fn remove(&self, directory: &Path) -> io::Result<()> {
        self.check("remove")?;
        RealFiles.remove(directory)
    }
}

fn dated(made_at: i64) -> DatedKey {
    let byte = made_at.to_le_bytes()[0];
    DatedKey {
        key: PassKey::new([byte; KEY_BYTES]),
        made_at,
    }
}

fn times(old: &[i64], now: i64) -> Vec<i64> {
    let old: Vec<DatedKey> = old.iter().copied().map(dated).collect();
    let new = keys(&old, now).unwrap();
    new.iter().map(|key| key.made_at).collect()
}

#[test]
fn a_key_signs_for_seven_days_and_the_one_before_counts_for_twelve_hours_more() {
    assert_eq!(OLD_KEY_MS, u64::from(PASS_SECONDS) * 1000);
    assert_eq!(times(&[], NOW), [NOW]);
    let week = 7 * DAY;
    assert_eq!(times(&[NOW], NOW + week - 1), [NOW]);
    let second = NOW + week;
    assert_eq!(times(&[NOW], second), [NOW, second]);
    let half_day = 12 * HOUR;
    assert_eq!(times(&[NOW, second], second + half_day - 1), [NOW, second]);
    assert_eq!(times(&[NOW, second], second + half_day), [second]);
    // Nobody looked for a long time.
    let late = NOW + 3 * week;
    assert_eq!(times(&[NOW, second], late), [second, late]);
}

/// A clock that was far ahead, or far behind, and is right again: the key goes as it would have.
#[test]
fn a_clock_that_was_wrong_keeps_no_key() {
    let ahead = NOW + 365 * DAY;
    assert_eq!(times(&[ahead], NOW), [ahead, NOW]);
    assert_eq!(times(&[ahead, NOW], NOW + 12 * HOUR), [NOW]);
    assert_eq!(times(&[0], NOW), [0, NOW]);
    assert_eq!(times(&[i64::MIN], i64::MAX), [i64::MIN, i64::MAX]);
    // A little is the clock being set.
    assert_eq!(times(&[NOW + 1000], NOW), [NOW + 1000]);
}

proptest! {
    /// Whatever the times are: there is a key that signs, it is no older than a week, there are two at most when the ones
    /// before were made like this, and a second look at the same time changes nothing.
    #[test]
    fn there_is_always_a_key_that_signs(start in any::<i64>(), steps in prop::collection::vec(0..20 * DAY, 1..12)) {
        let mut now = start;
        let mut old: Vec<DatedKey> = Vec::new();
        for step in steps {
            now = now.saturating_add(step);
            let new = keys(&old, now).unwrap();
            prop_assert!((1..=2).contains(&new.len()));
            prop_assert!(new.last().unwrap().made_at.abs_diff(now) < KEY_MS);
            prop_assert_eq!(&keys(&new, now).unwrap(), &new);
            // Who got a pass a moment ago is still in.
            if step < 12 * HOUR && let Some(signed) = old.last() {
                prop_assert!(new.contains(signed));
            }
            old = new;
        }
    }
}

#[test]
fn the_file_says_what_the_database_says_and_is_written_only_for_a_change() {
    let instance = Instance::new();
    let clock = Hand::at(NOW);
    let file = EdgeFile::new(instance.edge()).with_clock(Arc::new(clock.clone()));
    let garden = instance.site("garden", Visibility::Public);
    // Without a password too: `edge` can start before the first one.
    assert_eq!(instance.follow(&file), Left::default());
    assert_eq!(instance.told(), []);
    let first = instance.contents();

    instance.set(garden, 1);
    assert_eq!(instance.follow(&file), Left::default());
    assert_eq!(instance.told(), [site("garden", true, 1)]);
    let second = instance.contents();
    assert_eq!(second.keys, first.keys, "who is in stays in");
    assert_ne!(second.mark, first.mark);
    assert!(instance.db.edge_marks().unwrap().know(&second.mark.0));

    assert_eq!(instance.follow(&file), Left::default());
    assert_eq!(instance.contents(), second, "nothing changed");

    clock.set(NOW + 7 * DAY);
    assert_eq!(instance.follow(&file), Left::default());
    let third = instance.contents();
    assert_eq!((third.keys.len(), &third.keys[0]), (2, &second.keys[0]));

    instance.remove(garden);
    clock.set(NOW + 8 * DAY);
    assert_eq!(instance.follow(&file), Left::default());
    assert_eq!(instance.told(), []);
    assert_eq!(instance.contents().keys, third.keys[1..]);
}

/// Whoever restores the database, but not this file, or the other way round, has two that do not belong together: passwords and keys
/// that were replaced since the backup would count again.
#[test]
fn a_file_of_another_time_gives_no_keys() {
    let instance = Instance::new();
    let file = EdgeFile::new(instance.edge());
    let garden = instance.site("garden", Visibility::Internal);
    instance.set(garden, 1);
    assert_eq!(instance.follow(&file), Left::default());
    let path = instance.edge().join(FILE_NAME);
    let old_file = std::fs::read(&path).unwrap();
    let old = instance.contents();
    let old_marks = instance.db.edge_marks().unwrap();
    instance.set(garden, 2);
    assert_eq!(instance.follow(&file), Left::default());
    let newer = instance.contents();
    assert_eq!(newer.keys, old.keys);

    std::fs::write(&path, old_file).unwrap();
    assert_eq!(instance.follow(&file), Left::default());
    let after = instance.contents();
    assert_eq!(told(&after), [site("garden", false, 2)]);
    assert!(!old.keys.contains(&after.keys[0]) && after.keys.len() == 1);

    // The database goes back.
    let marks = instance.db.edge_marks().unwrap();
    assert!(instance.db.move_edge_marks(&marks, &old_marks).unwrap());
    assert_eq!(instance.follow(&file), Left::default());
    let last = instance.contents();
    assert!(!after.keys.contains(&last.keys[0]) && last.keys.len() == 1);
}

#[test]
fn new_keys_on_demand_end_every_pass() {
    let instance = Instance::new();
    let file = EdgeFile::new(instance.edge());
    let garden = instance.site("garden", Visibility::Internal);
    instance.set(garden, 1);
    assert_eq!(instance.follow(&file), Left::default());
    let before = instance.contents();
    let (host, now) = ("garden.example.org", NOW / 1000);
    let cookie = issue(
        &before.keys[0].key,
        host,
        &before.sites[0].password.as_ref().unwrap().version,
        now,
    )
    .to_hex();
    let is_in = |contents: &Contents| {
        let keys: Vec<PassKey> = contents.keys.iter().map(|key| key.key.clone()).collect();
        is_valid(
            &keys,
            cookie.as_bytes(),
            host,
            &contents.sites[0].password.as_ref().unwrap().version,
            now,
        )
    };
    assert!(is_in(&before));
    instance.db.replace_pass_keys(&CTX).unwrap();
    assert_eq!(instance.follow(&file), Left::default());
    let after = instance.contents();
    assert_eq!(told(&after), told(&before));
    assert!(!is_in(&after));
}

/// A missing or broken file is made again. Nobody can say what its keys were.
#[test]
fn a_file_that_is_missing_or_broken_is_made_again() {
    let instance = Instance::new();
    let file = EdgeFile::new(instance.edge());
    let garden = instance.site("garden", Visibility::Internal);
    instance.set(garden, 1);
    assert_eq!(instance.follow(&file), Left::default());
    let path = instance.edge().join(FILE_NAME);
    let mut keys = vec![instance.contents().keys];
    for broken in [None, Some("no database")] {
        std::fs::remove_file(&path).unwrap();
        if let Some(text) = broken {
            std::fs::write(&path, text).unwrap();
        }
        assert_eq!(instance.follow(&file), Left::default());
        assert_eq!(instance.told(), [site("garden", false, 1)]);
        let new = instance.contents().keys;
        assert!(!keys.contains(&new));
        keys.push(new);
    }
}

/// A full disk closes no site that is right in the old file, and leaves nothing that is over.
#[test]
fn an_old_file_stays_only_while_everything_in_it_is_right() {
    let instance = Instance::new();
    let failing = Failing::default();
    let file = EdgeFile::new(instance.edge()).with_files(Box::new(failing.clone()));
    let (garden, shed) = (
        instance.site("garden", Visibility::Internal),
        instance.site("shed", Visibility::Internal),
    );
    instance.set(garden, 1);
    assert_eq!(instance.follow(&file), Left::default());

    *failing.steps() = vec!["write"];
    instance.set(shed, 1);
    let left = instance.follow(&file);
    let error = left.error.clone().unwrap();
    assert!(
        error.starts_with("the file of edge cannot be written: "),
        "{error}"
    );
    assert!(
        !error.contains("garden") && !error.contains("shed"),
        "{error}"
    );
    assert_eq!((left.stale, left.closed), (None, 1));
    assert_eq!(instance.told(), [site("garden", false, 1)]);

    // Another password of the first one: the old one must not open it.
    instance.set(garden, 2);
    let left = instance.follow(&file);
    assert_eq!((left.stale, left.closed), (None, 2));
    assert!(left.error.is_some() && !instance.there());

    failing.steps().clear();
    assert_eq!(instance.follow(&file), Left::default());
    assert_eq!(
        instance.told(),
        [site("garden", false, 2), site("shed", false, 1)]
    );
}

/// A site that is over, keys that were replaced, a file of another database, and one that nobody can read: each goes.
#[test]
fn what_is_over_is_deleted_when_it_cannot_be_replaced() {
    type Change = fn(&Instance, i64);
    let changes: [Change; 4] = [
        |instance, id| instance.take_down(id),
        |instance, id| instance.remove(id),
        |instance, _id| instance.db.replace_pass_keys(&CTX).unwrap(),
        |instance, _id| std::fs::write(instance.edge().join(FILE_NAME), "?").unwrap(),
    ];
    for (number, change) in changes.into_iter().enumerate() {
        let instance = Instance::new();
        let failing = Failing::default();
        let file = EdgeFile::new(instance.edge()).with_files(Box::new(failing.clone()));
        let garden = instance.site("garden", Visibility::Internal);
        instance.set(garden, 1);
        assert_eq!(instance.follow(&file), Left::default());
        change(&instance, garden);

        *failing.steps() = vec!["write", "remove"];
        let left = instance.follow(&file);
        assert_eq!(left.stale, Some(PathBuf::from(FILE_NAME)), "{number}");
        let error = left.error.unwrap();
        assert!(
            error.contains("; nor can the old one be deleted: "),
            "{error}"
        );
        assert!(instance.there());

        *failing.steps() = vec!["write"];
        let left = instance.follow(&file);
        assert!(left.stale.is_none() && left.error.is_some(), "{number}");
        assert!(!instance.there(), "{number}");
    }
}

/// The last step fails: the file is right, and the next pass finishes what is missing.
#[test]
fn a_writer_that_was_cut_off_is_finished_by_the_next_pass() {
    let instance = Instance::new();
    let failing = Failing::default();
    let file = EdgeFile::new(instance.edge()).with_files(Box::new(failing.clone()));
    let garden = instance.site("garden", Visibility::Internal);
    assert_eq!(instance.follow(&file), Left::default());
    let keys = instance.contents().keys;

    *failing.steps() = vec!["after write", "settle"];
    instance.set(garden, 1);
    assert!(instance.follow(&file).error.is_some());
    assert_eq!(instance.told(), [site("garden", false, 1)]);
    let mark = instance.contents().mark.0;
    let marks = instance.db.edge_marks().unwrap();
    assert!(marks.next == Some(mark) && marks.last != Some(mark));

    let left = instance.follow(&file);
    let error = left.error.unwrap();
    assert!(
        error.starts_with("the file of edge is written, but not everything about it is saved: "),
        "{error}"
    );
    assert_eq!((left.stale, left.closed), (None, 0));

    failing.steps().clear();
    assert_eq!(instance.follow(&file), Left::default());
    let expected = EdgeMarks {
        last: Some(mark),
        next: None,
    };
    assert_eq!(instance.db.edge_marks().unwrap(), expected);
    assert_eq!(instance.contents().keys, keys, "nobody has to log in again");
}

/// Cut off before the file was written: the database knows a mark that no file has. The old one still counts.
#[test]
fn a_mark_without_its_file_does_no_harm() {
    let instance = Instance::new();
    let file = EdgeFile::new(instance.edge());
    assert_eq!(instance.follow(&file), Left::default());
    let (before, marks) = (instance.contents(), instance.db.edge_marks().unwrap());
    let cut_off = EdgeMarks {
        next: Some([9; MARK_BYTES]),
        ..marks
    };
    assert!(instance.db.move_edge_marks(&marks, &cut_off).unwrap());
    assert_eq!(instance.follow(&file), Left::default());
    assert_eq!(instance.contents(), before);
    assert_eq!(instance.db.edge_marks().unwrap(), marks);
}

/// New keys are asked for while a pass writes: this file does not count any more, and the next pass makes new keys.
#[test]
fn new_keys_that_are_asked_for_during_a_pass_are_not_lost() {
    #[derive(Debug)]
    struct Meanwhile(Database);
    impl Files for Meanwhile {
        fn read(&self, directory: &Path) -> Result<Contents, EdgeDbError> {
            RealFiles.read(directory)
        }
        fn write(&self, directory: &Path, contents: &Contents) -> Result<(), EdgeDbError> {
            self.0.replace_pass_keys(&CTX).unwrap();
            RealFiles.write(directory, contents)
        }
        fn settle(&self, directory: &Path) -> io::Result<()> {
            RealFiles.settle(directory)
        }
        fn remove(&self, directory: &Path) -> io::Result<()> {
            RealFiles.remove(directory)
        }
    }
    let instance = Instance::new();
    let garden = instance.site("garden", Visibility::Internal);
    let calm = EdgeFile::new(instance.edge());
    assert_eq!(instance.follow(&calm), Left::default());
    let keys = instance.contents().keys;
    instance.set(garden, 1);
    let same = Database::open(&instance.dir.path().join("test.sqlite3")).unwrap();
    let busy = EdgeFile::new(instance.edge()).with_files(Box::new(Meanwhile(same)));
    assert_eq!(instance.follow(&busy), Left::default());
    assert_eq!(instance.contents().keys, keys);
    assert_eq!(instance.db.edge_marks().unwrap(), EdgeMarks::default());
    assert_eq!(instance.follow(&calm), Left::default());
    assert!(!keys.contains(&instance.contents().keys[0]));
}

/// A group that whoever runs the tests is in, and `path` does not belong to.
#[cfg(unix)]
pub(crate) fn another_group(path: &Path) -> u32 {
    use std::os::unix::fs::MetadataExt as _;
    let own = std::fs::metadata(path).unwrap().gid();
    let said = std::process::Command::new("id").arg("-G").output().unwrap();
    String::from_utf8(said.stdout)
        .unwrap()
        .split_whitespace()
        .map(|group| group.parse().unwrap())
        .find(|group| *group != own)
        .expect("whoever runs this test has to be in a second group")
}

/// #104: an operator gives the directory to the group of `edge`. The next pass gives the file to it too, with the same keys, so nobody has to give
/// the password again.
#[cfg(unix)]
#[test]
fn another_group_of_the_directory_is_given_to_the_file() {
    use std::os::unix::fs::MetadataExt as _;
    let instance = Instance::new();
    let garden = instance.site("garden", Visibility::Internal);
    instance.set(garden, 1);
    let edge = EdgeFile::new(instance.edge());
    assert_eq!(instance.follow(&edge), Left::default());
    let before = instance.contents();
    assert!(lends_own_group(&instance.edge()));
    assert!(!lends_own_group(&instance.dir.path().join("gone")));

    let group = |path: &Path| std::fs::metadata(path).unwrap().gid();
    let own = group(&instance.edge());
    let other = another_group(&instance.edge());
    std::os::unix::fs::chown(instance.edge(), None, Some(other)).unwrap();
    assert!(!lends_own_group(&instance.edge()));
    let file = instance.edge().join(FILE_NAME);
    assert_eq!(group(&file), own);
    // As long as it cannot be handed over, `edge` can read none of it, though nothing in it is wrong.
    let failing = Failing::default();
    failing.steps().push("write");
    let stuck = EdgeFile::new(instance.edge()).with_files(Box::new(failing));
    let left = instance.follow(&stuck);
    assert!(left.error.is_some());
    assert_eq!((left.stale, left.closed), (None, 1));
    assert!(instance.there());
    assert_eq!(instance.follow(&edge), Left::default());
    assert_eq!(group(&file), other);
    let after = instance.contents();
    assert_eq!((&after.sites, &after.keys), (&before.sites, &before.keys));
    // Once is enough.
    assert_eq!(instance.follow(&edge), Left::default());
    assert_eq!(instance.contents(), after);
}

/// The tests of the passes have steps of their own. The real one brings the directory to the disk, so it needs one.
#[test]
fn settling_really_looks_at_the_directory() {
    let instance = Instance::new();
    let _left = instance.follow(&EdgeFile::new(instance.edge()));
    RealFiles.settle(&instance.edge()).unwrap();
    assert!(RealFiles.settle(&instance.dir.path().join("gone")).is_err());
}

#[test]
fn edge_is_missed_as_soon_as_a_site_has_a_password_or_there_was_a_file() {
    let instance = Instance::new();
    let garden = instance.site("garden", Visibility::Internal);
    let routes = || {
        let directory = instance.dir.path().join("routes");
        SiteRoutes::new(Some(directory), instance.dir.path().join("lock"))
    };
    let lacks = || lacks_edge(&routes(), &instance.db);
    assert!(!lacks());
    instance.set(garden, 1);
    assert!(lacks());
    let edge = EdgeFile::new(instance.edge());
    assert!(!lacks_edge(&routes().with_edge(Some(edge)), &instance.db));
    instance.remove(garden);
    assert!(!lacks());
    // Then the file that was made is not looked after any more.
    let _left = instance.follow(&EdgeFile::new(instance.edge()));
    assert!(lacks());
}
