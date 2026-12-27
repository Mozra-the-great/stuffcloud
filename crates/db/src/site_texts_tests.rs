//! Tests of [`crate::site_texts`].

use stuffcloud_core::Subdomain;
use stuffcloud_core::etag::Condition;
use stuffcloud_core::hosting::{HostingDenial, Visibility};
use stuffcloud_core::lifetime::{LifetimeError, Preset};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::site_state::Version;
use stuffcloud_core::site_text::TextFileRecord;
use stuffcloud_core::zone::{Domain, Zone};

use super::*;
use crate::sites::{NewSite, SiteCreation, SiteHost, SiteName};
use crate::{UploadRequest, UploadRoom};

pub(crate) const NOW: i64 = 1_800_000_000_000;
pub(crate) const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// The default lifetime and grace, written out a second time.
pub(crate) const LIFETIME: i64 = 30 * DAY;
const GRACE: i64 = 7 * DAY;
pub(crate) const USAGE: SiteUsage = SiteUsage {
    bytes: 3000,
    files: 3,
    folders: 1,
};
/// The page of the first renderer, and that of the next one.
pub(crate) const PLAIN: PageForm = PageForm {
    renderer: 1,
    pictures: false,
};
pub(crate) const NEWER: PageForm = PageForm {
    renderer: 2,
    pictures: false,
};
pub(crate) const ANYTHING: Preconditions = Preconditions {
    if_match: None,
    if_none_match: None,
};

pub(crate) fn ctx(now: i64) -> WriteContext {
    WriteContext {
        now,
        actor: Some("user:1/session".to_owned()),
        dry_run: false,
    }
}

pub(crate) fn dry(now: i64) -> WriteContext {
    WriteContext {
        dry_run: true,
        ..ctx(now)
    }
}

pub(crate) fn draft(number: i64) -> String {
    format!("{number:032x}")
}

pub(crate) fn record(etag: &str) -> TextRecord {
    TextRecord {
        title: format!("The title of {etag}"),
        files: vec![TextFileRecord {
            name: "notes.md".to_owned(),
            language: None,
        }],
        pictures: false,
        size: None,
        once: None,
        etag: etag.to_owned(),
    }
}

pub(crate) struct Scene {
    dir: tempfile::TempDir,
    pub(crate) db: Database,
    pub(crate) alice: SiteOwner<'static>,
    pub(crate) bob: SiteOwner<'static>,
}

