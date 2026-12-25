//! Tests of [`crate::held_names`].

use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::zone::Zone;

use super::*;
use crate::store::Preconditions;
use crate::tests::{delete_site, files_gone, publish};
use crate::{NewSite, SiteCreation, SiteHost, SiteName};

const NOW: i64 = 1_800_000_000_000;
/// 90 days, written out a second time.
const HOLD: i64 = 7_776_000_000;
const APP: &str = "app.example.net";

struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
    alice: i64,
    bob: i64,
}

fn ctx(now: i64, dry_run: bool) -> WriteContext {
    WriteContext {
        now,
        actor: Some("user:1/session".to_owned()),
        dry_run,
    }
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("held.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let account = |login| {
            db.create_user(login, UserKind::Person, Role::User, None, 1)
                .unwrap()
                .id
        };
        let (alice, bob) = (account("alice"), account("bob"));
        let scene = Self {
            _dir: dir,
            db,
            alice,
            bob,
        };
        scene.put_zone("example.org");
        scene
    }

    fn put_zone(&self, domain: &str) {
        let _ = self
            .db
            .put_zone(
                &Domain::parse(domain).unwrap(),
                &Zone::default(),
                None,
                &Preconditions::default(),
                &ctx(NOW, false),
            )
            .unwrap();
    }

    fn create(&self, name: &str, user_id: i64) -> bool {
        let outcome = self.db.create_site(
            &NewSite {
                zone: &org(),
                name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                visibility: Visibility::Internal,
                app_host: APP,
            },
            &SiteHost::Session { user_id },
            &ctx(NOW, false),
        );
        matches!(outcome.unwrap(), SiteCreation::Created { .. })
    }

    /// Publishes a site in time for its name to be held.
    fn publish(&self, name: &str) {
        let name = Subdomain::parse(name).unwrap();
        publish(&self.db, &org(), &name, NOW - 86_400_000);
    }

    /// Makes a site of alice that is in use, and deletes it.
    fn hold(&self, name: &str) {
        assert!(self.create(name, self.alice));
        self.publish(name);
        let name = Subdomain::parse(name).unwrap();
        assert!(delete_site(&self.db, &org(), &name, &ctx(NOW, false)).is_some());
        files_gone(&self.db);
    }

    fn page(&self, after: Option<&str>, limit: u16, now: i64) -> (Vec<String>, Option<String>) {
        let query = HeldNameQuery {
            after: after.map(str::to_owned),
            limit,
        };
        let page = self.db.held_names(&org(), &query, APP, now);
        let page = page.unwrap().unwrap();
        let names = page.names.into_iter().map(|hold| hold.name).collect();
        (names, page.next)
    }

    fn answer(&self, name: &str, now: i64, dry_run: bool, former_app: bool) -> NameReleased {
        let release = NameRelease {
            zone: &org(),
            name,
            app_host: APP,
            former_app,
        };
        self.db.release_name(&release, &ctx(now, dry_run)).unwrap()
    }

    /// Releases a name that belongs to no former address of the app.
    fn release(&self, name: &str, now: i64, dry_run: bool) -> Option<OwnedHold> {
        match self.answer(name, now, dry_run, false) {
            NameReleased::Released(hold) => Some(hold),
            NameReleased::NotHeld => None,
            NameReleased::FormerApp(_) | NameReleased::AppAddress(_) => {
                panic!("an address of the app")
            }
        }
    }

    fn released(&self) -> Vec<(String, Option<String>)> {
        let log = self.db.audit_log().unwrap().into_iter();
        log.filter(|row| (row.kind.as_str(), row.action.as_str()) == ("site-name", "released"))
            .map(|row| (row.key, row.actor))
            .collect()
    }
}

