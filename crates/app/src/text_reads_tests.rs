//! Tests of [`crate::text_reads`]: texts that can be read once, on a real disk, with a failure at every step of `app` and with a visitor at every
//! moment (ADR 0074). `edge` is played by [`visit`], which does what `crates/edge/src/service.rs` does.

use stuffcloud_core::read_once::READ_ID_BYTES;
use stuffcloud_core::site_text::{PageForm, ReadOnce, TextFileRecord, TextRecord};
use stuffcloud_db::{EdgeOrigin, NewText, Preconditions, Site, SiteUsage, TextStart, Whose};
use stuffcloud_edge_db::{FILE_NAME, Once, Side, find, marks};

use super::*;
use crate::edge_file::tests::NOW;
use crate::text_reads::{lacks_marks, presume_read};

fn id(byte: u8) -> ReadId {
    ReadId::from_bytes([byte; READ_ID_BYTES])
}

impl Instance {
    /// Publishes the text `byte` as the site `id`; `once`: it can be read once.
    fn text(&self, site: i64, byte: u8, once: bool) {
        let draft = format!("{byte:032x}");
        let record = TextRecord {
            title: "A title".to_owned(),
            files: vec![TextFileRecord {
                name: "notes.md".to_owned(),
                language: None,
            }],
            pictures: false,
            size: None,
            once: once.then(|| id(byte)),
            etag: format!("text {byte}"),
        };
        let usage = SiteUsage {
            bytes: 10,
            files: 2,
            folders: 2,
        };
        let none = Preconditions::default();
        let new = NewText {
            site,
            preconditions: &none,
            draft: &draft,
            record: &record,
            page: PageForm {
                renderer: 1,
                pictures: false,
            },
            usage,
            lifetime: None,
            replaces_files: false,
        };
        let started = self.db.start_text(&new, &self.owner, &CTX).unwrap();
        assert!(matches!(started, TextStart::Started(..)));
        let _begun = self
            .db
            .begin_text(site, &draft, None, &self.owner, &CTX)
            .unwrap();
        let _done = self.db.finish_publish(site, &draft, &usage, &CTX).unwrap();
    }

    fn read_of(&self, site: i64) -> Option<ReadOnce> {
        let site: Site = self.db.site_by_id(site, Whose::Everybody).unwrap().unwrap();
        site.text.unwrap().once
    }

    fn marks_there(&self) -> Vec<ReadId> {
        marks::list(&self.marks(), 100).unwrap().0
    }
}

/// Somebody confirms on the page of a site: which text they get.
fn visit(instance: &Instance, name: &str) -> Option<ReadId> {
    let host = format!("{name}.example.org");
    let once = || {
        find(&instance.edge(), Side::Internet, &host)
            .ok()
            .flatten()?
            .once
    };
    let Some(Once::Unread(id)) = once() else {
        return None;
    };
    let first = marks::mark(&instance.marks(), id).ok()? == marks::Marking::First;
    (first && once() == Some(Once::Unread(id))).then_some(id)
}

/// A published text that can be read once, and a pass that tells `edge`.
fn told(byte: u8) -> (Instance, i64) {
    let instance = Instance::new();
    let garden = instance.draft("garden", Visibility::Public);
    instance.text(garden, byte, true);
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    (instance, garden)
}

fn read(presumed: bool) -> impl Fn(Option<ReadOnce>) -> bool {
    move |once| matches!(once, Some(ReadOnce::Read { presumed: is, .. }) if is == presumed)
}

#[test]
fn the_app_follows_what_edge_noted() {
    let (instance, garden) = told(1);
    assert_eq!(instance.read_of(garden), Some(ReadOnce::Unread(id(1))));
    assert_eq!(visit(&instance, "garden"), Some(id(1)));
    assert_eq!(visit(&instance, "garden"), None);
    // As long as the app is stopped, nothing else happens.
    assert_eq!(instance.marks_there(), [id(1)]);
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    assert!(read(false)(instance.read_of(garden)));
    assert_eq!(instance.marks_there(), [], "nobody needs it any more");
    assert_eq!(visit(&instance, "garden"), None);
    let actions: Vec<String> = instance
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .map(|row| row.action)
        .collect();
    assert_eq!(actions.last().unwrap(), stuffcloud_db::SITE_TEXT_READ);
}