impl Scene {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("texts.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let user = |login: &str| SiteOwner::Session {
            user_id: db
                .create_user(login, UserKind::Person, Role::User, None, 1)
                .unwrap()
                .id,
        };
        let (alice, bob) = (user("alice"), user("bob"));
        let scene = Self {
            dir,
            db,
            alice,
            bob,
        };
        scene.zone(true);
        scene
    }

    /// Where the file of the database is.
    pub(crate) fn directory(&self) -> &std::path::Path {
        self.dir.path()
    }

    pub(crate) fn zone(&self, enabled: bool) {
        let zone = Zone {
            enabled,
            ..Zone::default()
        };
        let _written = self
            .db
            .put_zone(&org(), &zone, None, &ANYTHING, &ctx(NOW))
            .unwrap();
    }

    pub(crate) fn quotas(&self, storage_megabytes: u32) {
        let _rows = self
            .db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO account_limits (user_id, storage_megabytes, updated_at) VALUES (?1, ?2, 1)",
                params![self.alice.user_id(), storage_megabytes],
            )
            .unwrap();
    }

    pub(crate) fn sql(&self, sql: &str) {
        self.db.lock().unwrap().execute_batch(sql).unwrap();
    }

    pub(crate) fn new_site(&self, name: &str) -> i64 {
        let created = self.db.create_site(
            &NewSite {
                zone: &org(),
                name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                visibility: Visibility::Internal,
                app_host: "app.example.com",
            },
            &SiteHost::from(self.alice),
            &ctx(NOW),
        );
        match created.unwrap() {
            SiteCreation::Created { site, .. } => site.id,
            other => panic!("{other:?}"),
        }
    }

    pub(crate) fn start(
        &self,
        site: i64,
        (number, etag): (i64, &str),
        lifetime: Option<Lifetime>,
        ctx: &WriteContext,
    ) -> TextStart {
        self.start_if(site, (number, etag), lifetime, &ANYTHING, ctx)
    }

    fn start_if(
        &self,
        site: i64,
        (number, etag): (i64, &str),
        lifetime: Option<Lifetime>,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> TextStart {
        let new = NewText {
            site,
            preconditions,
            draft: &draft(number),
            record: &record(etag),
            page: PLAIN,
            usage: USAGE,
            lifetime,
            replaces_files: false,
        };
        self.db.start_text(&new, &self.alice, ctx).unwrap()
    }

    pub(crate) fn begin(
        &self,
        site: i64,
        number: i64,
        lifetime: Option<Lifetime>,
        now: i64,
    ) -> SiteStep {
        self.db
            .begin_text(site, &draft(number), lifetime, &self.alice, &ctx(now))
            .unwrap()
    }

    pub(crate) fn finish(&self, site: i64, number: i64, now: i64) -> Site {
        let nobody = WriteContext {
            actor: None,
            ..ctx(now)
        };
        done(
            self.db
                .finish_publish(site, &draft(number), &USAGE, &nobody),
        )
    }

    /// The whole of a text that nobody disturbs.
    pub(crate) fn text(&self, site: i64, (number, etag): (i64, &str), now: i64) -> Site {
        let started = self.start(site, (number, etag), None, &ctx(now));
        assert!(matches!(started, TextStart::Started(..)), "{started:?}");
        let _begun = done(Ok(self.begin(site, number, None, now)));
        self.finish(site, number, now)
    }

    pub(crate) fn site(&self, id: i64) -> Site {
        self.db.site_by_id(id, Whose::Everybody).unwrap().unwrap()
    }

    /// The actions of the audit log with their actors, the newest last.
    pub(crate) fn audit(&self) -> Vec<(String, Option<String>)> {
        self.db
            .audit_log()
            .unwrap()
            .into_iter()
            .filter(|entry| entry.kind == "site")
            .map(|entry| (entry.action, entry.actor))
            .collect()
    }

    pub(crate) fn to_rewrite(&self, renderer: u32, tried_since: i64) -> Vec<i64> {
        let many = NonZeroU32::new(9).unwrap();
        let batch = self
            .db
            .texts_to_rewrite(renderer, tried_since, 0, many)
            .unwrap();
        assert_eq!(batch.unreadable, Vec::<i64>::new());
        batch.sites.iter().map(|site| site.id).collect()
    }

    /// A pass of renderer 2 notes a try.
    fn noted(&self, site: i64, etag: &str, failed_at: Option<i64>) -> bool {
        self.db
            .note_rewrite(site, (&record(etag), NEWER), failed_at)
            .unwrap()
    }

    fn rewrite(&self, site: i64, number: i64, etag: &str, now: i64) -> SiteStep {
        self.db
            .start_rewrite(site, &draft(number), (&record(etag), NEWER), &USAGE, now)
            .unwrap()
    }
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

#[track_caller]
pub(crate) fn done(step: Result<SiteStep, DbError>) -> Site {
    match step.unwrap() {
        SiteStep::Done(_change, site) => *site,
        other => panic!("{other:?}"),
    }
}

fn etag_of(site: &Site) -> Option<&str> {
    site.text.as_ref().map(|text| text.record.etag.as_str())
}

pub(crate) const fn stopped(refusal: Refusal) -> TextStart {
    TextStart::Stopped(SiteStep::Refused(refusal))
}

#[test]
fn a_text_comes_with_its_version_and_not_before() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let before = scene.site(id);

    // A dry run shows the end of it and leaves nothing.
    let TextStart::Started(change, shown) = scene.start(id, (1, "one"), None, &dry(NOW)) else {
        panic!("refused");
    };
    assert_eq!(change, Change::Created);
    assert_eq!(etag_of(&shown), Some("one"));
    assert_eq!(
        (shown.state, shown.expires_at, shown.usage, &shown.version),
        (SiteState::Published, Some(NOW + LIFETIME), USAGE, &None)
    );
    let rows = scene.audit().len();
    assert_eq!(scene.site(id), before);

    let TextStart::Started(change, started) = scene.start(id, (1, "one"), None, &ctx(NOW)) else {
        panic!("refused");
    };
    assert_eq!((change, etag_of(&started)), (Change::Created, None));
    let version = started.version.clone().unwrap();
    assert_eq!(
        (version.draft.as_str(), version.stage),
        (draft(1).as_str(), Version::Draft)
    );
    // All of it counts from the start.
    assert_eq!(version.usage, USAGE);
    let text = version.text.clone().unwrap();
    assert_eq!(
        (&text.record, text.page, text.rewrite),
        (&record("one"), PLAIN, false)
    );
    assert!(!version.is_rewrite());
    let used = scene.db.hosting_usage(scene.alice.user_id()).unwrap();
    assert_eq!(used.usage, USAGE);

    let begun = done(Ok(scene.begin(id, 1, None, NOW)));
    assert_eq!((begun.state, etag_of(&begun)), (SiteState::Draft, None));
    let site = scene.finish(id, 1, NOW + 1);
    let saved = scene.site(id).text.unwrap();
    assert_eq!((saved.record, saved.page), (record("one"), PLAIN));
    assert_eq!(saved.rewrite_failed_at, None);
    assert_eq!((site.state, site.version), (SiteState::Published, None));
    assert_eq!(site.expires_at, Some(NOW + LIFETIME));
    // One row, with whoever sent it.
    assert_eq!(
        scene.audit()[rows..],
        [(
            "site.published".to_owned(),
            Some("user:1/session".to_owned())
        )]
    );
}

