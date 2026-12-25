//! Tests of [`crate::routes`].

use stuffcloud_core::account::Login;
use stuffcloud_core::admin_account::{AccountState, AdminAccountSpec};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::zone::{Domain, Zone};

use super::*;
use crate::{
    NewSite, PersonDeletion, PersonWrite, Preconditions, ServiceDelete, Site, SiteCreation,
    SiteHost, SiteName, SiteOwner, SiteStep, Whose, WriteContext, ZoneWrite,
};

const NOW: i64 = 1_800_000_000_000;

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("routes.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: None,
        dry_run,
    }
}

fn domain(name: &str) -> Domain {
    Domain::parse(name).unwrap()
}

fn put(db: &Database, name: &str, zone: &Zone, dry_run: bool) {
    let written = db
        .put_zone(
            &domain(name),
            zone,
            None,
            &Preconditions::default(),
            &ctx(dry_run),
        )
        .unwrap();
    assert!(matches!(written, ZoneWrite::Written(_)));
}

fn open_zone() -> Zone {
    Zone {
        public_sites: true,
        anonymous_hosting: true,
        ..Zone::default()
    }
}

/// A site without content.
fn new_site(
    db: &Database,
    zone: &str,
    name: SiteName<'_>,
    visibility: Visibility,
    host: &SiteHost<'_>,
) -> Site {
    let SiteCreation::Created { site, .. } = db
        .create_site(
            &NewSite {
                zone: &domain(zone),
                name,
                visibility,
                app_host: "app.example.com",
            },
            host,
            &ctx(false),
        )
        .unwrap()
    else {
        panic!("the site was refused");
    };
    *site
}

/// A published site.
fn site(
    db: &Database,
    zone: &str,
    name: SiteName<'_>,
    visibility: Visibility,
    host: &SiteHost<'_>,
) {
    let made = new_site(db, zone, name, visibility, host);
    crate::tests::publish(db, &domain(zone), &chosen(&made.name), NOW);
}

fn chosen(name: &str) -> Subdomain {
    Subdomain::parse(name).unwrap()
}

/// `(base, files)` as text.
fn listed(db: &Database) -> Vec<(String, Vec<String>)> {
    db.serving()
        .unwrap()
        .routes
        .into_iter()
        .map(|(base, files)| (base, files.into_iter().collect()))
        .collect()
}

fn one(base: &str, files: &[&str]) -> (String, Vec<String>) {
    (
        base.to_owned(),
        files.iter().map(|file| (*file).to_owned()).collect(),
    )
}

/// How many counted transactions `work` committed.
fn counted(work: impl FnOnce()) -> u64 {
    let before = served().writes;
    work();
    served().writes.wrapping_sub(before)
}

/// The same with how many answers `work` gave that say how a zone or a site is.
fn told(work: impl FnOnce()) -> (u64, u64) {
    let before = served();
    work();
    let now = served();
    (
        now.writes.wrapping_sub(before.writes),
        now.answers.wrapping_sub(before.answers),
    )
}

#[test]
fn every_site_of_an_enabled_zone_has_its_file() {
    let (_dir, db) = db();
    let alice = db
        .create_user("alice", UserKind::Person, Role::User, None, 1)
        .unwrap()
        .id;
    let host = SiteHost::Session { user_id: alice };
    let zone = Zone {
        sub_level: Some("web".to_owned()),
        ..open_zone()
    };
    put(&db, "example.org", &zone, false);
    put(&db, "example.net", &open_zone(), false);
    assert_eq!(listed(&db), []);
    let (garden, diary) = (chosen("garden"), chosen("diary"));
    site(
        &db,
        "example.org",
        SiteName::Chosen(&garden),
        Visibility::Public,
        &host,
    );
    site(
        &db,
        "example.org",
        SiteName::Chosen(&diary),
        Visibility::Internal,
        &host,
    );
    site(
        &db,
        "example.net",
        SiteName::Random(&[[0; stuffcloud_core::subdomain::RANDOM_LEN]]),
        Visibility::Internal,
        &SiteHost::Anonymous,
    );
    let drawn = char::from(stuffcloud_core::subdomain::RANDOM_ALPHABET[0])
        .to_string()
        .repeat(stuffcloud_core::subdomain::RANDOM_LEN);
    let nobodys = one("example.net", &[&format!("{drawn}.internal-anonymous")]);
    let files = ["diary.internal-account", "garden.public-account"];
    assert_eq!(
        listed(&db),
        [nobodys.clone(), one("web.example.org", &files)]
    );

    // The warning page is a setting of the zone, also of one without sites.
    let without = |zone: Zone| Zone {
        interstitial: false,
        ..zone
    };
    put(&db, "example.org", &without(zone.clone()), false);
    put(&db, "example.com", &without(open_zone()), false);
    assert_eq!(
        listed(&db),
        [
            one("example.com", &[NO_INTERSTITIAL]),
            nobodys.clone(),
            one("web.example.org", &[NO_INTERSTITIAL, files[0], files[1]]),
        ]
    );

    let off = Zone {
        enabled: false,
        ..without(zone)
    };
    put(&db, "example.org", &off, false);
    assert_eq!(
        listed(&db),
        [one("example.com", &[NO_INTERSTITIAL]), nobodys]
    );
}