/// The update that gives `edge` a group of its own (ADR 0072): the file is written again with the same keys, and no text is lost.
#[cfg(unix)]
#[test]
fn another_group_of_the_directory_uses_no_text_up() {
    let (instance, garden) = told(1);
    let mark = || stuffcloud_edge_db::mark_of(&instance.edge()).unwrap();
    let before = mark();
    let other = crate::edge_file::tests::another_group(&instance.edge());
    std::os::unix::fs::chown(instance.edge(), None, Some(other)).unwrap();
    for _pass in 0..2 {
        assert_eq!(pass(&instance, Fault::None).0, Standing::default());
        assert_eq!(instance.read_of(garden), Some(ReadOnce::Unread(id(1))));
    }
    assert!(mark() != before, "the file is a new one");
    assert_eq!(visit(&instance, "garden"), Some(id(1)));
}

/// The acceptance criterion of #53 with a crash: whatever step of `app` fails, alone or with everything after it, each text is read once at most, and a
/// new one can still be read.
#[test]
fn a_failure_at_any_step_shows_no_text_twice() {
    for replaced in [false, true] {
        for from in [false, true] {
            for step in 0.. {
                let fault = if from {
                    Fault::From(step)
                } else {
                    Fault::Only(step)
                };
                let what = format!("replaced: {replaced}, {fault:?}");
                let (instance, garden) = told(1);
                let shed = instance.draft("shed", Visibility::Public);
                instance.text(shed, 9, true);
                assert!(is_clean(&pass(&instance, Fault::None).0));
                let mut seen = vec![visit(&instance, "garden")];
                if replaced {
                    instance.text(garden, 2, true);
                }
                let (_standing, steps) = pass(&instance, fault);
                seen.push(visit(&instance, "garden"));
                seen.push(visit(&instance, "garden"));
                // The next start.
                assert_eq!(
                    pass(&instance, Fault::None).0,
                    Standing::default(),
                    "{what}"
                );
                seen.push(visit(&instance, "garden"));
                assert_eq!(
                    pass(&instance, Fault::None).0,
                    Standing::default(),
                    "{what}"
                );
                seen.push(visit(&instance, "garden"));
                let mut seen: Vec<ReadId> = seen.into_iter().flatten().collect();
                seen.sort();
                let expected = if replaced {
                    vec![id(1), id(2)]
                } else {
                    vec![id(1)]
                };
                assert_eq!(seen, expected, "{what}");
                assert!(read(false)(instance.read_of(garden)), "{what}");
                assert_eq!(instance.marks_there(), [], "{what}");
                // The other one is as unread as before.
                assert_eq!(visit(&instance, "shed"), Some(id(9)), "{what}");
                if step >= steps {
                    assert!(step >= 2, "{what}: every step was tried");
                    break;
                }
            }
        }
    }
}

/// While a file still says "unread", its mark has to stay.
#[test]
fn a_mark_stays_until_edge_knows_the_rest() {
    let (instance, garden) = told(1);
    let shed = instance.site("shed", Visibility::Public);
    instance.set(shed, 1);
    assert!(is_clean(&pass(&instance, Fault::None).0));
    assert_eq!(visit(&instance, "garden"), Some(id(1)));
    // The disk is full, so the file cannot be written.
    let (standing, _steps) = pass(&instance, Fault::From(0));
    assert!(standing.failed());
    assert!(read(false)(instance.read_of(garden)));
    assert_eq!(instance.marks_there(), [id(1)]);
    assert_eq!(visit(&instance, "garden"), None);
    // That closes nothing else, and is nothing that somebody has to be told.
    assert!(!standing.is_unsafe());
    let there = find(&instance.edge(), Side::Internet, "shed.example.org");
    assert!(there.unwrap().is_some());
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    assert_eq!(instance.marks_there(), []);
}

/// The same without a mark: then the old file must not stay.
#[test]
fn a_file_that_says_unread_goes_when_there_is_no_mark() {
    let (instance, _garden) = told(1);
    let done = presume_read(&instance.db, &CTX).unwrap();
    assert_eq!((done.texts, done.dry_run), (1, false));
    let (standing, _steps) = pass(&instance, Fault::Only(0));
    assert!(standing.failed());
    assert!(!instance.edge().join(FILE_NAME).exists());
    assert_eq!(visit(&instance, "garden"), None);
    // And when it cannot go, whoever asked is told.
    let (instance, _garden) = told(1);
    let _done = presume_read(&instance.db, &CTX).unwrap();
    assert!(pass(&instance, Fault::From(0)).0.is_unsafe());
}