#[test]
fn the_same_text_again_changes_nothing() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let site = scene.site(id);
    for ctx in [ctx(NOW + 1), dry(NOW + 1)] {
        let again = scene.start(id, (2, "one"), None, &ctx);
        assert_eq!(again, TextStart::Unchanged(Box::new(site.clone())));
    }
    assert_eq!(scene.site(id), site);
    // Unless the end is another one.
    let hour = Some(Lifetime::Preset(Preset::Hour));
    let TextStart::Started(change, shown) = scene.start(id, (2, "one"), hour, &dry(NOW + 1)) else {
        panic!("refused");
    };
    assert_eq!(
        (change, shown.expires_at),
        (Change::Updated, Some(NOW + 1 + HOUR))
    );

    let TextStart::Started(change, _site) = scene.start(id, (2, "two"), None, &ctx(NOW + 2)) else {
        panic!("refused");
    };
    assert_eq!(change, Change::Updated);
    // The old one is there until the publish is done.
    assert_eq!(etag_of(&scene.site(id)), Some("one"));
    let _begun = done(Ok(scene.begin(id, 2, None, NOW + 2)));
    let _site = scene.finish(id, 2, NOW + 3);
    let site = scene.site(id);
    assert_eq!(etag_of(&site), Some("two"));
    assert_eq!(site.expires_at, Some(NOW + LIFETIME), "the end stays");
}

#[test]
fn a_text_that_is_over_is_back_with_the_same_text() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let over = NOW + LIFETIME;
    let _settled = scene
        .db
        .settle_sites(over, NonZeroU32::new(9).unwrap())
        .unwrap();
    assert_eq!(scene.site(id).state, SiteState::Expired);
    let site = scene.text(id, (2, "one"), over + 1);
    assert_eq!(
        (site.state, site.expires_at),
        (SiteState::Published, Some(over + 1 + LIFETIME))
    );
}

