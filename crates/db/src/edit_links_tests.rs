//! Tests of [`crate::edit_links`].

use stuffcloud_core::Subdomain;
use stuffcloud_core::etag::Condition;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::site_state::SiteState;
use stuffcloud_core::site_text::{PageForm, TextFileRecord, TextRecord};
use stuffcloud_core::token::Token;
use stuffcloud_core::zone::{Domain, Zone};

use super::*;
use crate::{
    Credential, CredentialKind, NewSite, NewText, Preconditions, SiteCreation, SiteHost, SiteName,
    SiteOwner, SiteUsage, TextStart, token_hash,
};

const NOW: i64 = 1_800_000_000_000;
const DAY: i64 = 86_400_000;
const USAGE: SiteUsage = SiteUsage {
    bytes: 30,
    files: 2,
    folders: 1,
};
const ANYTHING: Preconditions = Preconditions {
    if_match: None,
    if_none_match: None,
};

fn ctx(now: i64) -> WriteContext {
    WriteContext {
        now,
        actor: Some("user:1/session".to_owned()),
        dry_run: false,
    }
}

fn dry(now: i64) -> WriteContext {
    WriteContext {
        dry_run: true,
        ..ctx(now)
    }
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

fn draft(number: i64) -> String {
    format!("{number:032x}")
}

struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
    alice: i64,
    /// The site `garden` of `alice`, a text.
    garden: i64,
    /// Her site `meadow`, which has nothing yet.
    meadow: i64,
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("links.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let alice = db
            .create_user("alice", UserKind::Person, Role::User, None, 1)
            .unwrap()
            .id;
        let mut scene = Self {
            _dir: dir,
            db,
            alice,
            garden: 0,
            meadow: 0,
        };
        scene.zone(&Zone::default());
        scene.garden = scene.new_site("garden");
        scene.meadow = scene.new_site("meadow");
        let number = 1;
        assert!(matches!(
            scene.start(&scene.db, number, NOW).unwrap(),
            TextStart::Started(..)
        ));
        let owner = scene.owner();
        let _begun =
            done(
                scene
                    .db
                    .begin_text(scene.garden, &draft(number), None, &owner, &ctx(NOW)),
            );
        let _site = done(
            scene
                .db
                .finish_publish(scene.garden, &draft(number), &USAGE, &ctx(NOW)),
        );
        scene
    }

    const fn owner(&self) -> SiteOwner<'static> {
        SiteOwner::Session {
            user_id: self.alice,
        }
    }

    const fn whose(&self) -> Whose {
        Whose::Account(self.alice)
    }

    fn zone(&self, zone: &Zone) {
        let _written = self
            .db
            .put_zone(&org(), zone, None, &ANYTHING, &ctx(NOW))
            .unwrap();
    }

    fn new_site(&self, name: &str) -> i64 {
        let created = self.db.create_site(
            &NewSite {
                zone: &org(),
                name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                visibility: Visibility::Internal,
                app_host: "app.example.com",
            },
            &SiteHost::from(self.owner()),
            &ctx(NOW),
        );
        match created.unwrap() {
            SiteCreation::Created { site, .. } => site.id,
            other => panic!("{other:?}"),
        }
    }

    /// The first step of another text for the garden, by whoever `db` writes for.
    fn start(&self, db: &Database, number: i64, now: i64) -> Result<TextStart, DbError> {
        let record = TextRecord {
            title: "Tomatoes".to_owned(),
            files: vec![TextFileRecord {
                name: "notes.md".to_owned(),
                language: None,
            }],
            pictures: false,
            size: None,
            etag: format!("text-{number}"),
        };
        db.start_text(
            &NewText {
                site: self.garden,
                preconditions: &ANYTHING,
                draft: &draft(number),
                record: &record,
                page: PageForm {
                    renderer: 1,
                    pictures: false,
                },
                usage: USAGE,
                lifetime: None,
            },
            &self.owner(),
            &ctx(now),
        )
    }

    fn link(&self, byte: u8, now: i64) -> Site {
        done(
            self.db
                .set_edit_link(self.garden, &hash(byte), self.whose(), &ctx(now)),
        )
    }

    fn opens(&self, byte: u8, now: i64) -> bool {
        let found = self.db.find_edit_link(&hash(byte), now).unwrap();
        if let Some(open) = found {
            assert_eq!(
                (open.site, open.owner_id),
                (self.garden, Some(self.alice)),
                "another site"
            );
        }
        found.is_some()
    }

    fn acting(&self, byte: u8, now: i64) -> Database {
        let link = ActingLink {
            site: self.garden,
            token_hash: hash(byte),
        };
        self.db.acting_as(Credential::EditLink(link), now)
    }

    fn site(&self, id: i64) -> Site {
        self.db.site_by_id(id, Whose::Everybody).unwrap().unwrap()
    }

    fn sql(&self, sql: &str) {
        self.db.lock().unwrap().execute_batch(sql).unwrap();
    }

    fn actions(&self) -> Vec<(String, String, Option<String>)> {
        self.db
            .audit_log()
            .unwrap()
            .into_iter()
            .filter(|entry| entry.action.starts_with("site.edit_link"))
            .map(|entry| (entry.action, entry.key, entry.actor))
            .collect()
    }
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