/// The app has no right to remove a mark, or something else is in the way. The text stays read.
#[test]
fn a_mark_that_cannot_be_removed_is_no_unread_text() {
    let (instance, garden) = told(1);
    // Nothing removes a directory that is not empty, and it has the name.
    let name = instance.marks().join(id(1).name());
    std::fs::create_dir_all(name.join("full")).unwrap();
    assert_eq!(visit(&instance, "garden"), None, "it counts as a mark");
    for _pass in 0..2 {
        assert_eq!(pass(&instance, Fault::None).0, Standing::default());
        assert!(read(false)(instance.read_of(garden)));
        assert_eq!(visit(&instance, "garden"), None);
    }
    assert!(name.exists());
    instance.text(garden, 2, true);
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    assert_eq!(visit(&instance, "garden"), Some(id(2)));
}

/// Nothing that lies there hides a mark, and nothing but marks is touched.
#[test]
fn other_files_among_the_marks_are_left_alone() {
    let (instance, garden) = told(1);
    for number in 0..1_100 {
        std::fs::write(instance.marks().join(format!("a{number}")), "x").unwrap();
    }
    // One that belongs to no text of this instance.
    let _first = marks::mark(&instance.marks(), id(7)).unwrap();
    assert_eq!(visit(&instance, "garden"), Some(id(1)));
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    assert!(read(false)(instance.read_of(garden)));
    for number in 0..1_100 {
        assert!(instance.marks().join(format!("a{number}")).exists());
        std::fs::remove_file(instance.marks().join(format!("a{number}"))).unwrap();
    }
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    assert_eq!(instance.marks_there(), []);
}

/// The marks of texts that `edge` does not know at this moment, because they are offline, count too, and stay until then.
#[test]
fn a_text_that_went_offline_keeps_its_mark_until_it_is_noted() {
    let (instance, garden) = told(1);
    instance.take_down(garden);
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    // `edge` had read the older file just before.
    let _first = marks::mark(&instance.marks(), id(1)).unwrap();
    let edge = EdgeFile::new(instance.edge()).with_marks(Some(instance.marks()));
    edge.clear(&instance.db, &[]);
    assert_eq!(instance.marks_there(), [id(1)]);
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    assert!(read(false)(instance.read_of(garden)));
}

#[test]
fn marks_that_cannot_be_read_are_said_and_tried_again() {
    let (instance, garden) = told(1);
    std::fs::remove_dir(instance.marks()).unwrap();
    let (standing, _steps) = pass(&instance, Fault::None);
    let reason = standing.error.clone().unwrap();
    assert!(
        reason.starts_with("nobody can say which texts were read that can be read once: "),
        "{reason}"
    );
    assert!(standing.failed() && !standing.is_unsafe());
    assert_eq!(instance.read_of(garden), Some(ReadOnce::Unread(id(1))));
    std::fs::create_dir(instance.marks()).unwrap();
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    // What is wrong with the file comes first.
    std::fs::remove_dir(instance.marks()).unwrap();
    instance.text(garden, 2, true);
    let reason = pass(&instance, Fault::Only(0)).0.error.unwrap();
    assert!(reason.starts_with("the file of edge"), "{reason}");
}

/// What becomes of the file.
type Damage = fn(&Instance);

/// The four ways to a file that this database did not leave there.
#[test]
fn an_older_database_takes_no_text_for_unread() {
    let copy = |instance: &Instance| {
        std::fs::copy(
            instance.edge().join(FILE_NAME),
            instance.dir.path().join("copy"),
        )
        .unwrap()
    };
    let cases: [(&str, Damage); 4] = [
        ("gone", |instance| {
            std::fs::remove_file(instance.edge().join(FILE_NAME)).unwrap();
        }),
        ("damaged", |instance| {
            std::fs::write(instance.edge().join(FILE_NAME), "no database").unwrap();
        }),
        ("of a later state of this database", |instance| {
            let origin = EdgeOrigin {
                written: Some([3; 16]),
                writing: Some([4; 16]),
                deleted: false,
            };
            instance.db.set_edge_origin(&origin).unwrap();
        }),
        ("of a time before this database had one", |instance| {
            instance.db.set_edge_origin(&EdgeOrigin::default()).unwrap();
        }),
    ];
    for (what, change) in cases {
        let (instance, garden) = told(1);
        let _copied = copy(&instance);
        // An offline one as well.
        let shed = instance.draft("shed", Visibility::Public);
        instance.text(shed, 2, true);
        instance.take_down(shed);
        let open = instance.draft("open", Visibility::Public);
        instance.text(open, 3, false);
        assert!(is_clean(&pass(&instance, Fault::None).0));
        change(&instance);
        assert_eq!(
            pass(&instance, Fault::None).0,
            Standing::default(),
            "{what}"
        );
        for site in [garden, shed] {
            assert!(read(true)(instance.read_of(site)), "{what}");
        }
        assert_eq!(instance.read_of(open), None);
        assert_eq!(visit(&instance, "garden"), None, "{what}");
        // Only what was there then. The next text is a new one.
        instance.text(garden, 4, true);
        for _pass in 0..2 {
            assert_eq!(pass(&instance, Fault::None).0, Standing::default());
        }
        assert_eq!(visit(&instance, "garden"), Some(id(4)), "{what}");
    }
}