#[test]
fn the_entity_tag_is_that_of_the_text() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let matches = |tag: &str| Preconditions {
        if_match: Some(Condition::parse(tag).unwrap()),
        if_none_match: None,
    };
    let create_only = Preconditions {
        if_match: None,
        if_none_match: Some(Condition::parse("*").unwrap()),
    };
    let tried = |preconditions: &Preconditions| {
        let start = scene.start_if(id, (9, "two"), None, preconditions, &dry(NOW));
        match start {
            TextStart::Started(..) => true,
            TextStart::Stopped(SiteStep::PreconditionFailed) => false,
            other => panic!("{other:?}"),
        }
    };
    assert!(tried(&create_only));
    assert!(!tried(&matches("*")));
    let _site = scene.text(id, (1, "one"), NOW);
    let of_the_site = format!("\"{}\"", scene.site(id).etag());
    assert!(!tried(&create_only));
    assert!(tried(&matches("*")) && tried(&matches("\"one\"")));
    assert!(!tried(&matches("\"two\"")) && !tried(&matches(&of_the_site)));
}

#[test]
fn a_site_is_a_text_or_has_files() {
    let scene = Scene::new();
    let db = &scene.db;
    let week = Some(Lifetime::Preset(Preset::Week));
    // One with files stays one, whether they are online or on their way.
    let files = scene.new_site("files");
    let _site = done(db.start_version(files, &draft(1), &scene.alice, &ctx(NOW)));
    let start = |id| scene.start(id, (2, "one"), None, &ctx(NOW));
    assert_eq!(start(files), stopped(Refusal::VersionExists));
    // And a version with files is not published as a text.
    assert_eq!(
        scene.begin(files, 1, week, NOW),
        SiteStep::Refused(Refusal::NoVersion)
    );
    let _site = done(db.begin_publish(files, &draft(1), week, &scene.alice, &ctx(NOW)));
    let site = scene.finish(files, 1, NOW);
    assert_eq!(site.text, None);
    assert_eq!(start(files), stopped(Refusal::Files));

    // Nobody sends files into a text, or publishes it in another way.
    let text = scene.new_site("text");
    let started = scene.start(text, (3, "one"), None, &ctx(NOW));
    assert!(matches!(started, TextStart::Started(..)));
    let room = UploadRequest {
        site: text,
        draft: &draft(3),
        needs: USAGE,
        now: NOW,
        filling: false,
    };
    assert_eq!(
        db.reserve_upload(&room, &scene.alice).unwrap(),
        UploadRoom::Refused(Refusal::Text)
    );
    assert_eq!(
        db.begin_publish(text, &draft(3), week, &scene.alice, &ctx(NOW))
            .unwrap(),
        SiteStep::Refused(Refusal::Text)
    );
    let _site = done(Ok(scene.begin(text, 3, None, NOW)));
    let _site = scene.finish(text, 3, NOW);
    assert_eq!(
        db.start_version(text, &draft(4), &scene.alice, &ctx(NOW))
            .unwrap(),
        SiteStep::Refused(Refusal::Text)
    );
    for dry_run in [true, false] {
        let ctx = WriteContext {
            dry_run,
            ..ctx(NOW)
        };
        let archive = db.start_filling(text, &draft(4), &scene.alice, &ctx);
        assert_eq!(archive.unwrap(), SiteStep::Refused(Refusal::Text));
    }

    // One of the two comes first, and the other one does not get in.
    let filled = scene.new_site("filled");
    let _site = done(db.start_filling(filled, &draft(7), &scene.alice, &ctx(NOW)));
    let taken = stopped(Refusal::VersionExists);
    assert_eq!(scene.start(filled, (8, "one"), None, &ctx(NOW)), taken);
    let _site = done(db.fail_filling(filled, &draft(7), &ctx(NOW)));
    let started = scene.start(filled, (8, "one"), None, &ctx(NOW));
    assert!(matches!(started, TextStart::Started(..)));
    let archive = db.start_filling(filled, &draft(9), &scene.alice, &ctx(NOW));
    assert_eq!(archive.unwrap(), SiteStep::Refused(Refusal::VersionExists));

    // While nothing was published, the next version decides.
    let open = scene.new_site("open");
    let started = scene.start(open, (5, "one"), None, &ctx(NOW));
    assert!(matches!(started, TextStart::Started(..)));
    let _site = done(db.drop_version(open, &draft(5), Whose::Everybody, &ctx(NOW)));
    assert_eq!(scene.site(open).version, None);
    let _site = done(db.start_version(open, &draft(6), &scene.alice, &ctx(NOW)));
}

