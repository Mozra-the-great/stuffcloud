//! A site with a password is never served without the question for it (ADR 0063): the routes and the file of `edge` together, on a
//! real disk, with a failure at every step, and with a process that dies there.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::read_once::ReadId;
use stuffcloud_core::site_route::{Guard, SiteKind};
use stuffcloud_db::SitePassword;
use stuffcloud_edge_db::{Contents, EdgeDbError};

use super::*;
use crate::edge_file::Files;
use crate::edge_file::tests::{CTX, Instance, password};

#[path = "text_reads_tests.rs"]
mod texts;

/// Which of the steps fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    /// This one.
    Only(usize),
    /// This one and everything after it: the process is dead.
    From(usize),
}

/// The real disk, for the routes and for the file, with one count of the steps that change something.
#[derive(Debug, Clone)]
struct Faulty {
    fault: Fault,
    steps: Arc<AtomicUsize>,
}

impl Faulty {
    fn new(fault: Fault) -> Self {
        Self {
            fault,
            steps: Arc::default(),
        }
    }

    fn step(&self) -> io::Result<()> {
        let step = self.steps.fetch_add(1, Ordering::SeqCst);
        let fails = match self.fault {
            Fault::None => false,
            Fault::Only(this) => step == this,
            Fault::From(first) => step >= first,
        };
        if fails {
            Err(ErrorKind::StorageFull.into())
        } else {
            Ok(())
        }
    }
}