#[test]
fn the_held_names_of_a_zone_come_in_pages() {
    let scene = Scene::new();
    assert_eq!(scene.page(None, 50, NOW), (vec![], None));
    for name in ["shed", "garden", "notes"] {
        scene.hold(name);
    }
    let _ = scene.create("roof", scene.alice);
    let list = |names: &[&str]| -> Vec<String> { names.iter().map(|n| (*n).to_owned()).collect() };
    let all = list(&["garden", "notes", "shed"]);
    assert_eq!(scene.page(None, 3, NOW), (all.clone(), None));
    let (first, next) = scene.page(None, 2, NOW);
    assert_eq!(
        (first, next.as_deref()),
        (list(&["garden", "notes"]), Some("notes"))
    );
    assert_eq!(scene.page(Some("notes"), 2, NOW), (list(&["shed"]), None));
    // Until the end of the hold and not longer, whether or not the purge ran.
    assert_eq!(scene.page(None, 3, NOW + HOLD - 1).0, all);
    assert_eq!(scene.page(None, 3, NOW + HOLD), (vec![], None));
    // Another zone has its own.
    scene.put_zone("example.com");
    let query = HeldNameQuery::default();
    let com = Domain::parse("example.com").unwrap();
    let page = scene
        .db
        .held_names(&com, &query, APP, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(page.names, []);
    let none = Domain::parse("example.net").unwrap();
    assert_eq!(scene.db.held_names(&none, &query, APP, NOW).unwrap(), None);
}

/// The name of a deleted account stays until the end of its hold. When an admin ends that, it leaves the file as well (L4 of
/// the review of #49).
#[test]
fn a_released_name_of_a_deleted_account_leaves_the_file() {
    let scene = Scene::new();
    for name in ["garden", "shed"] {
        scene.hold(name);
    }
    // The hold of an account that is there leaves nothing behind.
    assert!(scene.release("shed", NOW, false).is_some());
    let written = || {
        let conn = scene.db.lock().unwrap();
        let read =
            "SELECT COALESCE(MAX(CAST(value AS INTEGER)), 0) FROM instance_state WHERE name = ?1";
        let count: i64 = conn
            .query_row(read, [crate::account_deletion::TRACES_WRITTEN], |row| {
                row.get(0)
            })
            .unwrap();
        count
    };
    assert_eq!(written(), 0);
    let alice = stuffcloud_core::account::Login::parse("alice").unwrap();
    let deleted = scene.db.delete_person(
        &alice,
        None,
        &Preconditions::default(),
        crate::SiteFiles::Go,
        &ctx(NOW, false),
    );
    let _deleted = deleted.unwrap();
    let before = written();
    assert!(before > 0);
    let hold = scene.release("garden", NOW, true).unwrap();
    assert_eq!((hold.owner, written()), (None, before));
    assert!(scene.release("garden", NOW, false).is_some());
    assert_eq!(written(), before + 1);
}

#[test]
fn a_released_name_is_free_for_everybody() {
    let scene = Scene::new();
    scene.hold("garden");
    scene.hold("shed");
    assert!(!scene.create("garden", scene.bob));
    let expected = OwnedHold {
        name: "garden".to_owned(),
        address: "garden.example.org".to_owned(),
        owner: Some("alice".to_owned()),
        held_until: NOW + HOLD,
        former_app: Vec::new(),
    };
    let release = |name: &str, now, dry_run| scene.release(name, now, dry_run);
    // A dry run says the same and changes nothing.
    assert_eq!(release("garden", NOW, true).as_ref(), Some(&expected));
    assert!(!scene.create("garden", scene.bob));
    assert_eq!(scene.released(), []);

    assert_eq!(release("garden", NOW, false), Some(expected));
    assert_eq!(
        scene.released(),
        [(
            "garden.example.org".to_owned(),
            Some("user:1/session".to_owned())
        )]
    );
    assert_eq!(scene.page(None, 9, NOW).0, ["shed"]);
    assert!(scene.create("garden", scene.bob));
    // Not held: released already, never held, over, and in no zone.
    assert_eq!(release("garden", NOW, false), None);
    assert_eq!(release("roof", NOW, false), None);
    assert_eq!(release("shed", NOW + HOLD, false), None);
    let none = Domain::parse("example.net").unwrap();
    let elsewhere = NameRelease {
        zone: &none,
        name: "shed",
        app_host: APP,
        former_app: false,
    };
    assert_eq!(
        scene.db.release_name(&elsewhere, &ctx(NOW, false)).unwrap(),
        NameReleased::NotHeld
    );
    assert_eq!(scene.released().len(), 1);
}

/// Without an owner nobody could take the name until the end; an admin still can free it.
#[test]
fn the_name_of_a_deleted_account_can_be_released() {
    let scene = Scene::new();
    // One site is gone before the account, the other goes with it.
    scene.hold("garden");
    assert!(scene.create("shed", scene.alice));
    scene.publish("shed");
    // This one was never in use: nobody has to wait for its name.
    assert!(scene.create("attic", scene.alice));
    let login = stuffcloud_core::account::Login::parse("alice").unwrap();
    let _ = scene
        .db
        .delete_person(
            &login,
            None,
            &Preconditions::default(),
            crate::SiteFiles::Go,
            &ctx(NOW, false),
        )
        .unwrap();
    files_gone(&scene.db);
    assert_eq!(scene.page(None, 9, NOW).0, ["garden", "shed"]);
    for name in ["garden", "shed"] {
        assert!(!scene.create(name, scene.bob));
        let released = scene.release(name, NOW, false).unwrap();
        assert_eq!(released.owner, None);
        assert!(scene.create(name, scene.bob));
    }
    let actor = Some("user:1/session".to_owned());
    assert_eq!(
        scene.released(),
        [
            ("garden.example.org".to_owned(), actor.clone()),
            ("shed.example.org".to_owned(), actor)
        ]
    );
}

#[test]
fn a_site_base_finds_the_held_name_it_is_or_lies_below() {
    let scene = Scene::new();
    scene.hold("garden");
    let at = |base: &str, now| {
        let found = scene.db.held_name_at(base, now).unwrap();
        found.map(|hold| hold.address)
    };
    let garden = Some("garden.example.org".to_owned());
    assert_eq!(at("garden.example.org", NOW), garden);
    assert_eq!(at("web.garden.example.org", NOW + HOLD - 1), garden);
    assert_eq!(at("garden.example.org", NOW + HOLD), None);
    for other in ["example.org", "shed.example.org", "garden.example.com"] {
        assert_eq!(at(other, NOW), None, "{other}");
    }
}

/// SF53: a former address of the app is on the list and can be released, but only on purpose.
#[test]
fn a_former_address_of_the_app_needs_a_confirmation() {
    let scene = Scene::new();
    let hold = |host: &str, now| scene.db.hold_app_address(host, now).unwrap();
    scene.hold("garden");
    scene.hold("old");
    hold("old.example.org", NOW);
    hold("deep.old.example.org", NOW + 1);
    hold("shed.example.org", NOW + 2);
    hold(APP, NOW + 3);
    let old = OwnedHold {
        name: "old".to_owned(),
        address: "old.example.org".to_owned(),
        owner: Some("alice".to_owned()),
        held_until: NOW + 2 + HOLD,
        former_app: vec![
            "deep.old.example.org".to_owned(),
            "old.example.org".to_owned(),
        ],
    };
    let shed = OwnedHold {
        name: "shed".to_owned(),
        address: "shed.example.org".to_owned(),
        owner: None,
        held_until: NOW + 3 + HOLD,
        former_app: vec!["shed.example.org".to_owned()],
    };
    let page = |after: Option<&str>, limit, now| {
        let query = HeldNameQuery {
            after: after.map(str::to_owned),
            limit,
        };
        let page = scene.db.held_names(&org(), &query, APP, now).unwrap();
        page.unwrap()
    };
    let all = page(None, 50, NOW + 3);
    assert_eq!(all.next, None);
    assert_eq!(all.names[1..], [old.clone(), shed.clone()]);
    assert_eq!(all.names[0].former_app, Vec::<String>::new());
    // The two sorts of holds are one list, also from page to page.
    let first = page(None, 1, NOW + 3);
    assert_eq!(
        (first.names.len(), first.next.as_deref()),
        (1, Some("garden"))
    );
    let second = page(Some("garden"), 1, NOW + 3);
    assert_eq!(
        (second.names, second.next.as_deref()),
        (vec![old.clone()], Some("old"))
    );
    let third = page(Some("old"), 1, NOW + 3);
    assert_eq!((third.names, third.next), (vec![shed.clone()], None));

    let rows = scene.db.audit_log().unwrap().len();
    for dry_run in [true, false] {
        assert_eq!(
            scene.answer("old", NOW + 3, dry_run, false),
            NameReleased::FormerApp(old.former_app.clone())
        );
    }
    assert_eq!(
        scene.answer("old", NOW + 3, true, true),
        NameReleased::Released(old.clone())
    );
    assert_eq!(scene.db.audit_log().unwrap().len(), rows);
    assert!(!scene.create("old", scene.bob));
    assert_eq!(
        scene.answer("old", NOW + 3, false, true),
        NameReleased::Released(old)
    );
    let log = scene.db.audit_log().unwrap();
    let new: Vec<_> = log[rows..]
        .iter()
        .map(|row| (row.kind.as_str(), row.action.as_str(), row.key.as_str()))
        .collect();
    assert_eq!(
        new,
        [
            ("site-name", "released", "old.example.org"),
            ("app-address", "released", "deep.old.example.org"),
            ("app-address", "released", "old.example.org"),
        ]
    );
    assert!(scene.create("old", scene.bob));
    // Without a deleted site behind it, one row.
    assert!(!scene.create("shed", scene.bob));
    assert_eq!(
        scene.answer("shed", NOW + 3, false, true),
        NameReleased::Released(shed)
    );
    assert_eq!(scene.db.audit_log().unwrap().len(), rows + 5);
    assert_eq!(
        scene.answer("shed", NOW + 3, false, true),
        NameReleased::NotHeld
    );
    assert_eq!(
        scene.db.former_app_hosts(APP, NOW + 3).unwrap(),
        Vec::<String>::new()
    );
    // The confirmation does no harm where it is not needed.
    assert!(matches!(
        scene.answer("garden", NOW + 3, false, true),
        NameReleased::Released(_)
    ));
}

/// The hold of a former address ends by itself, and then it is on no list.
#[test]
fn a_former_address_is_listed_until_its_end() {
    let scene = Scene::new();
    scene.db.hold_app_address("old.example.org", NOW).unwrap();
    scene.db.hold_app_address(APP, NOW + 1).unwrap();
    assert_eq!(scene.page(None, 9, NOW + HOLD).0, ["old"]);
    assert_eq!(scene.page(None, 9, NOW + 1 + HOLD).0, Vec::<String>::new());
    assert_eq!(
        scene.answer("old", NOW + 1 + HOLD, false, true),
        NameReleased::NotHeld
    );
}

/// The address the app has is never released: not the one of the caller, nor the one that was in use last, which
/// is another one when a host command runs with a new configuration before the app does.
#[test]
fn the_address_of_the_app_is_never_released() {
    let scene = Scene::new();
    scene.hold("lodge");
    scene.hold("harbour");
    scene.db.hold_app_address("old.example.org", NOW).unwrap();
    scene.db.hold_app_address("a.old.example.org", NOW).unwrap();
    scene
        .db
        .hold_app_address("a.lodge.example.org", NOW)
        .unwrap();
    let answer = |name, host| {
        let release = NameRelease {
            zone: &org(),
            name,
            app_host: host,
            former_app: true,
        };
        scene.db.release_name(&release, &ctx(NOW, false)).unwrap()
    };
    let used = |host: &str| NameReleased::AppAddress(host.to_owned());
    for host in ["a.lodge.example.org", "harbour.example.org"] {
        assert_eq!(answer("lodge", host), used("a.lodge.example.org"));
    }
    assert_eq!(
        answer("harbour", "harbour.example.org"),
        used("harbour.example.org")
    );
    // A parent of the present address is needed as well, also when the app was there before.
    let query = HeldNameQuery::default();
    let page = scene
        .db
        .held_names(&org(), &query, "b.old.example.org", NOW);
    let names: Vec<_> = page.unwrap().unwrap().names;
    let names: Vec<_> = names.iter().map(|hold| hold.name.as_str()).collect();
    assert_eq!(names, ["harbour", "lodge"]);
    assert_eq!(
        answer("old", "b.old.example.org"),
        used("b.old.example.org")
    );
    // The end of the hold is no matter for the address in use: the app may have been off for long.
    let release = NameRelease {
        zone: &org(),
        name: "lodge",
        app_host: APP,
        former_app: true,
    };
    let later = ctx(NOW + 2 * HOLD, false);
    assert_eq!(
        scene.db.release_name(&release, &later).unwrap(),
        used("a.lodge.example.org")
    );
}