#[test]
fn a_text_needs_the_owner_the_zone_and_the_room() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let new = |etag| NewText {
        site: id,
        preconditions: &ANYTHING,
        draft: "",
        record: etag,
        page: PLAIN,
        usage: USAGE,
        lifetime: None,
        replaces_files: false,
    };
    let one = record("one");
    let by_bob = scene.db.start_text(&new(&one), &scene.bob, &ctx(NOW));
    assert_eq!(by_bob.unwrap(), TextStart::Stopped(SiteStep::NotFound));
    let missing = NewText {
        site: 99,
        ..new(&one)
    };
    let missing = scene.db.start_text(&missing, &scene.alice, &ctx(NOW));
    assert_eq!(missing.unwrap(), TextStart::Stopped(SiteStep::NotFound));

    let started = scene.start(id, (1, "one"), None, &ctx(NOW));
    assert!(matches!(started, TextStart::Started(..)));
    for (site, owner) in [(id, &scene.bob), (99, &scene.alice)] {
        let step = scene
            .db
            .begin_text(site, &draft(1), None, owner, &ctx(NOW))
            .unwrap();
        assert_eq!(step, SiteStep::NotFound);
    }
    assert_eq!(
        scene.begin(id, 2, None, NOW),
        SiteStep::Refused(Refusal::NoVersion)
    );
    // The zone is switched off while the files are written.
    scene.zone(false);
    let denied = SiteStep::Denied(HostingDenial::ZoneDisabled);
    assert_eq!(scene.begin(id, 1, None, NOW), denied);
    let other = scene.start(id, (2, "one"), None, &ctx(NOW));
    assert_eq!(other, TextStart::Stopped(denied));
    scene.zone(true);
    let past = Some(Lifetime::Until(NOW - 1));
    let late = SiteStep::Lifetime(LifetimeError::Passed);
    assert_eq!(scene.begin(id, 1, past, NOW), late);
    let _dropped = done(
        scene
            .db
            .drop_version(id, &draft(1), Whose::Everybody, &ctx(NOW)),
    );
    assert_eq!(
        scene.start(id, (2, "one"), past, &ctx(NOW)),
        TextStart::Stopped(late)
    );
    assert_eq!(scene.site(id).version, None);
}

#[test]
fn the_room_of_the_account_is_enough_or_not() {
    let scene = Scene::new();
    scene.quotas(1);
    let id = scene.new_site("garden");
    let most = 1_000_000;
    let start = |bytes| {
        let usage = SiteUsage { bytes, ..USAGE };
        let new = NewText {
            site: id,
            preconditions: &ANYTHING,
            draft: &draft(1),
            record: &record("one"),
            page: PLAIN,
            usage,
            lifetime: None,
            replaces_files: false,
        };
        scene.db.start_text(&new, &scene.alice, &dry(NOW)).unwrap()
    };
    let entries = SiteUsage { bytes: 0, ..USAGE }.storage();
    assert!(matches!(start(most - entries), TextStart::Started(..)));
    assert_eq!(
        start(most - entries + 1),
        TextStart::StorageFull { most, used: 0 }
    );
    // What is online counts until it is replaced.
    let _site = scene.text(id, (1, "one"), NOW);
    let new = NewText {
        site: id,
        preconditions: &ANYTHING,
        draft: &draft(2),
        record: &record("two"),
        page: PLAIN,
        usage: SiteUsage {
            bytes: most - entries,
            ..USAGE
        },
        lifetime: None,
        replaces_files: false,
    };
    assert_eq!(
        scene.db.start_text(&new, &scene.alice, &ctx(NOW)).unwrap(),
        TextStart::StorageFull {
            most,
            used: USAGE.storage()
        }
    );
}