/// What looks like that and is not: nothing is taken for read.
#[test]
fn a_first_start_an_update_and_new_keys_burn_nothing() {
    let unread = |instance: &Instance, garden, what: &str| {
        assert_eq!(pass(instance, Fault::None).0, Standing::default(), "{what}");
        assert_eq!(
            instance.read_of(garden),
            Some(ReadOnce::Unread(id(1))),
            "{what}"
        );
    };
    // The text was there before the app ever wrote a file.
    let instance = Instance::new();
    let garden = instance.draft("garden", Visibility::Public);
    instance.text(garden, 1, true);
    unread(&instance, garden, "a first start");
    assert_eq!(visit(&instance, "garden"), Some(id(1)));

    // The file is that of the build before, whose format this one cannot read.
    let (instance, garden) = told(1);
    let conn = rusqlite::Connection::open(instance.edge().join(FILE_NAME)).unwrap();
    conn.execute_batch("PRAGMA user_version = 2; DROP TABLE protected_sites;")
        .unwrap();
    drop(conn);
    unread(&instance, garden, "an update");

    // An instance that had no marks so far, and one whose setting was away for a while.
    let (instance, garden) = told(1);
    let without = SiteRoutes::new(
        Some(instance.dir.path().join("routes")),
        instance.dir.path().join("lock"),
    )
    .with_edge(Some(EdgeFile::new(instance.edge())));
    assert!(!without.can_read_once() && lacks_marks(&without, &instance.db));
    assert_eq!(
        without.compare(&instance.db).unwrap().0,
        Standing::default()
    );
    unread(&instance, garden, "no marks");
    assert!(!lacks_marks(
        &routes(&instance, &Faulty::new(Fault::None)),
        &instance.db
    ));

    let (instance, garden) = told(1);
    instance.db.replace_pass_keys(&CTX).unwrap();
    unread(&instance, garden, "new keys");

    // Files of a new form of rights: written again as a whole, by the app itself.
    let (instance, garden) = told(1);
    instance.set(garden, 5);
    unread(&instance, garden, "another file of our own");
}

/// The app was cut off while it wrote the file, or deleted it itself because it could not write it.
#[test]
fn a_file_that_the_app_itself_left_or_deleted_burns_nothing() {
    for from in [false, true] {
        for step in 0.. {
            let fault = if from {
                Fault::From(step)
            } else {
                Fault::Only(step)
            };
            for keys in [false, true] {
                let (instance, garden) = told(1);
                let shed = instance.site("shed", Visibility::Public);
                instance.set(shed, 1);
                assert!(is_clean(&pass(&instance, Fault::None).0));
                instance.set(shed, 2);
                if keys {
                    instance.db.replace_pass_keys(&CTX).unwrap();
                }
                let (_standing, steps) = pass(&instance, fault);
                // The next one is cut off too, at its first step.
                let _standing = pass(&instance, Fault::From(0));
                assert_eq!(pass(&instance, Fault::None).0, Standing::default());
                assert_eq!(
                    instance.read_of(garden),
                    Some(ReadOnce::Unread(id(1))),
                    "{fault:?}, new keys: {keys}"
                );
                assert_eq!(visit(&instance, "garden"), Some(id(1)));
                if keys && step >= steps {
                    assert!(step >= 2);
                }
            }
            if step > 12 {
                break;
            }
        }
    }
}