impl Disk for Faulty {
    fn list(&self, directory: &Path) -> io::Result<Vec<(String, Kind)>> {
        RealDisk.list(directory)
    }
    fn make_directory(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.make_directory(path)
    }
    fn make_file(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.make_file(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.rename(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.remove_file(path)
    }
    fn remove_directory(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.remove_directory(path)
    }
    fn sync(&self, directory: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.sync(directory)
    }
}

impl Files for Faulty {
    fn read(&self, directory: &Path) -> Result<Contents, EdgeDbError> {
        stuffcloud_edge_db::read(directory)
    }
    fn write(&self, directory: &Path, contents: &Contents) -> Result<(), EdgeDbError> {
        self.step()?;
        stuffcloud_edge_db::write(directory, contents)?;
        Ok(self.step()?)
    }
    fn settle(&self, directory: &Path) -> io::Result<()> {
        self.step()?;
        stuffcloud_edge_db::settle(directory)
    }
    fn remove(&self, directory: &Path) -> io::Result<()> {
        self.step()?;
        stuffcloud_edge_db::remove(directory)?;
        self.step()
    }
    fn remove_mark(&self, marks: &Path, id: ReadId) -> io::Result<()> {
        self.step()?;
        stuffcloud_edge_db::marks::remove(marks, id)
    }
}

/// What a visitor gets from a site.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    /// Its content.
    Open,
    /// The question for this password.
    Asked(SitePassword),
}

/// What the web server and `edge` do with what is on the disk. A site that is not in it is unknown.
fn seen(instance: &Instance) -> BTreeMap<String, Seen> {
    let known: BTreeMap<String, SitePassword> = stuffcloud_edge_db::read(&instance.edge())
        .map(|contents| crate::edge_file::tests::told(&contents))
        .unwrap_or_default()
        .into_iter()
        .map(|(host, _public, password)| (host, password))
        .collect();
    let Ok(entries) = std::fs::read_dir(instance.dir.path().join("routes/example.org")) else {
        return BTreeMap::new();
    };
    let mut kinds: BTreeMap<String, bool> = BTreeMap::new();
    for entry in entries {
        let file = entry.unwrap().file_name().into_string().unwrap();
        let (name, suffix) = file.split_once('.').unwrap();
        let protected = SiteKind::of_suffix(suffix).unwrap().guard() != Guard::None;
        // Of two files, Caddy follows the one that asks.
        *kinds.entry(name.to_owned()).or_default() |= protected;
    }
    kinds
        .into_iter()
        .filter_map(|(name, protected)| {
            let seen = if protected {
                Seen::Asked(known.get(&format!("{name}.example.org"))?.clone())
            } else {
                Seen::Open
            };
            Some((name, seen))
        })
        .collect()
}

fn routes(instance: &Instance, disk: &Faulty) -> SiteRoutes {
    let edge = EdgeFile::new(instance.edge())
        .with_marks(Some(instance.marks()))
        .with_files(Box::new(disk.clone()));
    SiteRoutes {
        disk: Box::new(disk.clone()),
        patience: Duration::from_millis(20),
        ..SiteRoutes::new(
            Some(instance.dir.path().join("routes")),
            instance.dir.path().join("lock"),
        )
    }
    .with_edge(Some(edge))
}

fn is_clean(standing: &Standing) -> bool {
    !standing.failed()
}

fn pass(instance: &Instance, fault: Fault) -> (Standing, usize) {
    let disk = Faulty::new(fault);
    let (standing, _worse) = routes(instance, &disk).compare(&instance.db).unwrap();
    (standing, disk.steps.load(Ordering::SeqCst))
}

/// One change of a site, from the state that `before` makes. `garden` is what changes.
struct Case {
    name: &'static str,
    before: fn(&Instance) -> i64,
    change: fn(&Instance, i64),
    /// What a visitor gets of it afterwards.
    after: Option<Seen>,
}

fn cases() -> Vec<Case> {
    fn open(instance: &Instance) -> i64 {
        instance.site("garden", Visibility::Public)
    }
    fn guarded(instance: &Instance) -> i64 {
        let id = open(instance);
        instance.set(id, 1);
        id
    }
    vec![
        Case {
            name: "the first publish",
            before: |instance| {
                let id = instance.draft("garden", Visibility::Public);
                instance.set(id, 1);
                id
            },
            change: |instance, _id| instance.publish("garden"),
            after: Some(Seen::Asked(password(1))),
        },
        Case {
            name: "the first password",
            before: open,
            change: |instance, id| instance.set(id, 1),
            after: Some(Seen::Asked(password(1))),
        },
        Case {
            name: "another password",
            before: guarded,
            change: |instance, id| instance.set(id, 2),
            after: Some(Seen::Asked(password(2))),
        },
        Case {
            name: "no password",
            before: guarded,
            change: |instance, id| instance.remove(id),
            after: Some(Seen::Open),
        },
        Case {
            name: "offline",
            before: guarded,
            change: |instance, id| instance.take_down(id),
            after: None,
        },
    ]
}

/// Whatever step fails, alone or with everything after it: a visitor gets what was right before the change, or nothing, or what is
/// right after it, and `app` says "done" only for the last two. The next pass, which is also the first of a restart, puts it right.
#[test]
fn a_failure_or_the_end_of_the_process_at_any_step_opens_nothing() {
    for case in cases() {
        for from in [false, true] {
            for step in 0.. {
                let fault = if from {
                    Fault::From(step)
                } else {
                    Fault::Only(step)
                };
                let what = format!("{}, {fault:?}", case.name);
                let instance = Instance::new();
                // Another one, which must not change.
                let shed = instance.site("shed", Visibility::Internal);
                instance.set(shed, 9);
                let id = (case.before)(&instance);
                assert!(is_clean(&pass(&instance, Fault::None).0), "{what}");
                let before = seen(&instance).remove("garden");
                (case.change)(&instance, id);

                let (standing, steps) = pass(&instance, fault);
                let now = seen(&instance);
                let garden = now.get("garden").cloned();
                let allowed = [None, before.clone(), case.after.clone()];
                assert!(allowed.contains(&garden), "{what}: {garden:?}");
                if !standing.is_unsafe() && garden.is_some() {
                    assert_eq!(garden, case.after, "{what}: nobody was told");
                }
                let shed = now.get("shed");
                assert!(
                    [None, Some(&Seen::Asked(password(9)))].contains(&shed),
                    "{what}: {shed:?}"
                );

                let (standing, _steps) = pass(&instance, Fault::None);
                assert_eq!(standing, Standing::default(), "{what}");
                let now = seen(&instance);
                assert_eq!(now.get("garden"), case.after.as_ref(), "{what}");
                assert_eq!(now["shed"], Seen::Asked(password(9)), "{what}");
                if step >= steps {
                    assert!(step >= 2, "{what}: every step was tried");
                    break;
                }
            }
        }
    }
}

/// Without the lock nobody knows whether a newer file is being written. The site that got a password is closed at once.
#[test]
fn without_the_lock_a_site_that_got_a_password_is_closed() {
    let instance = Instance::new();
    let garden = instance.site("garden", Visibility::Public);
    let shed = instance.site("shed", Visibility::Public);
    instance.set(shed, 1);
    assert!(is_clean(&pass(&instance, Fault::None).0));
    let held = locked(&instance.dir.path().join("lock"), Duration::ZERO).unwrap();
    instance.set(garden, 1);
    instance.set(shed, 2);
    // Bounded: a lock that is waited for without an end has to fail here, not to keep the test going (#467).
    let (sender, receiver) = std::sync::mpsc::channel();
    let in_time = std::thread::scope(|scope| {
        let _pass = scope.spawn(|| sender.send(pass(&instance, Fault::None).0));
        let in_time = receiver.recv_timeout(Duration::from_secs(10));
        // A pass that still waits gets the lock now, and the scope ends.
        drop(held);
        in_time
    });
    let standing = in_time.expect("the pass did not wait without an end");
    assert_eq!(standing.unchecked.as_deref(), Some(LOCK_HELD));
    let now = seen(&instance);
    assert_eq!(now.get("garden"), None);
    // The old password still counts, and nobody was told anything else.
    assert_eq!(now["shed"], Seen::Asked(password(1)));
    assert!(is_clean(&pass(&instance, Fault::None).0));
    let now = seen(&instance);
    assert_eq!(now["garden"], Seen::Asked(password(1)));
    assert_eq!(now["shed"], Seen::Asked(password(2)));
}

/// An instance that lost its setting asks all the same: the route says so, and nobody answers for `edge`.
#[test]
fn without_a_directory_for_edge_the_route_still_asks() {
    let instance = Instance::new();
    let garden = instance.site("garden", Visibility::Public);
    instance.set(garden, 1);
    let routes = SiteRoutes::new(
        Some(instance.dir.path().join("routes")),
        instance.dir.path().join("lock"),
    );
    assert!(routes.enabled() && !routes.can_protect());
    let (standing, _worse) = routes.compare(&instance.db).unwrap();
    assert_eq!(standing, Standing::default());
    assert_eq!(seen(&instance), BTreeMap::new());
    let file = instance
        .dir
        .path()
        .join("routes/example.org/garden.public-account-protected");
    assert!(file.exists());
}

/// The file of `edge` counts like a route: a write is told, `/readyz` says so, and it is tried again.
#[test]
fn an_old_file_that_stays_is_no_success() {
    let instance = Instance::new();
    let garden = instance.site("garden", Visibility::Public);
    instance.set(garden, 1);
    assert!(is_clean(&pass(&instance, Fault::None).0));
    instance.db.replace_pass_keys(&CTX).unwrap();
    let (standing, _steps) = pass(&instance, Fault::From(0));
    assert_eq!(
        standing.left_open,
        BTreeSet::from([PathBuf::from("edge.sqlite3")])
    );
    assert!(standing.is_unsafe() && standing.worse_than(&Standing::default()));
}

#[test]
fn only_an_instance_with_routes_and_a_file_can_protect() {
    let edge = || Some(EdgeFile::new(PathBuf::from("edge")));
    let with = |routes: Option<&str>, edge| {
        SiteRoutes::new(routes.map(PathBuf::from), PathBuf::from("lock"))
            .with_edge(edge)
            .can_protect()
    };
    assert!(with(Some("routes"), edge()));
    assert!(!with(Some("routes"), None));
    assert!(!with(None, edge()));
}