#[test]
fn a_text_that_is_offline_stays_offline() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let _site = done(scene.db.take_site_down(id, Whose::Everybody, &ctx(NOW)));
    let site = scene.text(id, (2, "two"), NOW + 1);
    assert_eq!(site.state, SiteState::Unpublished);
    assert_eq!(etag_of(&scene.site(id)), Some("two"));
    assert_eq!(scene.audit().last().unwrap().0, "site.version_stored");
}

#[test]
fn pages_of_another_renderer_are_found() {
    let scene = Scene::new();
    let ids = ["one", "two", "down", "over", "busy"].map(|name| scene.new_site(name));
    for (number, id) in (1..).zip(ids) {
        let _site = scene.text(id, (number, "one"), NOW);
    }
    let _files = scene.new_site("files");
    let [one, two, down, over, busy] = ids;
    let _site = done(scene.db.take_site_down(down, Whose::Everybody, &ctx(NOW)));
    let soon = Lifetime::Preset(Preset::Hour);
    let _site = done(scene.db.set_lifetime(over, soon, &scene.alice, &ctx(NOW)));
    let _settled = scene
        .db
        .settle_sites(NOW + HOUR, NonZeroU32::new(9).unwrap())
        .unwrap();
    let started = scene.start(busy, (9, "two"), None, &ctx(NOW + HOUR));
    assert!(matches!(started, TextStart::Started(..)));

    assert_eq!(scene.to_rewrite(1, i64::MAX), [0; 0]);
    // An older app comes back to its own pages too.
    for renderer in [0, 2] {
        assert_eq!(scene.to_rewrite(renderer, NOW), [one, two, down]);
    }
    assert!(scene.noted(one, "one", Some(NOW + 5)));
    assert_eq!(
        scene.site(one).text.unwrap().rewrite_failed_at,
        Some(NOW + 5)
    );
    assert_eq!(scene.site(two).text.unwrap().rewrite_failed_at, None);
    assert_eq!(scene.to_rewrite(2, NOW + 4), [two, down]);
    assert_eq!(scene.to_rewrite(2, NOW + 5), [one, two, down]);
    let next = scene
        .db
        .texts_to_rewrite(2, NOW, one, NonZeroU32::MIN)
        .unwrap();
    assert_eq!(next.last(), Some(two));
    // Back with a new end, it is one of them again.
    let _site = done(
        scene
            .db
            .set_lifetime(over, soon, &scene.alice, &ctx(NOW + HOUR)),
    );
    assert_eq!(scene.to_rewrite(2, NOW), [two, down, over]);
}