/// Another file than ours is taken over while there is nothing to lose, and is not held against the first text after that.
#[test]
fn without_unread_texts_a_strange_file_is_taken_over() {
    let instance = Instance::new();
    let garden = instance.draft("garden", Visibility::Public);
    let (other, _theirs) = told(8);
    let _copied = std::fs::copy(
        other.edge().join(FILE_NAME),
        instance.edge().join(FILE_NAME),
    )
    .unwrap();
    // The app looks, and ends before it writes its own.
    let edge = EdgeFile::new(instance.edge()).with_marks(Some(instance.marks()));
    assert_eq!(edge.look(&instance.db), Looked::All);
    instance.text(garden, 1, true);
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    assert_eq!(visit(&instance, "garden"), Some(id(1)));
}

/// Nobody can say what the file is: a new one would hide that for ever.
#[test]
fn a_file_that_cannot_be_read_stays_while_there_are_unread_texts() {
    let (instance, garden) = told(1);
    let file = instance.edge().join(FILE_NAME);
    std::fs::rename(&file, instance.dir.path().join("away")).unwrap();
    std::fs::create_dir(&file).unwrap();
    let (standing, steps) = pass(&instance, Fault::None);
    assert_eq!(steps, 0, "nothing was changed");
    assert!(standing.is_unsafe());
    assert_eq!(
        standing.left_open,
        BTreeSet::from([PathBuf::from(FILE_NAME)])
    );
    assert_eq!(standing.missing, 1);
    let reason = standing.error.unwrap();
    assert!(
        reason.starts_with("nobody can say whether the file of edge belongs to the database, and there are texts that can be read once: "),
        "{reason}"
    );
    assert_eq!(instance.read_of(garden), Some(ReadOnce::Unread(id(1))));
    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(instance.dir.path().join("away"), &file).unwrap();
    assert_eq!(pass(&instance, Fault::None).0, Standing::default());
    assert_eq!(visit(&instance, "garden"), Some(id(1)));
}

#[test]
fn all_unread_texts_can_be_ended_at_once() {
    let (instance, garden) = told(1);
    let dry = stuffcloud_db::WriteContext {
        dry_run: true,
        ..CTX
    };
    let done = presume_read(&instance.db, &dry).unwrap();
    assert_eq!((done.texts, done.dry_run), (1, true));
    assert_eq!(instance.read_of(garden), Some(ReadOnce::Unread(id(1))));
    let before = served();
    assert_eq!(presume_read(&instance.db, &CTX).unwrap().texts, 1);
    let routes = routes(&instance, &Faulty::new(Fault::None));
    assert_eq!(routes.follow(&instance.db, before), Ok(()));
    assert_eq!(visit(&instance, "garden"), None);
    assert_eq!(presume_read(&instance.db, &CTX).unwrap().texts, 0);
    assert_eq!(
        instance.read_of(garden),
        Some(ReadOnce::Read {
            at: NOW,
            presumed: true
        })
    );
}

/// Whoever looks at a text sees at once that somebody has read it.
#[test]
fn a_look_at_a_text_takes_the_marks() {
    let (instance, garden) = told(1);
    let routes = routes(&instance, &Faulty::new(Fault::None));
    let edge = routes.edge.as_ref().unwrap();
    assert!(!edge.has_reads(&instance.db));
    let _first = visit(&instance, "garden");
    assert!(edge.has_reads(&instance.db));
    routes.take_reads(&instance.db);
    assert!(read(false)(instance.read_of(garden)));
    assert!(!edge.has_reads(&instance.db));
    // The mark stays for the pass that tells `edge`.
    assert_eq!(instance.marks_there(), [id(1)]);
    SiteRoutes::default().take_reads(&instance.db);
}

#[test]
fn only_an_instance_that_knows_the_marks_has_texts_that_can_be_read_once() {
    let with = |routes: Option<&str>, marks: Option<&str>| {
        let edge = EdgeFile::new(PathBuf::from("edge")).with_marks(marks.map(PathBuf::from));
        SiteRoutes::new(routes.map(PathBuf::from), PathBuf::from("lock"))
            .with_edge(Some(edge))
            .can_read_once()
    };
    assert!(with(Some("routes"), Some("marks")));
    assert!(!with(Some("routes"), None));
    assert!(!with(None, Some("marks")));
    assert!(!SiteRoutes::new(Some(PathBuf::new()), PathBuf::new()).can_read_once());
    let instance = Instance::new();
    assert!(
        !lacks_marks(&SiteRoutes::default(), &instance.db),
        "no texts"
    );
}
