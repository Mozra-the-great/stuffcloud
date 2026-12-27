//! Tests of [`crate::site_passwords`].

use stuffcloud_core::Subdomain;
use stuffcloud_core::account::Login;
use stuffcloud_core::admin_account::{AccountState, AdminAccountSpec};
use stuffcloud_core::etag::Condition;
use stuffcloud_core::hosting::{HostingDenial, Visibility};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::zone::{Domain, Zone};

use super::*;
use crate::{
    NewSite, PersonDeletion, Preconditions, SiteCreation, SiteFiles, SiteName, ZoneWrite, served,
};

const NOW: i64 = 1_800_000_000_000;

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: Some("user:1/session".to_owned()),
        dry_run,
    }
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

fn password(byte: u8) -> SitePassword {
    SitePassword {
        hash: format!("hash {byte}"),
        version: PasswordVersion([byte; VERSION_BYTES]),
    }
}

/// A zone that everybody may use, with two accounts.
struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
    alice: SiteOwner<'static>,
    bob: SiteOwner<'static>,
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("passwords.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let account = |login| SiteOwner::Session {
            user_id: db
                .create_user(login, UserKind::Person, Role::User, None, 1)
                .unwrap()
                .id,
        };
        let (alice, bob) = (account("alice"), account("bob"));
        let scene = Self {
            _dir: dir,
            db,
            alice,
            bob,
        };
        scene.zone(Zone::default());
        scene
    }

    fn zone(&self, zone: Zone) {
        let zone = Zone {
            public_sites: true,
            interstitial: true,
            ..zone
        };
        let written = self
            .db
            .put_zone(&org(), &zone, None, &Preconditions::default(), &ctx(false))
            .unwrap();
        assert!(matches!(written, ZoneWrite::Written(_)));
    }

    /// A site of alice without content.
    fn draft(&self, name: &str, visibility: Visibility) -> i64 {
        let made = self
            .db
            .create_site(
                &NewSite {
                    zone: &org(),
                    name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                    visibility,
                    app_host: "app.example.com",
                },
                &SiteHost::from(self.alice),
                &ctx(false),
            )
            .unwrap();
        let SiteCreation::Created { site, .. } = made else {
            panic!("the site was refused");
        };
        site.id
    }

    fn published(&self, name: &str, visibility: Visibility) -> i64 {
        let id = self.draft(name, visibility);
        crate::tests::publish(&self.db, &org(), &Subdomain::parse(name).unwrap(), NOW);
        id
    }

    fn set(&self, id: i64, byte: u8) -> Site {
        let mine = Whose::Account(self.alice.user_id());
        let step = self
            .db
            .set_site_password(id, &password(byte), mine, &ctx(false));
        done(step, Change::Updated)
    }

    fn remove(&self, id: i64) -> SiteStep {
        self.db
            .remove_site_password(id, Some(&self.alice), &ctx(false))
            .unwrap()
    }

    fn site(&self, id: i64) -> Site {
        self.db.site_by_id(id, Whose::Everybody).unwrap().unwrap()
    }

    /// The files of the routes, and what `edge` is told: host, public, which password.
    fn serving(&self) -> (Vec<String>, Vec<(String, bool, SitePassword)>) {
        let mut serving = self.db.serving().unwrap();
        let guarded = serving.guarded.into_iter();
        (
            serving
                .routes
                .remove("example.org")
                .into_iter()
                .flatten()
                .collect(),
            guarded
                .map(|site| (site.host, site.public, site.password.unwrap()))
                .collect(),
        )
    }

    /// The last rows of the audit log, as one text.
    fn audit(&self, skip: usize) -> Vec<(String, String, String)> {
        let rows = self.db.audit_log().unwrap().into_iter().skip(skip);
        rows.map(|row| {
            assert_eq!((row.before, row.after), (None, None));
            (row.action, row.kind, row.key)
        })
        .collect()
    }
}

fn done(step: Result<SiteStep, DbError>, expected: Change) -> Site {
    // The outcome is not printed: it has a site, and a site has the version of its password.
    let SiteStep::Done(change, site) = step.unwrap() else {
        panic!("refused");
    };
    assert_eq!(change, expected);
    *site
}