/// The page follows what its owner wants and what the admin allows, in both directions.
#[test]
fn a_page_with_the_wrong_pictures_is_found() {
    let scene = Scene::new();
    let (id, plain) = (scene.new_site("garden"), scene.new_site("plain"));
    let _site = scene.text(plain, (1, "plain"), NOW);
    let wanted = TextRecord {
        pictures: true,
        ..record("one")
    };
    let pictured = PageForm {
        pictures: true,
        ..PLAIN
    };
    let new = NewText {
        site: id,
        preconditions: &ANYTHING,
        draft: &draft(2),
        record: &wanted,
        page: pictured,
        usage: USAGE,
        lifetime: None,
        replaces_files: false,
    };
    let started = scene.db.start_text(&new, &scene.alice, &ctx(NOW)).unwrap();
    assert!(matches!(started, TextStart::Started(..)));
    let _begun = done(Ok(scene.begin(id, 2, None, NOW)));
    let _site = scene.finish(id, 2, NOW);
    let shown = || {
        let text = scene.site(id).text.unwrap();
        (text.page, text.record.pictures, text.shows_pictures)
    };
    assert_eq!(shown(), (pictured, true, true));
    assert_eq!(scene.to_rewrite(1, NOW), [0; 0]);

    let allow = |allowed: bool| {
        let settings = TextSettings {
            pictures: allowed,
            ..TextSettings::default()
        };
        let body = stuffcloud_core::body::canonical(&settings);
        let _written = scene
            .db
            .put("settings", TextSettings::GROUP, &body, &ANYTHING, &ctx(NOW))
            .unwrap();
        assert_eq!(scene.db.text_settings().unwrap(), settings);
    };
    allow(false);
    // It says so before the page is written again.
    assert_eq!(shown(), (pictured, true, false));
    assert_eq!(scene.to_rewrite(1, NOW), [id]);
    let noted = |page, failed_at| {
        scene
            .db
            .note_rewrite(id, (&wanted, page), failed_at)
            .unwrap()
    };
    assert!(!noted(pictured, Some(NOW)), "that is what it is");
    assert!(noted(PLAIN, Some(NOW)));
    assert_eq!(scene.to_rewrite(1, NOW - 1), [0; 0]);
    let again = scene
        .db
        .start_rewrite(id, &draft(3), (&wanted, PLAIN), &USAGE, NOW);
    let _site = done(again);
    let _site = done(scene.db.begin_rewrite(id, &draft(3), NOW));
    let _site = scene.finish(id, 3, NOW);
    assert_eq!(shown(), (PLAIN, true, false));
    assert_eq!(scene.to_rewrite(1, NOW), [0; 0]);

    allow(true);
    assert_eq!(shown(), (PLAIN, true, false));
    assert_eq!(scene.to_rewrite(1, NOW), [id]);
    // A record of the time before pictures wants none.
    scene.sql("UPDATE site_texts SET record = json_remove(record, '$.pictures')");
    assert_eq!(scene.to_rewrite(1, NOW), [0; 0]);
    scene.sql("UPDATE resources SET body = 'x' WHERE key = 'texts'");
    assert!(matches!(
        scene.db.text_settings(),
        Err(DbError::Corrupt("the settings group texts cannot be read"))
    ));
}

#[test]
fn a_page_is_written_again_in_silence() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    for down in [false, true] {
        if down {
            let _site = done(scene.db.take_site_down(id, Whose::Everybody, &ctx(NOW)));
        }
        scene.sql("UPDATE site_texts SET renderer = 1");
        assert!(scene.noted(id, "one", Some(NOW)));
        let (before, rows) = (scene.site(id), scene.audit());
        // Its owner has no room any more. That is no reason to keep a page of an old renderer.
        let started = done(Ok(scene.rewrite(id, 2, "one", NOW + 1)));
        assert!(started.version.unwrap().is_rewrite());
        // One that did not work out is dropped, and tried again.
        let _site = done(
            scene
                .db
                .drop_version(id, &draft(2), Whose::Everybody, &ctx(NOW + 1)),
        );
        let _site = done(Ok(scene.rewrite(id, 3, "one", NOW + 2)));
        assert_eq!(
            scene.db.begin_rewrite(id, &draft(2), NOW + 2).unwrap(),
            SiteStep::Refused(Refusal::NoVersion)
        );
        let _site = done(scene.db.begin_rewrite(id, &draft(3), NOW + 2));
        let _site = scene.finish(id, 3, NOW + 3);
        let after = scene.site(id);
        assert_eq!(
            (after.state, after.expires_at),
            (before.state, before.expires_at)
        );
        let text = after.text.unwrap();
        assert_eq!((text.record, text.page), (record("one"), NEWER));
        assert_eq!(text.rewrite_failed_at, None);
        assert_eq!(scene.audit(), rows, "nobody has changed anything");
    }
    assert_eq!(scene.to_rewrite(2, i64::MAX), [0; 0]);
}

#[test]
fn a_site_that_ends_while_its_page_is_written_is_in_the_log() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let _site = done(Ok(scene.rewrite(id, 2, "one", NOW)));
    let _site = done(scene.db.begin_rewrite(id, &draft(2), NOW));
    let site = scene.finish(id, 2, NOW + LIFETIME);
    assert_eq!(site.state, SiteState::Expired);
    assert_eq!(
        scene.audit().last(),
        Some(&("site.version_stored".to_owned(), None))
    );
    assert!(site.grace_from.is_some() && LIFETIME > GRACE);
}