/// What no write of the app leaves behind, a database edited by hand can hold.
#[test]
fn a_row_that_makes_no_sense_is_not_served() {
    let (_dir, db) = db();
    put(&db, "example.org", &open_zone(), false);
    let alice = db
        .create_user("alice", UserKind::Person, Role::User, None, 1)
        .unwrap()
        .id;
    let host = SiteHost::Session { user_id: alice };
    for (name, visibility) in [("one", Visibility::Public), ("two", Visibility::Internal)] {
        site(
            &db,
            "example.org",
            SiteName::Chosen(&chosen(name)),
            visibility,
            &host,
        );
    }
    let run = |sql: &str| db.lock().unwrap().execute_batch(sql).unwrap();
    run("UPDATE zones SET public_sites = 0");
    assert_eq!(listed(&db), [one("example.org", &["two.internal-account"])]);
    run("UPDATE sites SET name = '../two' WHERE name = 'two'");
    assert_eq!(listed(&db), []);
    run("UPDATE sites SET name = 'two' WHERE name = '../two'; UPDATE zones SET dns_name = '../up'");
    assert_eq!(listed(&db), []);
    for (visibility, file) in [("internal", true), ("public", true), ("secret", false)] {
        assert_eq!(route_of(&row(visibility, true), true).is_some(), file);
    }
    assert_eq!(route_of(&row("public", false), true), None);
}

fn row(visibility: &str, owned: bool) -> SiteRow {
    SiteRow {
        name: "two".to_owned(),
        visibility: visibility.to_owned(),
        owned,
        password: None,
    }
}

#[test]
fn only_a_committed_write_to_zones_or_sites_counts() {
    let (_dir, db) = db();
    let mut alice = 0;
    assert_eq!(
        counted(|| {
            alice = db
                .create_user("alice", UserKind::Person, Role::User, None, 1)
                .unwrap()
                .id;
        }),
        0
    );
    assert_eq!(counted(|| put(&db, "example.org", &open_zone(), true)), 0);
    assert_eq!(counted(|| put(&db, "example.org", &open_zone(), false)), 1);
    assert_eq!(counted(|| put(&db, "example.org", &open_zone(), false)), 0);
    let host = SiteHost::Session { user_id: alice };
    let garden = chosen("garden");
    let internal = Visibility::Internal;
    let make = || {
        let _site = new_site(
            &db,
            "example.org",
            SiteName::Chosen(&garden),
            internal,
            &host,
        );
    };
    assert_eq!(counted(make), 1);
    crate::tests::publish(&db, &domain("example.org"), &garden, NOW);
    let owner = SiteOwner::Session { user_id: alice };
    let public = |dry_run| {
        let changed = db
            .change_visibility(1, &owner, Visibility::Public, &ctx(dry_run))
            .unwrap();
        assert!(matches!(changed, SiteStep::Done(..)));
    };
    assert_eq!(counted(|| public(true)), 0);
    assert_eq!(counted(|| public(false)), 1);
    assert_eq!(
        counted(|| assert!(!db.serving().unwrap().routes.is_empty())),
        0
    );
    let gone = || {
        let deleted = db
            .delete_own_account(
                alice,
                &Preconditions::default(),
                crate::SiteFiles::Go,
                &ctx(false),
            )
            .unwrap();
        assert!(matches!(deleted, PersonDeletion::Deleted(_)));
    };
    assert_eq!(counted(gone), 1);
    assert_eq!(listed(&db), []);
    // Another handle, another thread: neither is mixed up with this one.
    let elsewhere = std::thread::scope(|scope| {
        scope
            .spawn(|| counted(|| put(&db, "example.net", &open_zone(), false)))
            .join()
            .unwrap()
    });
    assert_eq!(elsewhere, 1);
    assert_eq!(counted(|| ()), 0);
}