/// How many counted writes and answers `work` made ([`crate::Served`]).
fn told(work: impl FnOnce()) -> (u64, u64) {
    let before = served();
    work();
    let now = served();
    (
        now.writes.abs_diff(before.writes),
        now.answers.abs_diff(before.answers),
    )
}

#[test]
fn a_password_decides_what_is_served_and_how() {
    let scene = Scene::new();
    let garden = scene.published("garden", Visibility::Public);
    let diary = scene.published("diary", Visibility::Internal);
    let _open = scene.published("open", Visibility::Public);
    assert_eq!(scene.serving().1, []);
    let skip = scene.db.audit_log().unwrap().len();
    let before = scene.site(garden);
    let later = WriteContext {
        now: NOW + 5,
        ..ctx(false)
    };
    let mine = Whose::Account(scene.alice.user_id());
    let after = done(
        scene
            .db
            .set_site_password(garden, &password(1), mine, &later),
        Change::Updated,
    );
    assert_eq!(after, scene.site(garden));
    assert_eq!(after.password, Some(password(1).version));
    assert_eq!(after.updated_at, NOW + 5);
    assert_ne!(after.etag(), before.etag());
    let _site = scene.set(diary, 2);
    assert_eq!(
        scene.serving(),
        (
            vec![
                "diary.internal-account-protected".to_owned(),
                "garden.public-account-protected".to_owned(),
                "open.public-account".to_owned(),
            ],
            vec![
                ("diary.example.org".to_owned(), false, password(2)),
                ("garden.example.org".to_owned(), true, password(1)),
            ]
        )
    );
    let row = |action: &str, id: i64| (action.to_owned(), "site".to_owned(), id.to_string());
    assert_eq!(
        scene.audit(skip),
        [
            row("site.password_set", garden),
            row("site.password_set", diary)
        ]
    );
    // Without it the site is open again, and nothing of the password is left.
    let open = done(Ok(scene.remove(garden)), Change::Updated);
    assert_eq!(open, scene.site(garden));
    assert_eq!(open.password, None);
    assert!(
        scene
            .serving()
            .0
            .contains(&"garden.public-account".to_owned())
    );
    assert_eq!(scene.serving().1.len(), 1);
    assert_eq!(
        scene.audit(skip + 2),
        [row("site.password_removed", garden)]
    );
    let left: i64 = scene
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM sites WHERE id = ?1 AND (password_hash IS NOT NULL OR password_version IS NOT NULL)",
            [garden],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
    // There was none to remove: nothing is written.
    assert!(matches!(
        scene.remove(garden),
        SiteStep::Done(Change::Unchanged, _)
    ));
    assert_eq!(scene.audit(skip).len(), 3);
}

/// The same password again is a new one: whoever was in has to give it again.
#[test]
fn every_new_password_has_another_tag() {
    let scene = Scene::new();
    let garden = scene.published("garden", Visibility::Internal);
    let first = scene.set(garden, 1).etag();
    let second = scene.set(garden, 2).etag();
    assert_ne!(first, second);
    assert_eq!(scene.serving().1[0].2, password(2));
}

/// Whatever takes a site offline takes its password out of what `edge` is told.
#[test]
fn only_a_served_site_is_told_to_edge() {
    let scene = Scene::new();
    let told = || {
        let (routes, guarded) = scene.serving();
        assert_eq!(routes.len(), guarded.len());
        guarded.len()
    };
    let garden = scene.draft("garden", Visibility::Public);
    let _site = scene.set(garden, 1);
    assert_eq!(told(), 0, "a draft");
    // The first publish of a site with a password: it is protected from the first moment on.
    crate::tests::publish(&scene.db, &org(), &Subdomain::parse("garden").unwrap(), NOW);
    assert_eq!(scene.serving().0, ["garden.public-account-protected"]);
    assert_eq!(told(), 1);

    let _off = scene
        .db
        .take_site_down(garden, Whose::Everybody, &ctx(false))
        .unwrap();
    assert_eq!(told(), 0, "taken offline");
    let _on = scene
        .db
        .put_site_up(garden, &scene.alice, &ctx(false))
        .unwrap();
    assert_eq!(told(), 1);

    scene.zone(Zone {
        enabled: false,
        ..Zone::default()
    });
    assert_eq!(told(), 0, "the zone is off");
    scene.zone(Zone::default());
    assert_eq!(told(), 1);

    let alice = |state| {
        let _written = scene
            .db
            .put_person(
                &Login::parse("alice").unwrap(),
                AdminAccountSpec {
                    role: Role::User,
                    state,
                },
                None,
                &Preconditions::default(),
                &ctx(false),
            )
            .unwrap();
    };
    alice(AccountState::Disabled);
    assert_eq!(told(), 0, "the account is disabled");
    alice(AccountState::Active);
    assert_eq!(told(), 1);

    let _gone = scene
        .db
        .delete_site(garden, Whose::Everybody, &ctx(false))
        .unwrap();
    assert_eq!(told(), 0, "deleted");
    let shed = scene.published("shed", Visibility::Internal);
    let _site = scene.set(shed, 3);
    assert_eq!(told(), 1);
    let deleted = scene
        .db
        .delete_own_account(
            scene.alice.user_id(),
            &Preconditions::default(),
            SiteFiles::Go,
            &ctx(false),
        )
        .unwrap();
    assert!(matches!(deleted, PersonDeletion::Deleted(_)));
    assert_eq!(told(), 0, "the account is deleted");
}