#[test]
fn only_the_text_that_was_read_is_written_again() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let files = scene.new_site("files");
    let no_version = SiteStep::Refused(Refusal::NoVersion);
    assert_eq!(scene.rewrite(99, 1, "one", NOW), SiteStep::NotFound);
    assert_eq!(scene.rewrite(files, 1, "one", NOW), no_version);
    let _site = scene.text(id, (1, "two"), NOW);
    assert_eq!(scene.rewrite(id, 2, "one", NOW), no_version);
    let _site = done(Ok(scene.rewrite(id, 2, "two", NOW)));
    let twice = SiteStep::Refused(Refusal::VersionExists);
    assert_eq!(scene.rewrite(id, 3, "two", NOW), twice);
    let step = scene.db.begin_rewrite(99, &draft(2), NOW).unwrap();
    assert_eq!(step, SiteStep::NotFound);
    // The owner has to wait for that moment.
    assert_eq!(
        scene.start(id, (4, "three"), None, &ctx(NOW)),
        stopped(Refusal::VersionExists)
    );
}

#[test]
fn a_try_is_noted_only_for_the_text_it_was_about() {
    let scene = Scene::new();
    let (id, other) = (scene.new_site("garden"), scene.new_site("meadow"));
    let _site = scene.text(id, (1, "one"), NOW);
    let _site = scene.text(other, (2, "one"), NOW);
    let failed_at = |id| scene.site(id).text.unwrap().rewrite_failed_at;
    // Another text by now, or no site.
    assert!(!scene.noted(id, "two", Some(NOW)));
    assert!(!scene.noted(99, "one", Some(NOW)));
    assert_eq!(failed_at(id), None);
    assert!(scene.noted(id, "one", Some(NOW)));
    assert_eq!((failed_at(id), failed_at(other)), (Some(NOW), None));
    assert!(scene.noted(id, "one", None));
    assert_eq!(failed_at(id), None);
    // Its page is a new one already.
    scene.sql("UPDATE site_texts SET renderer = 2");
    assert!(!scene.noted(id, "one", Some(NOW)));
    // The form in which another version of the app wrote the record makes no difference.
    scene.sql("UPDATE site_texts SET renderer = 1, record = json_remove(record, '$.pictures')");
    assert!(scene.noted(id, "one", Some(NOW)));
}

#[test]
fn a_text_goes_with_its_site() {
    let scene = Scene::new();
    let id = scene.new_site("garden");
    let _site = scene.text(id, (1, "one"), NOW);
    let texts = || -> i64 {
        scene
            .db
            .lock()
            .unwrap()
            .query_row("SELECT count(*) FROM site_texts", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(texts(), 1);
    let _site = done(scene.db.delete_site(id, Whose::Everybody, &ctx(NOW)));
    assert_eq!(texts(), 0);
}

#[test]
fn a_text_that_cannot_be_read_can_be_deleted() {
    let scene = Scene::new();
    for (name, broken) in [
        ("one", "UPDATE site_texts SET record = '{}'"),
        ("two", "UPDATE site_drafts SET text = '[]'"),
    ] {
        let id = scene.new_site(name);
        let _site = scene.text(id, (1, "one"), NOW);
        let started = scene.start(id, (id + 10, "two"), None, &ctx(NOW));
        assert!(matches!(started, TextStart::Started(..)));
        scene.sql(broken);
        let read = scene.db.site_by_id(id, Whose::Everybody);
        assert!(matches!(
            read,
            Err(DbError::Corrupt("the text of a site cannot be read"))
        ));
        let gone = scene
            .db
            .delete_unreadable_site(id.into(), &ctx(NOW))
            .unwrap();
        assert!(matches!(gone, SiteStep::Done(Change::Deleted, _)));
    }
}
