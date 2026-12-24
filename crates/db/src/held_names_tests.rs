//! Tests of [`crate::held_names`].

use stuffcloud_core::Subdomain;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::zone::Zone;

use super::*;
use crate::store::Preconditions;
use crate::{NewSite, SiteCreation, SiteHost, SiteName};

const NOW: i64 = 1_800_000_000_000;
/// 90 days, written out a second time.
const HOLD: i64 = 7_776_000_000;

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
                app_host: "app.example.net",
            },
            &SiteHost::Session { user_id },
            &ctx(NOW, false),
        );
        matches!(outcome.unwrap(), SiteCreation::Created { .. })
    }

    /// Makes a site of alice and deletes it.
    fn hold(&self, name: &str) {
        assert!(self.create(name, self.alice));
        let _ = self
            .db
            .delete_site(&org(), &Subdomain::parse(name).unwrap(), &ctx(NOW, false))
            .unwrap();
    }

    fn page(&self, after: Option<&str>, limit: u16, now: i64) -> (Vec<String>, Option<String>) {
        let query = HeldNameQuery {
            after: after.map(str::to_owned),
            limit,
        };
        let page = self.db.held_names(&org(), &query, now).unwrap().unwrap();
        let names = page.names.into_iter().map(|hold| hold.name).collect();
        (names, page.next)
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
    let page = scene.db.held_names(&com, &query, NOW).unwrap().unwrap();
    assert_eq!(page.names, []);
    let none = Domain::parse("example.net").unwrap();
    assert_eq!(scene.db.held_names(&none, &query, NOW).unwrap(), None);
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
    };
    let release = |name: &str, now, dry_run| {
        scene
            .db
            .release_name(&org(), name, &ctx(now, dry_run))
            .unwrap()
    };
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
    let elsewhere = scene.db.release_name(&none, "shed", &ctx(NOW, false));
    assert_eq!(elsewhere.unwrap(), None);
    assert_eq!(scene.released().len(), 1);
}

/// Without an owner nobody could take the name until the end; an admin still can free it.
#[test]
fn the_name_of_a_deleted_account_can_be_released() {
    let scene = Scene::new();
    scene.hold("garden");
    let login = stuffcloud_core::account::Login::parse("alice").unwrap();
    let _ = scene
        .db
        .delete_person(&login, None, &Preconditions::default(), &ctx(NOW, false))
        .unwrap();
    let released = scene
        .db
        .release_name(&org(), "garden", &ctx(NOW, false))
        .unwrap()
        .unwrap();
    assert_eq!(released.owner, None);
    assert!(scene.create("garden", scene.bob));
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