/// SF54: the sites of a disabled account are offline. They are not changed, so they come back as they were.
#[test]
fn the_sites_of_a_disabled_account_are_not_served() {
    let (_dir, db) = db();
    let zone = Zone {
        interstitial: false,
        ..open_zone()
    };
    put(&db, "example.org", &zone, false);
    put(&db, "example.net", &open_zone(), false);
    let mut ids = Vec::new();
    for login in ["alice", "bob"] {
        let user = db
            .create_user(login, UserKind::Person, Role::User, None, 1)
            .unwrap();
        ids.push(user.id);
    }
    let alice = SiteHost::Session { user_id: ids[0] };
    let bob = SiteHost::Session { user_id: ids[1] };
    let make = |zone: &str, name: &str, visibility, host: &SiteHost<'_>| {
        site(&db, zone, SiteName::Chosen(&chosen(name)), visibility, host);
    };
    make("example.org", "garden", Visibility::Public, &alice);
    make("example.org", "diary", Visibility::Internal, &alice);
    make("example.net", "old", Visibility::Internal, &alice);
    make("example.org", "other", Visibility::Public, &bob);
    // One site was off already.
    let off = Zone {
        enabled: false,
        ..open_zone()
    };
    put(&db, "example.net", &off, false);

    let all = [one(
        "example.org",
        &[
            ".no-interstitial",
            "diary.internal-account",
            "garden.public-account",
            "other.public-account",
        ],
    )];
    let without = [one(
        "example.org",
        &[".no-interstitial", "other.public-account"],
    )];
    let set = |state, role, dry_run| {
        let written = db
            .put_person(
                &Login::parse("alice").unwrap(),
                AdminAccountSpec { role, state },
                None,
                &Preconditions::default(),
                &ctx(dry_run),
            )
            .unwrap();
        let PersonWrite::Written { sites, .. } = written else {
            panic!("the write did not go ahead");
        };
        (sites.offline, sites.online)
    };
    let (active, disabled) = (AccountState::Active, AccountState::Disabled);
    assert_eq!(listed(&db), all);
    assert_eq!(set(disabled, Role::User, true), (2, 0));
    assert_eq!(listed(&db), all);
    assert_eq!(set(disabled, Role::User, false), (2, 0));
    assert_eq!(listed(&db), without);
    assert_eq!(set(disabled, Role::User, false), (0, 0));
    assert_eq!(set(disabled, Role::Moderator, false), (0, 0));
    // Its zone is on again, the account is not.
    put(&db, "example.net", &open_zone(), false);
    assert_eq!(listed(&db), without);
    put(&db, "example.net", &off, false);
    assert_eq!(set(active, Role::User, true), (0, 2));
    assert_eq!(listed(&db), without);
    assert_eq!(set(active, Role::User, false), (0, 2));
    assert_eq!(listed(&db), all);
    assert_eq!(set(active, Role::Moderator, false), (0, 0));
}

/// Disabling and enabling say something about the sites of the account, if it has any, also when repeated.
#[test]
fn an_answer_about_the_state_of_an_account_counts_when_it_has_sites() {
    let (_dir, db) = db();
    put(&db, "example.org", &open_zone(), false);
    let set = |login: &str, role, state, dry_run| {
        let _outcome = db
            .put_person(
                &Login::parse(login).unwrap(),
                AdminAccountSpec { role, state },
                None,
                &Preconditions::default(),
                &ctx(dry_run),
            )
            .unwrap();
    };
    let (active, disabled) = (AccountState::Active, AccountState::Disabled);
    let (user, moderator) = (Role::User, Role::Moderator);
    for login in ["alice", "bob"] {
        let made = db
            .create_user(login, UserKind::Person, user, None, 1)
            .unwrap();
        let host = SiteHost::Session { user_id: made.id };
        if login == "alice" {
            let name = chosen("garden");
            site(
                &db,
                "example.org",
                SiteName::Chosen(&name),
                Visibility::Internal,
                &host,
            );
        }
    }
    for (role, state, dry_run, counts) in [
        (user, disabled, true, (0, 0)),
        (user, disabled, false, (1, 1)),
        (user, disabled, false, (0, 1)),
        (moderator, disabled, false, (1, 1)),
        (moderator, active, false, (1, 1)),
        (moderator, active, false, (0, 1)),
        (moderator, active, true, (0, 0)),
        (user, active, false, (0, 0)),
    ] {
        let step = format!("{role:?} {state:?} {dry_run}");
        assert_eq!(
            told(|| set("alice", role, state, dry_run)),
            counts,
            "{step}"
        );
        assert_eq!(told(|| set("bob", role, state, dry_run)), (0, 0), "{step}");
    }
}