#[test]
fn nobody_changes_the_password_of_somebody_else() {
    let scene = Scene::new();
    let garden = scene.published("garden", Visibility::Internal);
    let _site = scene.set(garden, 1);
    let theirs = Whose::Account(scene.bob.user_id());
    let set = |id, whose, preconditions: Option<&Preconditions>| {
        let target = SiteTarget { id, preconditions };
        scene
            .db
            .set_site_password(target, &password(2), whose, &ctx(false))
            .unwrap()
    };
    let remove = |id, owner: Option<&SiteOwner<'_>>, preconditions: Option<&Preconditions>| {
        let target = SiteTarget { id, preconditions };
        scene
            .db
            .remove_site_password(target, owner, &ctx(false))
            .unwrap()
    };
    assert_eq!(set(garden, theirs, None), SiteStep::NotFound);
    assert_eq!(set(99, Whose::Everybody, None), SiteStep::NotFound);
    assert_eq!(remove(garden, Some(&scene.bob), None), SiteStep::NotFound);
    assert_eq!(remove(99, None, None), SiteStep::NotFound);
    let old = Preconditions {
        if_match: Some(Condition::parse("\"old\"").unwrap()),
        if_none_match: None,
    };
    let failed = SiteStep::PreconditionFailed;
    assert_eq!(set(garden, Whose::Everybody, Some(&old)), failed);
    assert_eq!(remove(garden, Some(&scene.alice), Some(&old)), failed);
    assert_eq!(scene.site(garden).password, Some(password(1).version));
    // The operator may.
    let set = set(garden, Whose::Everybody, None);
    assert!(matches!(set, SiteStep::Done(Change::Updated, _)));
    let removed = remove(garden, None, None);
    assert!(matches!(removed, SiteStep::Done(Change::Updated, _)));
    assert_eq!(scene.site(garden).password, None);
}

/// To close a site further, owning it is enough. To open it, its owner has to be allowed to host there.
#[test]
fn a_password_is_removed_only_where_the_site_may_be_open() {
    let scene = Scene::new();
    let garden = scene.published("garden", Visibility::Internal);
    scene.zone(Zone {
        enabled: false,
        ..Zone::default()
    });
    let _site = scene.set(garden, 1);
    assert_eq!(
        scene.remove(garden),
        SiteStep::Denied(HostingDenial::ZoneDisabled)
    );
    assert_eq!(scene.site(garden).password, Some(password(1).version));
    // The operator decides alone.
    let removed = scene
        .db
        .remove_site_password(garden, None, &ctx(false))
        .unwrap();
    assert!(matches!(removed, SiteStep::Done(Change::Updated, _)));
}

