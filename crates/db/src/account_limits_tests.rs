//! Tests of [`crate::account_limits`].

use stuffcloud_core::Subdomain;
use stuffcloud_core::anonymous_sites::AnonymousSites;
use stuffcloud_core::etag::Condition;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::zone::{Domain, Zone};

use super::*;
use crate::tests::{delete_site, files_gone, publish};
use crate::{NewSite, SiteCreation, SiteHost, SiteName};

const NOW: i64 = 1_800_000_000_000;
/// 90 days, written out a second time.
const HOLD: i64 = 7_776_000_000;

struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: Some("user:1/session".to_owned()),
        dry_run,
    }
}

fn login(text: &str) -> Login {
    Login::parse(text).unwrap()
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

const INSTANCE: AccountLimits = AccountLimits {
    sites: None,
    storage_megabytes: None,
    site_megabytes: None,
    site_files: None,
    site_folders: None,
};

const fn sites(sites: u32) -> AccountLimits {
    AccountLimits {
        sites: Some(sites),
        ..INSTANCE
    }
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::tests::migrated(&dir.path().join("limits.sqlite3"));
        for (name, kind) in [
            ("alice", UserKind::Person),
            ("bob", UserKind::Person),
            ("deploy", UserKind::Service),
        ] {
            let _ = db.create_user(name, kind, Role::User, None, 1).unwrap();
        }
        let none = Preconditions::default();
        let _ = db
            .put_zone(&org(), &Zone::default(), None, &none, &ctx(false))
            .unwrap();
        Self { _dir: dir, db }
    }

    fn quotas(&self, sites_per_account: u32) {
        let body = format!(r#"{{"sites_per_account":{sites_per_account}}}"#);
        let none = Preconditions::default();
        let _ = self
            .db
            .put("settings", "quotas", &body, &none, &ctx(false))
            .unwrap();
    }

    fn of(&self, name: &str) -> LimitsOfAccount {
        self.db.account_limits(&login(name), NOW).unwrap().unwrap()
    }

    fn put(&self, name: &str, limits: &AccountLimits, dry_run: bool) -> LimitsWrite {
        let none = Preconditions::default();
        self.db
            .put_account_limits(&login(name), limits, &none, &ctx(dry_run))
            .unwrap()
    }

    fn create(&self, owner: &str, name: &str) -> SiteCreation {
        let user_id = self.of(owner).user_id;
        let scopes = Scopes::parse(["sites:write"]).unwrap();
        let host = if owner == "deploy" {
            SiteHost::Token {
                user_id,
                scopes: &scopes,
            }
        } else {
            SiteHost::Session { user_id }
        };
        self.db
            .create_site(
                &NewSite {
                    zone: &org(),
                    name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                    visibility: Visibility::Internal,
                    app_host: "app.example.net",
                },
                &host,
                &ctx(false),
            )
            .unwrap()
    }

    fn made(&self, owner: &str, name: &str) -> bool {
        matches!(self.create(owner, name), SiteCreation::Created { .. })
    }

    /// Deletes a site that was published for a day, so its name is held.
    fn delete(&self, name: &str) {
        let name = Subdomain::parse(name).unwrap();
        publish(&self.db, &org(), &name, NOW - 86_400_000);
        assert!(delete_site(&self.db, &org(), &name, &ctx(false)).is_some());
        files_gone(&self.db);
    }
}

#[test]
fn without_a_value_an_account_follows_the_instance() {
    let scene = Scene::new();
    let before = scene.of("alice");
    assert_eq!((before.own, before.updated_at), (INSTANCE, None));
    assert_eq!(
        (&before.in_effect, before.sites_used),
        (&Quotas::default(), 0)
    );
    assert_eq!(before.usage, SiteUsage::default());
    scene.quotas(2);
    assert_eq!(scene.of("alice").in_effect.sites_per_account, 2);
    let _ = scene.put("alice", &sites(3), false);
    scene.quotas(1);
    assert_eq!(scene.of("alice").in_effect.sites_per_account, 3);
    assert_eq!(scene.of("bob").in_effect.sites_per_account, 1);
    // The value is taken away again, and nothing of it is left.
    let _ = scene.put("alice", &INSTANCE, false);
    scene.quotas(9);
    let after = scene.of("alice");
    assert_eq!((after.own, after.updated_at), (INSTANCE, None));
    assert_eq!(after.in_effect.sites_per_account, 9);
    let conn = scene.db.lock().unwrap();
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM account_limits", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn a_write_says_what_it_did_and_is_audited() {
    let scene = Scene::new();
    let skip = scene.db.audit_log().unwrap().len();
    let LimitsWrite::Written {
        change,
        previous,
        current,
    } = scene.put("alice", &sites(5), true)
    else {
        panic!("not written");
    };
    assert_eq!(change, Change::Updated);
    assert_eq!(
        (&previous.own, &previous.in_effect),
        (&INSTANCE, &Quotas::default())
    );
    assert_eq!((&current.own, current.updated_at), (&sites(5), Some(NOW)));
    assert_eq!(current.in_effect.sites_per_account, 5);
    // That was a dry run.
    assert_eq!(scene.of("alice"), *previous);
    assert_eq!(scene.db.audit_log().unwrap().len(), skip);

    let _ = scene.put("alice", &sites(5), false);
    assert_eq!(scene.of("alice"), *current);
    assert!(matches!(
        scene.put("alice", &sites(5), false),
        LimitsWrite::Written { change: Change::Unchanged, previous, current }
            if previous == current && current.own == sites(5)
    ));
    let _ = scene.put("alice", &sites(0), false);
    let _ = scene.put("alice", &INSTANCE, false);
    let _ = scene.put("alice", &INSTANCE, false);
    let log = scene.db.audit_log().unwrap();
    let id = current.user_id.to_string();
    let rows: Vec<_> = log[skip..]
        .iter()
        .map(|row| {
            assert_eq!(row.action, "user.site_limit_changed");
            assert_eq!((row.kind.as_str(), &row.key), ("user", &id));
            assert_eq!(row.actor.as_deref(), Some("user:1/session"));
            (
                row.before.as_deref().unwrap(),
                row.after.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(rows, [("instance", "5"), ("5", "0"), ("0", "instance")]);
}

/// Each number is stored for itself, and has a row of its own in the audit log when it changes.
#[test]
fn each_limit_is_kept_and_audited() {
    let scene = Scene::new();
    let skip = scene.db.audit_log().unwrap().len();
    let all = AccountLimits {
        sites: Some(1),
        storage_megabytes: Some(2),
        site_megabytes: Some(3),
        site_files: Some(4),
        site_folders: Some(5),
    };
    let _ = scene.put("alice", &all, false);
    let now = scene.of("alice");
    assert_eq!(now.own, all);
    let expected = Quotas {
        sites_per_account: 1,
        storage_megabytes: 2,
        site_megabytes: 3,
        site_files: 4,
        site_folders: 5,
    };
    assert_eq!(now.in_effect, expected);
    let owner = |name: &str| Some(scene.of(name).user_id);
    assert_eq!(scene.db.quotas_for(owner("alice")).unwrap(), expected);
    let others = scene.db.quotas_for(owner("bob")).unwrap();
    assert_eq!(others, Quotas::default());
    // Sites without an account have limits of their own (#54).
    let nobodys = AnonymousSites::default().quotas();
    assert_ne!(nobodys, others);
    assert_eq!(scene.db.quotas_for(None).unwrap(), nobodys);
    // Only what changes has a row, and one that is left needs no other.
    let two = AccountLimits {
        storage_megabytes: Some(0),
        site_files: Some(4),
        ..INSTANCE
    };
    let _ = scene.put("alice", &two, false);
    assert_eq!(scene.of("alice").own, two);
    let log = scene.db.audit_log().unwrap();
    let rows: Vec<_> = log[skip..]
        .iter()
        .map(|row| {
            (
                row.action.as_str(),
                row.before.as_deref().unwrap(),
                row.after.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("user.site_limit_changed", "instance", "1"),
            ("user.storage_limit_changed", "instance", "2"),
            ("user.site_size_limit_changed", "instance", "3"),
            ("user.site_files_limit_changed", "instance", "4"),
            ("user.site_folders_limit_changed", "instance", "5"),
            ("user.site_limit_changed", "1", "instance"),
            ("user.storage_limit_changed", "2", "0"),
            ("user.site_size_limit_changed", "3", "instance"),
            ("user.site_folders_limit_changed", "5", "instance"),
        ]
    );
}

#[test]
fn a_write_names_the_version_it_is_based_on() {
    let scene = Scene::new();
    let etag = |name: &str| scene.of(name).etag();
    let first = etag("alice");
    assert_ne!(first, etag("bob"));
    // What the account does changes no version.
    assert!(scene.made("alice", "garden"));
    assert_eq!(etag("alice"), first);
    let based = Preconditions {
        if_match: Some(Condition::parse(&format!("\"{first}\"")).unwrap()),
        ..Preconditions::default()
    };
    let put = |limits: &AccountLimits| {
        scene
            .db
            .put_account_limits(&login("alice"), limits, &based, &ctx(false))
            .unwrap()
    };
    assert!(matches!(put(&sites(5)), LimitsWrite::Written { .. }));
    assert_ne!(etag("alice"), first);
    assert_eq!(put(&sites(6)), LimitsWrite::PreconditionFailed);
    assert_eq!(scene.of("alice").own, sites(5));
    assert_eq!(scene.put("nobody", &sites(5), false), LimitsWrite::NotFound);
    assert_eq!(
        scene.db.account_limits(&login("nobody"), NOW).unwrap(),
        None
    );
}

/// A limit counts for new sites only, for programs as for persons; the names held after a deletion count as well.
#[test]
fn a_limit_refuses_new_sites_and_takes_none() {
    let scene = Scene::new();
    scene.quotas(1);
    for owner in ["alice", "deploy"] {
        let name = |number: u32| format!("{owner}-{number}");
        assert!(scene.made(owner, &name(1)));
        assert_eq!(scene.create(owner, &name(2)), SiteCreation::TooManySites(1));
        let _ = scene.put(owner, &sites(2), false);
        assert!(scene.made(owner, &name(2)));
        assert_eq!(scene.create(owner, &name(3)), SiteCreation::TooManySites(2));
        let _ = scene.put(owner, &sites(0), false);
        scene.delete(&name(1));
        let now = scene.of(owner);
        assert_eq!((now.in_effect.sites_per_account, now.sites_used), (0, 2));
        assert_eq!(scene.create(owner, &name(1)), SiteCreation::TooManySites(0));
        // The end of the hold frees the place.
        let later = scene.db.account_limits(&login(owner), NOW + HOLD);
        assert_eq!(later.unwrap().unwrap().sites_used, 1);
    }
    assert!(scene.made("bob", "bob-1"));
}

/// The limits of accounts are not those of sites without one, which `quotas_for` gives for no account.
#[test]
fn the_limits_of_the_instance_are_those_of_accounts() {
    let scene = Scene::new();
    assert_eq!(scene.db.quotas().unwrap(), Quotas::default());
    scene.quotas(7);
    assert_eq!(scene.db.quotas().unwrap().sites_per_account, 7);
    assert_eq!(
        scene.db.quotas_for(None).unwrap(),
        AnonymousSites::default().quotas()
    );
}

#[test]
fn settings_that_cannot_be_read_are_an_error() {
    let scene = Scene::new();
    let _ = scene
        .db
        .put(
            "settings",
            "quotas",
            "{}",
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap();
    assert!(matches!(
        scene.db.account_limits(&login("alice"), NOW),
        Err(DbError::Corrupt("the settings group quotas cannot be read"))
    ));
    assert!(matches!(
        scene.db.quotas(),
        Err(DbError::Corrupt("the settings group quotas cannot be read"))
    ));
}