/// It has no sites when it goes (ADR 0052), so its deletion takes none away.
#[test]
fn the_deletion_of_a_service_account_is_no_answer_about_a_site() {
    let (_dir, db) = db();
    put(&db, "example.org", &open_zone(), false);
    for login in ["robot", "idle"] {
        let made = db
            .create_user(login, UserKind::Service, Role::User, None, 1)
            .unwrap();
        if login == "robot" {
            site(
                &db,
                "example.org",
                SiteName::Chosen(&chosen("garden")),
                Visibility::Internal,
                &SiteHost::Token {
                    user_id: made.id,
                    scopes: &Scopes::parse(["sites:write"]).unwrap(),
                },
            );
        }
    }
    let delete = |login: &str, dry_run| {
        db.delete_service_account(
            &Login::parse(login).unwrap(),
            &Preconditions::default(),
            crate::SiteFiles::Go,
            &ctx(dry_run),
        )
        .unwrap()
    };
    for (login, dry_run, refused) in [
        ("robot", true, true),
        ("robot", false, true),
        ("idle", true, false),
        ("idle", false, false),
    ] {
        let step = format!("{login} {dry_run}");
        let counts = told(|| {
            let outcome = delete(login, dry_run);
            let stranded = matches!(outcome, ServiceDelete::Stranded(_));
            let deleted = matches!(outcome, ServiceDelete::Deleted(_));
            assert_eq!((stranded, deleted), (refused, !refused), "{step}");
        });
        assert_eq!(counts, (0, 0), "{step}");
    }
    let missing = told(|| assert_eq!(delete("idle", false), ServiceDelete::NotFound));
    assert_eq!(missing, (0, 0));
}

/// (writes, answers) of everything that changes, removes or makes a site or a zone.
#[test]
fn an_answer_about_a_zone_or_a_site_counts_also_when_nothing_changed() {
    let (_dir, db) = db();
    let person = |login: &str| {
        db.create_user(login, UserKind::Person, Role::User, None, 1)
            .unwrap()
            .id
    };
    let alice = person("alice");
    let host = SiteHost::Session { user_id: alice };
    let zone = domain("example.org");
    let garden = chosen("garden");
    let internal = Visibility::Internal;

    let write = |dry_run| put(&db, "example.org", &open_zone(), dry_run);
    assert_eq!(told(|| write(true)), (0, 0));
    assert_eq!(told(|| write(false)), (1, 1));
    assert_eq!(told(|| write(false)), (0, 1));
    assert_eq!(told(|| write(true)), (0, 0));

    let make = || {
        let _site = new_site(
            &db,
            "example.org",
            SiteName::Chosen(&garden),
            internal,
            &host,
        );
    };
    assert_eq!(told(make), (1, 0), "a new site takes nothing away");
    let publish = || crate::tests::publish(&db, &zone, &garden, NOW);
    assert_eq!(told(publish), (1, 1), "with the end it has");

    let id = db
        .site(&zone, &garden, Whose::Everybody)
        .unwrap()
        .unwrap()
        .id;
    let change = |id: i64, owner: &SiteOwner<'_>, visibility, dry_run| {
        let _outcome = db
            .change_visibility(id, owner, visibility, &ctx(dry_run))
            .unwrap();
    };
    let owner = SiteOwner::Session { user_id: alice };
    let bob = SiteOwner::Session {
        user_id: person("bob"),
    };
    let public = Visibility::Public;
    assert_eq!(told(|| change(id, &owner, public, true)), (0, 0));
    assert_eq!(told(|| change(id, &owner, public, false)), (1, 1));
    assert_eq!(told(|| change(id, &owner, public, false)), (0, 1));
    assert_eq!(told(|| change(id, &owner, public, true)), (0, 0));
    assert_eq!(told(|| change(id + 1, &owner, internal, false)), (0, 1));
    assert_eq!(told(|| change(id, &bob, internal, false)), (0, 1));

    let remove_zone = |dry_run| {
        let _outcome = db
            .delete_zone(&zone, &Preconditions::default(), &ctx(dry_run))
            .unwrap();
    };
    assert_eq!(told(|| remove_zone(false)), (0, 0), "refused");
    let remove = |dry_run| {
        let _outcome = db.delete_site(id, Whose::Everybody, &ctx(dry_run)).unwrap();
    };
    assert_eq!(told(|| remove(true)), (0, 0));
    assert_eq!(told(|| remove(false)), (1, 1));
    assert_eq!(told(|| remove(false)), (0, 1));

    let erase = |login: &str, dry_run| {
        let _outcome = db
            .delete_person(
                &Login::parse(login).unwrap(),
                None,
                &Preconditions::default(),
                crate::SiteFiles::Go,
                &ctx(dry_run),
            )
            .unwrap();
    };
    assert_eq!(told(|| erase("bob", false)), (0, 0), "nothing to take away");
    let make_again = || {
        site(
            &db,
            "example.org",
            SiteName::Chosen(&garden),
            internal,
            &host,
        );
    };
    crate::tests::files_gone(&db);
    make_again();
    assert_eq!(told(|| erase("alice", true)), (0, 0));
    assert_eq!(told(|| erase("alice", false)), (1, 1));
    assert_eq!(told(|| erase("alice", false)), (0, 1));

    assert_eq!(told(|| remove_zone(true)), (0, 0));
    assert_eq!(told(|| remove_zone(false)), (1, 1));
    assert_eq!(told(|| remove_zone(false)), (0, 1));
}