/// What `app` waits for before it answers (ADR 0050): every answer about a password promises something, a dry run nothing.
#[test]
fn every_answer_about_a_password_waits_for_what_is_served() {
    let scene = Scene::new();
    let garden = scene.published("garden", Visibility::Internal);
    let mine = Whose::Account(scene.alice.user_id());
    let set = |id, dry_run| {
        let _step = scene
            .db
            .set_site_password(id, &password(1), mine, &ctx(dry_run))
            .unwrap();
    };
    let remove = |id, dry_run| {
        let _step = scene
            .db
            .remove_site_password(id, Some(&scene.alice), &ctx(dry_run))
            .unwrap();
    };
    assert_eq!(told(|| set(garden, true)), (0, 0));
    assert_eq!(scene.site(garden).password, None);
    assert_eq!(told(|| set(garden, false)), (1, 1));
    assert_eq!(told(|| set(99, false)), (0, 1));
    assert_eq!(told(|| remove(garden, true)), (0, 0));
    assert!(scene.site(garden).password.is_some());
    assert_eq!(told(|| remove(garden, false)), (1, 1));
    assert_eq!(told(|| remove(garden, false)), (0, 1));
    assert_eq!(told(|| remove(99, false)), (0, 1));
    let replace = |dry_run| scene.db.replace_pass_keys(&ctx(dry_run)).unwrap();
    assert_eq!(told(|| replace(true)), (0, 0));
    assert_eq!(told(|| replace(false)), (1, 1));
}

#[test]
fn the_marks_move_only_from_what_was_seen() {
    let scene = Scene::new();
    let db = &scene.db;
    let marks = |last: Option<u8>, next: Option<u8>| EdgeMarks {
        last: last.map(|byte| [byte; EDGE_MARK_BYTES]),
        next: next.map(|byte| [byte; EDGE_MARK_BYTES]),
    };
    assert_eq!(db.edge_marks().unwrap(), EdgeMarks::default());
    let steps = [
        marks(None, None),
        marks(None, Some(1)),
        marks(Some(1), None),
        marks(Some(1), Some(2)),
    ];
    for pair in steps.windows(2) {
        assert!(db.move_edge_marks(&pair[0], &pair[1]).unwrap());
        assert_eq!(db.edge_marks().unwrap(), pair[1]);
        assert!(!db.move_edge_marks(&pair[0], &marks(None, None)).unwrap());
        assert_eq!(db.edge_marks().unwrap(), pair[1]);
    }
    let known = db.edge_marks().unwrap();
    assert!(known.know(&[1; EDGE_MARK_BYTES]) && known.know(&[2; EDGE_MARK_BYTES]));
    assert!(!known.know(&[3; EDGE_MARK_BYTES]));
    assert!(!EdgeMarks::default().know(&[0; EDGE_MARK_BYTES]));
    // Moving them says nothing about what is served.
    assert_eq!(
        told(|| assert!(db.move_edge_marks(&known, &known).unwrap())),
        (0, 0)
    );

    let skip = db.audit_log().unwrap().len();
    db.replace_pass_keys(&ctx(true)).unwrap();
    assert_eq!(db.edge_marks().unwrap(), known);
    db.replace_pass_keys(&ctx(false)).unwrap();
    assert_eq!(db.edge_marks().unwrap(), EdgeMarks::default());
    assert!(!db.move_edge_marks(&known, &marks(Some(2), None)).unwrap());
    let kind = PASS_KEYS_KIND.to_owned();
    assert_eq!(
        scene.audit(skip),
        [("pass_keys.replaced".to_owned(), kind.clone(), kind)]
    );
}

/// The columns say it too, whoever writes: a hash without a version would never let go of a visitor.
#[test]
fn the_table_refuses_half_a_password() {
    let scene = Scene::new();
    let garden = scene.draft("garden", Visibility::Internal);
    let conn = scene.db.lock().unwrap();
    for (hash, version) in [
        (Some("hash"), None),
        (None, Some(vec![1_u8; 16])),
        (Some("hash"), Some(vec![1; 15])),
        (Some("hash"), Some(vec![1; 17])),
    ] {
        let set = conn.execute(
            "UPDATE sites SET password_hash = ?1, password_version = ?2 WHERE id = ?3",
            params![hash, version, garden],
        );
        assert!(set.is_err(), "{hash:?} {version:?}");
    }
    assert!(
        conn.execute("INSERT INTO edge_file (id) VALUES (2)", [])
            .is_err()
    );
    assert!(
        conn.execute("UPDATE edge_file SET next = x'01'", [])
            .is_err()
    );
}

#[test]
fn a_hash_is_not_printed() {
    let guarded = GuardedSite {
        host: "a.example.org".to_owned(),
        public: true,
        password: Some(password(1)),
        once: None,
    };
    let text = format!("{guarded:?}");
    assert!(
        text.contains("SitePassword") && !text.contains("hash 1"),
        "{text}"
    );
}