#[track_caller]
fn done(step: Result<SiteStep, DbError>) -> Site {
    match step.unwrap() {
        SiteStep::Done(_change, site) => *site,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_link_is_made_replaced_and_withdrawn() {
    let scene = Scene::new();
    let before = scene.site(scene.garden);
    assert_eq!(before.edit_link_at, None);
    assert!(!scene.opens(1, NOW));

    // A dry run says how it would be, and leaves nothing.
    let shown = scene
        .db
        .set_edit_link(scene.garden, &hash(1), scene.whose(), &dry(NOW + 1));
    assert_eq!(done(shown).edit_link_at, Some(NOW + 1));
    assert_eq!(scene.site(scene.garden), before);
    assert!(!scene.opens(1, NOW + 1));

    let site = scene.link(1, NOW + 1);
    assert_eq!(site, scene.site(scene.garden));
    assert_eq!(site.edit_link_at, Some(NOW + 1));
    assert_ne!(site.etag(), before.etag());
    assert!(scene.opens(1, NOW + 1));

    // Another one ends the first.
    let site = scene.link(2, NOW + 2);
    assert_eq!(site.edit_link_at, Some(NOW + 2));
    assert!(!scene.opens(1, NOW + 2));
    assert!(scene.opens(2, NOW + 2));

    let kept = scene
        .db
        .remove_edit_link(scene.garden, scene.whose(), &dry(NOW + 3));
    assert_eq!(done(kept).edit_link_at, None);
    assert!(scene.opens(2, NOW + 3));
    let site = done(
        scene
            .db
            .remove_edit_link(scene.garden, scene.whose(), &ctx(NOW + 3)),
    );
    assert_eq!(site, scene.site(scene.garden));
    assert_eq!((site.edit_link_at, site.updated_at), (None, NOW + 3));
    assert!(!scene.opens(2, NOW + 3));

    // There is none any more, so nothing happens.
    let again = scene
        .db
        .remove_edit_link(scene.garden, scene.whose(), &ctx(NOW + 4))
        .unwrap();
    assert_eq!(again, SiteStep::Done(Change::Unchanged, Box::new(site)));
    let key = scene.garden.to_string();
    let row = |action: &str| {
        (
            action.to_owned(),
            key.clone(),
            Some("user:1/session".to_owned()),
        )
    };
    assert_eq!(
        scene.actions(),
        [
            row("site.edit_link_set"),
            row("site.edit_link_set"),
            row("site.edit_link_removed"),
        ]
    );
}

#[test]
fn only_a_text_of_ones_own_gets_a_link() {
    let scene = Scene::new();
    let set = |site: i64, whose, preconditions: Option<&Preconditions>| {
        let target = SiteTarget {
            id: site,
            preconditions,
        };
        scene
            .db
            .set_edit_link(target, &hash(1), whose, &ctx(NOW))
            .unwrap()
    };
    assert_eq!(
        set(scene.meadow, scene.whose(), None),
        SiteStep::Refused(Refusal::NoText)
    );
    let stranger = Whose::Account(scene.alice + 1);
    assert_eq!(set(scene.garden, stranger, None), SiteStep::NotFound);
    let other = Preconditions {
        if_match: Some(Condition::parse("\"another\"").unwrap()),
        if_none_match: None,
    };
    assert_eq!(
        set(scene.garden, scene.whose(), Some(&other)),
        SiteStep::PreconditionFailed
    );
    let _site = scene.link(1, NOW);
    let remove = |whose, preconditions| {
        let target = SiteTarget {
            id: scene.garden,
            preconditions,
        };
        scene.db.remove_edit_link(target, whose, &ctx(NOW)).unwrap()
    };
    assert_eq!(remove(stranger, None), SiteStep::NotFound);
    assert_eq!(
        remove(scene.whose(), Some(&other)),
        SiteStep::PreconditionFailed
    );
    assert!(scene.opens(1, NOW));
}

/// It opens what the web server serves and nothing else, and works again when the text is back.
#[test]
fn a_link_opens_only_a_text_that_is_served() {
    let scene = Scene::new();
    let _site = scene.link(1, NOW);
    let site = format!("WHERE id = {}", scene.garden);
    let alice = scene.alice;
    for (change, back) in [
        (
            format!("UPDATE sites SET state = 'unpublished' {site}"),
            format!("UPDATE sites SET state = 'published' {site}"),
        ),
        (
            format!("UPDATE sites SET state = 'expired', grace_from = 1 {site}"),
            format!("UPDATE sites SET state = 'published', grace_from = NULL {site}"),
        ),
        (
            "UPDATE zones SET enabled = 0".to_owned(),
            "UPDATE zones SET enabled = 1".to_owned(),
        ),
        (
            format!("UPDATE users SET disabled_at = 1 WHERE id = {alice}"),
            format!("UPDATE users SET disabled_at = NULL WHERE id = {alice}"),
        ),
        (
            format!(
                "UPDATE zones SET public_sites = 0; UPDATE sites SET visibility = 'public' {site}"
            ),
            "UPDATE zones SET public_sites = 1".to_owned(),
        ),
    ] {
        scene.sql(&change);
        assert!(!scene.opens(1, NOW), "{change}");
        assert_ended(&scene, 1, NOW);
        scene.sql(&back);
        assert!(scene.opens(1, NOW), "{back}");
        assert!(scene.acting(1, NOW).check_caller().is_ok(), "{back}");
    }
    // Its end counts from the moment on, whatever the state says still.
    let end = scene.site(scene.garden).expires_at.unwrap();
    assert_eq!(end, NOW + 30 * DAY);
    assert!(scene.opens(1, end - 1));
    assert!(!scene.opens(1, end));
    assert_eq!(scene.site(scene.garden).state, SiteState::Published);
    scene.sql("UPDATE sites SET expires_at = NULL");
    assert!(scene.opens(1, end));
}

#[track_caller]
fn assert_ended(scene: &Scene, byte: u8, now: i64) {
    let acting = scene.acting(byte, now);
    let ended = |error: DbError| {
        assert!(
            matches!(error, DbError::CredentialEnded(CredentialKind::EditLink)),
            "{error:?}"
        );
    };
    ended(acting.check_caller().unwrap_err());
    ended(scene.start(&acting, 7, now).unwrap_err());
    assert_eq!(scene.site(scene.garden).version, None);
}

/// A request that came with the link while it held writes nothing afterwards, not even its second step.
#[test]
fn every_write_looks_at_the_link_again() {
    let scene = Scene::new();
    let _site = scene.link(1, NOW);
    let acting = scene.acting(1, NOW);
    assert!(acting.check_caller().is_ok());
    assert!(matches!(
        scene.start(&acting, 2, NOW).unwrap(),
        TextStart::Started(..)
    ));
    let _site = scene.link(2, NOW + 1);
    let step = acting.begin_text(scene.garden, &draft(2), None, &scene.owner(), &ctx(NOW + 1));
    assert!(matches!(
        step.unwrap_err(),
        DbError::CredentialEnded(CredentialKind::EditLink)
    ));
    let version = scene.site(scene.garden).version.unwrap();
    assert!(matches!(
        version.stage,
        stuffcloud_core::site_state::Version::Draft
    ));
    assert!(!acting.lost_permissions());

    // One for another site is none for this one, whatever its secret is.
    let mixed = Credential::EditLink(ActingLink {
        site: scene.meadow,
        token_hash: hash(2),
    });
    assert!(scene.db.acting_as(mixed, NOW + 1).check_caller().is_err());
}

#[test]
fn a_link_stands_for_nobody() {
    let scene = Scene::new();
    let _site = scene.link(1, NOW);
    let acting = scene.acting(1, NOW);
    let alice = scene.db.user(scene.alice).unwrap().unwrap();
    let conn = scene.db.lock().unwrap();
    assert_eq!(acting.person_acting(&conn).unwrap(), None);
    assert_eq!(acting.person_to_tell(&conn, &alice).unwrap(), None);
    drop(conn);
    assert_eq!(edit_link_actor(12), "site:12/edit-link");
}

#[test]
fn a_link_goes_with_its_site() {
    let scene = Scene::new();
    let _site = scene.link(1, NOW);
    let deleted = scene.db.delete_site(scene.garden, scene.whose(), &ctx(NOW));
    assert!(matches!(deleted.unwrap(), SiteStep::Done(..)));
    assert!(!scene.opens(1, NOW));
    let rows: i64 = scene
        .db
        .lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM site_edit_links", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}
