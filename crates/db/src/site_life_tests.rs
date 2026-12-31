//! Tests of [`crate::site_life`].

use stuffcloud_core::Subdomain;
use stuffcloud_core::account::Login;
use stuffcloud_core::admin_account::{AccountState, AdminAccountSpec};
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::lifetime::Preset;
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::site_state::SiteState;
use stuffcloud_core::zone::{Domain, NAME_HOLD_DAYS, Zone};

use super::*;
use crate::SiteHost;
use crate::routes::served;
use crate::sites::{NewSite, SiteCreation, SiteName};
use crate::store::Preconditions;

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// The default of `grace_days`, written out a second time.
const GRACE: i64 = 7 * DAY;
const APP: &str = "app.example.com";
const USAGE: SiteUsage = SiteUsage {
    bytes: 1000,
    files: 3,
    folders: 2,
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

fn limit(most: u32) -> NonZeroU32 {
    NonZeroU32::new(most).unwrap()
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

/// A draft id that is different for every `number`.
fn draft(number: i64) -> String {
    format!("{number:032x}")
}

struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
    alice: SiteOwner<'static>,
    bob: SiteOwner<'static>,
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::tests::migrated(&dir.path().join("life.sqlite3"));
        let user = |login: &str| SiteOwner::Session {
            user_id: db
                .create_user(login, UserKind::Person, Role::User, None, 1)
                .unwrap()
                .id,
        };
        let (alice, bob) = (user("alice"), user("bob"));
        let scene = Self {
            _dir: dir,
            db,
            alice,
            bob,
        };
        scene.zone(true);
        scene
    }

    /// Switches the zone, which everybody may use, on or off.
    fn zone(&self, enabled: bool) {
        let zone = Zone {
            enabled,
            anonymous_hosting: true,
            ..Zone::default()
        };
        let _written = self
            .db
            .put_zone(&org(), &zone, None, &Preconditions::default(), &ctx(NOW))
            .unwrap();
    }

    /// Enables or disables alice.
    fn alice(&self, state: AccountState) {
        let _written = self
            .db
            .put_person(
                &Login::parse("alice").unwrap(),
                AdminAccountSpec {
                    role: Role::User,
                    state,
                },
                None,
                &Preconditions::default(),
                &ctx(NOW),
            )
            .unwrap();
    }

    fn settings(&self, spec: &str) {
        let _written = self
            .db
            .put(
                "settings",
                "lifetimes",
                spec,
                &Preconditions::default(),
                &ctx(NOW),
            )
            .unwrap();
    }

    fn make(&self, name: &str, owner: &SiteOwner<'_>, now: i64) -> SiteCreation {
        self.db
            .create_site(
                &NewSite {
                    zone: &org(),
                    name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                    visibility: Visibility::Internal,
                    app_host: APP,
                },
                &SiteHost::from(*owner),
                &ctx(now),
            )
            .unwrap()
    }

    /// Deletes the site of alice.
    fn delete(&self, id: i64, now: i64) -> Site {
        let mine = Whose::Account(self.alice.user_id());
        let (change, site) = changed(self.db.delete_site(id, mine, &ctx(now)));
        assert_eq!(change, Change::Deleted);
        site
    }

    /// A site of alice without content.
    fn new_site(&self, name: &str) -> i64 {
        match self.make(name, &self.alice, NOW) {
            SiteCreation::Created { site, .. } => site.id,
            _ => panic!("the site was refused"),
        }
    }

    fn publish(&self, id: i64, version: i64, lifetime: Option<Lifetime>, now: i64) -> Site {
        let draft = draft(version);
        let _site = done(self.db.start_version(id, &draft, &self.alice, &ctx(now)));
        let _site = done(
            self.db
                .begin_publish(id, &draft, lifetime, &self.alice, &ctx(now)),
        );
        done(self.db.finish_publish(id, &draft, &USAGE, &ctx(now)))
    }

    /// A published site of alice that ends after `lifetime`.
    fn published(&self, name: &str, lifetime: Preset) -> i64 {
        let id = self.new_site(name);
        let _site = self.publish(id, id, Some(Lifetime::Preset(lifetime)), NOW);
        id
    }

    fn site(&self, id: i64) -> Site {
        self.db.site_by_id(id, Whose::Everybody).unwrap().unwrap()
    }

    fn state(&self, id: i64) -> SiteState {
        self.site(id).state
    }

    /// The files of the routes in the zone.
    fn routes(&self) -> Vec<String> {
        let mut routes = self.db.serving().unwrap().routes;
        routes.remove("example.org").into_iter().flatten().collect()
    }

    fn settle(&self, now: i64) -> (usize, usize) {
        let settled = self.db.settle_sites(now, limit(100)).unwrap();
        assert!(!settled.more && !settled.settings_broken);
        (settled.ended, settled.deleted)
    }

    /// A pass every hour from `from` to `to`, both of them included.
    fn settle_through(&self, from: i64, to: i64) {
        let mut now = from;
        while now < to {
            let _done = self.settle(now);
            now = now.saturating_add(HOUR);
        }
        let _done = self.settle(to);
    }

    /// `(action, before, after)` of the audit rows about sites, without the first `skip`.
    fn audit(&self, skip: usize) -> Vec<(String, Option<String>, Option<String>)> {
        let rows = self.db.audit_log().unwrap().into_iter();
        rows.filter(|row| row.kind == SITE_KIND)
            .skip(skip)
            .map(|row| (row.action, row.before, row.after))
            .collect()
    }
}

fn changed(step: Result<SiteStep, DbError>) -> (Change, Site) {
    match step.unwrap() {
        SiteStep::Done(change, site) => (change, *site),
        other => panic!("{other:?}"),
    }
}

fn done(step: Result<SiteStep, DbError>) -> Site {
    let (change, site) = changed(step);
    assert_eq!(change, Change::Updated);
    site
}

fn row(action: &str, before: &str, after: &str) -> (String, Option<String>, Option<String>) {
    let text = |text: &str| Some(text.to_owned()).filter(|text| !text.is_empty());
    (action.to_owned(), text(before), text(after))
}

const WEEK: Option<Lifetime> = Some(Lifetime::Preset(Preset::Week));

/// Issue #49: only what is really published is served, whatever lies in the store.
#[test]
fn a_draft_has_no_route_and_the_old_version_keeps_its_own() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.new_site("garden");
    let route = ["garden.internal-account"];
    let first = draft(1);
    assert_eq!(scene.routes(), Vec::<String>::new());
    let site = done(db.start_version(id, &first, &scene.alice, &ctx(NOW)));
    assert_eq!(site.version.unwrap().draft, first);
    assert!(db.note_draft_usage(id, &first, &USAGE, NOW).unwrap());
    let site = done(db.begin_publish(id, &first, WEEK, &scene.alice, &ctx(NOW)));
    assert_eq!((site.state, site.expires_at), (SiteState::Draft, None));
    // The store has it in its place by now.
    assert_eq!(scene.routes(), Vec::<String>::new());
    let site = done(db.finish_publish(id, &first, &USAGE, &ctx(NOW + 5)));
    assert_eq!(
        (site.state, site.usage, site.version.as_ref()),
        (SiteState::Published, USAGE, None)
    );
    assert_eq!(site.expires_at, Some(NOW + 7 * DAY));
    assert_eq!(site.first_published_at, Some(NOW + 5));
    assert_eq!(scene.routes(), route);

    let second = draft(2);
    let _site = done(db.start_version(id, &second, &scene.alice, &ctx(NOW + 6)));
    assert_eq!(scene.routes(), route);
    let _site = done(db.begin_publish(id, &second, None, &scene.alice, &ctx(NOW + 6)));
    assert_eq!(scene.routes(), route);
    let _site = done(db.fail_publish(id, &second, &ctx(NOW + 6)));
    assert_eq!(scene.routes(), route);
    let _site = done(db.begin_publish(id, &second, None, &scene.alice, &ctx(NOW + 7)));
    let bigger = SiteUsage {
        bytes: 5000,
        ..USAGE
    };
    let site = done(db.finish_publish(id, &second, &bigger, &ctx(NOW + 8)));
    assert_eq!(
        (
            site.usage,
            site.first_published_at,
            site.expires_at,
            site.updated_at
        ),
        (bigger, Some(NOW + 5), Some(NOW + 7 * DAY), NOW + 8)
    );
    assert_eq!(scene.routes(), route);
    assert_eq!(
        scene.audit(1),
        [
            row(SITE_PUBLISHED, "draft", "published"),
            row(SITE_PUBLISHED, "", ""),
        ]
    );
}

/// A row that somebody put into the database by hand: files in place change nothing.
#[test]
fn only_the_state_published_is_served() {
    let scene = Scene::new();
    let id = scene.published("garden", Preset::Week);
    for state in SiteState::ALL {
        let _rows = scene
            .db
            .lock()
            .unwrap()
            .execute(
                "UPDATE sites SET state = ?2, grace_from = 1 WHERE id = ?1",
                params![id, state.as_str()],
            )
            .unwrap();
        assert_eq!(
            scene.routes().len(),
            usize::from(state == SiteState::Published),
            "{state:?}"
        );
    }
}

/// ADR 0055: from the first publish on the name counts as used.
#[test]
fn the_name_of_a_published_site_is_held() {
    let scene = Scene::new();
    let id = scene.published("garden", Preset::Permanent);
    let _deleted = scene.delete(id, NOW + DAY);
    assert_eq!(scene.db.site_by_id(id, Whose::Everybody).unwrap(), None);
    // Also for the last owner while the files are there.
    let take = |host, now| scene.make("garden", host, now);
    assert_eq!(take(&scene.alice, NOW + DAY), SiteCreation::NameTaken);
    crate::tests::files_gone(&scene.db);
    let end = NOW + DAY + NAME_HOLD_DAYS * DAY;
    assert_eq!(take(&scene.bob, end - 1), SiteCreation::NameTaken);
    assert!(matches!(
        take(&scene.bob, end),
        SiteCreation::Created { .. }
    ));
}

/// Nobody gets a name before the files of its last site are gone, whatever else frees it.
#[test]
fn a_name_waits_for_the_files() {
    let scene = Scene::new();
    let db = &scene.db;
    let delete = |id| scene.delete(id, NOW);
    // Never published and no draft: there are none.
    let id = scene.new_site("garden");
    let _site = delete(id);
    assert_eq!(db.site_removals(0, 9).unwrap(), []);
    // A draft lies elsewhere, so the name is free at once.
    let id = scene.new_site("garden");
    let _site = done(db.start_version(id, &draft(1), &scene.alice, &ctx(NOW)));
    let _site = delete(id);
    let removals = db.site_removals(0, 9).unwrap();
    assert_eq!(removals.len(), 1);
    assert_eq!(
        (
            &removals[0].site,
            removals[0].draft.as_deref(),
            removals[0].requested_at
        ),
        (&None, Some(draft(1).as_str()), NOW)
    );
    // Published, only just, so nothing holds the name but the files.
    let id = scene.published("garden", Preset::Week);
    let _site = done(db.start_version(id, &draft(2), &scene.alice, &ctx(NOW)));
    let _site = delete(id);
    let removals = db.site_removals(removals[0].id, 9).unwrap();
    assert_eq!(removals.len(), 1);
    assert_eq!(
        (removals[0].site.clone(), removals[0].draft.as_deref()),
        (
            Some(("example.org".to_owned(), "garden".to_owned())),
            Some(draft(2).as_str())
        )
    );
    for host in [&scene.alice, &scene.bob] {
        assert_eq!(scene.make("garden", host, NOW), SiteCreation::NameTaken);
    }
    // The zone goes and comes back.
    let _deleted = db
        .delete_zone(&org(), &Preconditions::default(), &ctx(NOW))
        .unwrap();
    scene.zone(true);
    assert_eq!(
        scene.make("garden", &scene.bob, NOW),
        SiteCreation::NameTaken
    );
    // Another name of the same zone is not concerned.
    assert!(matches!(
        scene.make("shed", &scene.bob, NOW),
        SiteCreation::Created { .. }
    ));
    assert!(db.removal_done(removals[0].id).unwrap());
    assert!(!db.removal_done(removals[0].id).unwrap());
    assert!(matches!(
        scene.make("garden", &scene.bob, NOW),
        SiteCreation::Created { .. }
    ));
}

/// The files of an account that is deleted are still written down.
#[test]
fn the_files_of_a_deleted_account_stay_on_the_list() {
    let scene = Scene::new();
    let id = scene.published("garden", Preset::Week);
    let site = scene.site(id);
    assert_eq!(site.site_base(), "example.org");
    let deleted = scene
        .db
        .delete_person(
            &Login::parse("alice").unwrap(),
            None,
            &Preconditions::default(),
            crate::SiteFiles::Go,
            &ctx(NOW),
        )
        .unwrap();
    assert!(matches!(deleted, crate::PersonDeletion::Deleted(_)));
    let removals = scene.db.site_removals(0, 9).unwrap();
    assert_eq!(removals.len(), 1);
    assert_eq!(
        scene.make("garden", &scene.bob, NOW),
        SiteCreation::NameTaken
    );
}

/// What the start and the clean-up ask for, page by page.
#[test]
fn what_is_unfinished_is_found_again() {
    let scene = Scene::new();
    let db = &scene.db;
    let ids: Vec<i64> = ["one", "two", "three", "four"]
        .into_iter()
        .map(|name| {
            let id = scene.new_site(name);
            let _site = done(db.start_version(id, &draft(id), &scene.alice, &ctx(NOW + id)));
            id
        })
        .collect();
    let of = |batch: SiteBatch| {
        batch
            .sites
            .into_iter()
            .map(|site| site.id)
            .collect::<Vec<_>>()
    };
    for id in &ids[1..] {
        let _site = done(db.begin_publish(*id, &draft(*id), WEEK, &scene.alice, &ctx(NOW)));
    }
    assert_eq!(of(db.publishes_to_finish(0, limit(9)).unwrap()), ids[1..]);
    assert_eq!(of(db.publishes_to_finish(0, limit(2)).unwrap()), ids[1..3]);
    assert_eq!(
        of(db.publishes_to_finish(ids[2], limit(2)).unwrap()),
        ids[3..]
    );
    assert_eq!(of(db.sites_with_drafts(0, limit(9)).unwrap()), ids);
    assert_eq!(
        of(db.sites_with_drafts(ids[0], limit(2)).unwrap()),
        ids[1..3]
    );
    // The store says that it is gone, or publishes it: finished either way, and only once.
    let _site = done(db.finish_publish(ids[1], &draft(ids[1]), &USAGE, &ctx(NOW)));
    assert_eq!(
        db.finish_publish(ids[1], &draft(ids[1]), &USAGE, &ctx(NOW))
            .unwrap(),
        SiteStep::Refused(Refusal::NotPublishing)
    );
    assert_eq!(of(db.publishes_to_finish(0, limit(9)).unwrap()), ids[2..]);
    // One that was deleted meanwhile is not finished, and its files have to go.
    let _site = scene.delete(ids[2], NOW);
    assert_eq!(
        db.finish_publish(ids[2], &draft(ids[2]), &USAGE, &ctx(NOW))
            .unwrap(),
        SiteStep::NotFound
    );
    let removals = db.site_removals(0, 9).unwrap();
    assert_eq!(removals.len(), 1);
    assert_eq!(removals[0].draft.as_deref(), Some(draft(ids[2]).as_str()));
    assert!(removals[0].site.is_some(), "the publish may have run");
    assert_eq!(db.site_removals(0, 0).unwrap(), []);
    assert_eq!(db.site_removals(removals[0].id, 9).unwrap(), []);
}

#[test]
fn a_dropped_version_leaves_its_draft_to_the_clean_up() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.published("garden", Preset::Week);
    let before = scene.site(id);
    let mine = Whose::Account(scene.alice.user_id());
    let refused = |step: Result<SiteStep, DbError>, refusal| {
        assert_eq!(step.unwrap(), SiteStep::Refused(refusal));
    };
    let drop = |id, ctx: &WriteContext| db.drop_version(id, &draft(9), mine, ctx);
    refused(drop(id, &ctx(NOW)), Refusal::NoVersion);
    let _site = done(db.start_version(id, &draft(9), &scene.alice, &ctx(NOW)));
    let _site = done(drop(id, &dry(NOW)));
    assert!(scene.site(id).version.is_some());
    assert_eq!(db.site_removals(0, 9).unwrap(), []);
    let _site = done(db.begin_publish(id, &draft(9), None, &scene.alice, &ctx(NOW)));
    refused(drop(id, &ctx(NOW)), Refusal::Publishing);
    let _site = done(db.fail_publish(id, &draft(9), &ctx(NOW)));
    let after = Site {
        updated_at: NOW + 1,
        ..before
    };
    assert_eq!(done(drop(id, &ctx(NOW + 1))), after);
    let removals = db.site_removals(0, 9).unwrap();
    assert_eq!(removals.len(), 1);
    assert_eq!(
        (&removals[0].site, removals[0].draft.as_deref()),
        (&None, Some(draft(9).as_str()))
    );
    assert_eq!(drop(id + 1, &ctx(NOW)).unwrap(), SiteStep::NotFound);
}

/// The wrong draft, the wrong owner, no right any more, and a dry run: nothing is written.
#[test]
fn a_step_that_is_refused_writes_nothing() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.new_site("garden");
    let one = draft(1);
    let other = draft(2);
    let start = |host, ctx: &WriteContext| db.start_version(id, &one, host, ctx);
    assert_eq!(start(&scene.bob, &ctx(NOW)).unwrap(), SiteStep::NotFound);
    let _site = done(start(&scene.alice, &dry(NOW)));
    assert_eq!(scene.site(id).version, None);
    let _site = done(start(&scene.alice, &ctx(NOW)));
    assert_eq!(
        db.start_version(id, &other, &scene.alice, &ctx(NOW))
            .unwrap(),
        SiteStep::Refused(Refusal::VersionExists)
    );
    assert!(!db.note_draft_usage(id, &other, &USAGE, NOW).unwrap());

    let begin = |draft: &str, lifetime, host, ctx: &WriteContext| {
        db.begin_publish(id, draft, lifetime, host, ctx).unwrap()
    };
    assert_eq!(begin(&one, WEEK, &scene.bob, &ctx(NOW)), SiteStep::NotFound);
    assert_eq!(
        begin(&other, WEEK, &scene.alice, &ctx(NOW)),
        SiteStep::Refused(Refusal::NoVersion)
    );
    assert_eq!(
        begin(&one, None, &scene.alice, &ctx(NOW)),
        SiteStep::Refused(Refusal::NeedsEnd)
    );
    assert_eq!(
        begin(&one, Some(Lifetime::Until(NOW)), &scene.alice, &ctx(NOW)),
        SiteStep::Lifetime(LifetimeError::Passed)
    );
    assert_eq!(
        db.finish_publish(id, &one, &USAGE, &ctx(NOW)).unwrap(),
        SiteStep::Refused(Refusal::NotPublishing)
    );
    assert_eq!(scene.site(id).usage, SiteUsage::default());
    assert_eq!(
        db.fail_publish(id, &one, &ctx(NOW)).unwrap(),
        SiteStep::Refused(Refusal::NotPublishing)
    );
    let _planned = begin(&one, WEEK, &scene.alice, &dry(NOW));
    assert_eq!(
        db.publishes_to_finish(0, limit(9)).unwrap(),
        SiteBatch::default()
    );
    let _site = done(db.begin_publish(id, &one, WEEK, &scene.alice, &ctx(NOW)));
    assert!(
        !db.note_draft_usage(id, &one, &USAGE, NOW).unwrap(),
        "too late"
    );
    for step in [
        db.finish_publish(id, &other, &USAGE, &ctx(NOW)),
        db.fail_publish(id, &other, &ctx(NOW)),
    ] {
        assert_eq!(step.unwrap(), SiteStep::Refused(Refusal::NotPublishing));
    }
    let _site = done(db.finish_publish(id, &one, &USAGE, &dry(NOW)));
    assert_eq!(scene.state(id), SiteState::Draft);
    // The zone is off meanwhile. What has begun comes to its end.
    scene.zone(false);
    let site = done(db.finish_publish(id, &one, &USAGE, &ctx(NOW)));
    assert_eq!(site.state, SiteState::Published);
    let denied = SiteStep::Denied(HostingDenial::ZoneDisabled);
    let _site = done(db.take_site_down(id, Whose::Everybody, &ctx(NOW)));
    for step in [
        db.start_version(id, &other, &scene.alice, &ctx(NOW)),
        db.begin_publish(id, &other, WEEK, &scene.alice, &ctx(NOW)),
        db.put_site_up(id, &scene.alice, &ctx(NOW)),
        db.set_lifetime(id, Lifetime::Preset(Preset::Day), &scene.alice, &ctx(NOW)),
    ] {
        assert_eq!(step.unwrap(), denied);
    }
    assert_eq!(
        db.fail_publish(id + 1, &one, &ctx(NOW)).unwrap(),
        SiteStep::NotFound
    );
}

#[test]
fn a_site_goes_down_and_up() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.published("garden", Preset::Week);
    let skip = scene.audit(0).len();
    let _site = done(db.take_site_down(id, Whose::Everybody, &dry(NOW)));
    assert_eq!(scene.routes().len(), 1);
    let site = done(db.take_site_down(id, Whose::Everybody, &ctx(NOW + 1)));
    assert_eq!(
        (site.state, site.expires_at),
        (SiteState::Unpublished, Some(NOW + 7 * DAY))
    );
    assert_eq!(scene.routes(), Vec::<String>::new());
    assert_eq!(
        changed(db.take_site_down(id, Whose::Everybody, &ctx(NOW + 2))).0,
        Change::Unchanged
    );
    assert_eq!(
        db.put_site_up(id, &scene.bob, &ctx(NOW)).unwrap(),
        SiteStep::NotFound
    );
    let _site = done(db.put_site_up(id, &scene.alice, &dry(NOW)));
    assert_eq!(scene.routes(), Vec::<String>::new());
    let _site = done(db.put_site_up(id, &scene.alice, &ctx(NOW + 3)));
    assert_eq!(scene.routes().len(), 1);
    let (change, _site) = changed(db.put_site_up(id, &scene.alice, &ctx(NOW + 4)));
    assert_eq!(change, Change::Unchanged);
    assert_eq!(
        scene.audit(skip),
        [
            row(SITE_UNPUBLISHED, "published", "unpublished"),
            row(SITE_PUBLISHED, "unpublished", "published"),
        ]
    );
    // While a version is published: it goes into place and stays offline.
    let _site = done(db.start_version(id, &draft(70), &scene.alice, &ctx(NOW)));
    let _site = done(db.begin_publish(id, &draft(70), None, &scene.alice, &ctx(NOW)));
    let site = done(db.take_site_down(id, Whose::Everybody, &ctx(NOW)));
    assert_eq!(
        site.life().version,
        Some(Version::Publishing {
            goes_online: false,
            end: None
        })
    );
    let site = done(db.finish_publish(id, &draft(70), &USAGE, &ctx(NOW)));
    assert_eq!(site.state, SiteState::Unpublished);
    assert_eq!(
        db.take_site_down(id + 1, Whose::Everybody, &ctx(NOW))
            .unwrap(),
        SiteStep::NotFound
    );
}

/// A site whose first publish was stopped was never online, so its name is not used.
#[test]
fn a_site_that_was_never_online_holds_no_name() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.new_site("garden");
    let _site = done(db.start_version(id, &draft(1), &scene.alice, &ctx(NOW)));
    let _site = done(db.begin_publish(id, &draft(1), WEEK, &scene.alice, &ctx(NOW)));
    let _site = done(db.take_site_down(id, Whose::Everybody, &ctx(NOW)));
    let site = done(db.finish_publish(id, &draft(1), &USAGE, &ctx(NOW)));
    assert_eq!(
        (site.state, site.first_published_at),
        (SiteState::Unpublished, None)
    );
    let site = done(db.put_site_up(id, &scene.alice, &ctx(NOW + 9)));
    assert_eq!(site.first_published_at, Some(NOW + 9));
}

/// The whole end of a life: offline to the millisecond, back within the grace, gone after it.
#[test]
fn a_site_ends_and_is_deleted_after_its_grace() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.published("garden", Preset::Hour);
    let end = NOW + HOUR;
    assert_eq!(scene.settle(end - 1), (0, 0));
    assert_eq!(scene.routes().len(), 1);
    let skip = scene.audit(0).len();
    assert_eq!(scene.settle(end), (1, 0));
    assert_eq!(scene.state(id), SiteState::Expired);
    assert_eq!(scene.routes(), Vec::<String>::new());
    assert_eq!(scene.settle(end), (0, 0));
    // Extended: online again, for a day from now on.
    let back = Lifetime::Preset(Preset::Day);
    let site = done(db.set_lifetime(id, back, &scene.alice, &ctx(end + HOUR)));
    assert_eq!(
        (site.state, site.expires_at, site.grace_from),
        (SiteState::Published, Some(end + HOUR + DAY), None)
    );
    assert_eq!(scene.routes().len(), 1);
    // Another end, and the same one again.
    let end = end + 2 * HOUR;
    let until = Lifetime::Until(end);
    let site = done(db.set_lifetime(id, until, &scene.alice, &ctx(end - 5)));
    assert_eq!(site.expires_at, Some(end));
    let (change, _site) = changed(db.set_lifetime(id, until, &scene.alice, &ctx(end - 4)));
    assert_eq!(change, Change::Unchanged);
    assert_eq!(scene.settle(end), (1, 0));
    scene.settle_through(end, end + GRACE - 1);
    assert_eq!(scene.state(id), SiteState::Expired);
    assert_eq!(scene.settle(end + GRACE), (0, 1));
    assert_eq!(db.site_by_id(id, Whose::Everybody).unwrap(), None);
    assert_eq!(
        scene.audit(skip),
        [
            row(SITE_EXPIRED, "published", "expired"),
            row(SITE_PUBLISHED, "expired", "published"),
            row(SITE_END_CHANGED, "", ""),
            row(SITE_EXPIRED, "published", "expired"),
            row("deleted", "", ""),
        ]
    );
    // Its name is held and its files have to go, as after any other deletion.
    assert_eq!(db.site_removals(0, 9).unwrap().len(), 1);
    crate::tests::files_gone(db);
    assert_eq!(
        scene.make("garden", &scene.bob, end + GRACE),
        SiteCreation::NameTaken
    );
}

/// It ends offline too, and somebody has to put it up when it gets a new end.
#[test]
fn a_site_that_was_taken_offline_ends_as_well() {
    let scene = Scene::new();
    let id = scene.published("garden", Preset::Hour);
    let _site = done(scene.db.take_site_down(id, Whose::Everybody, &ctx(NOW)));
    let skip = scene.audit(0).len();
    assert_eq!(scene.settle(NOW + HOUR), (1, 0));
    assert_eq!(scene.settle(NOW + HOUR), (0, 0));
    assert_eq!(scene.audit(skip), [row(SITE_EXPIRED, "", "")]);
    assert_eq!(scene.state(id), SiteState::Unpublished);
    let new_end = |lifetime| {
        let step = scene
            .db
            .set_lifetime(id, lifetime, &scene.alice, &ctx(NOW + HOUR));
        done(step).state
    };
    assert_eq!(
        new_end(Lifetime::Preset(Preset::Hour)),
        SiteState::Unpublished
    );
    assert_eq!(scene.settle(NOW + 2 * HOUR), (1, 0));
    scene.settle_through(NOW + 2 * HOUR, NOW + 2 * HOUR + GRACE);
    assert_eq!(scene.db.site_by_id(id, Whose::Everybody).unwrap(), None);
}

/// A year ahead for one pass, 1970 for another one, and a machine that was off for a year.
#[test]
fn a_wrong_clock_deletes_nothing() {
    let scene = Scene::new();
    let id = scene.published("garden", Preset::Day);
    let forever = scene.published("shed", Preset::Permanent);
    let year = 365 * DAY;
    assert_eq!(scene.settle(NOW + year), (1, 0));
    for wrong in [NOW + 3 * year, 0, NOW + 9 * year, i64::MAX, i64::MIN] {
        assert_eq!(scene.settle(wrong), (0, 0), "{wrong}");
        assert_eq!(scene.settle(NOW), (0, 0));
    }
    // It stays offline until somebody gives it a new end.
    assert_eq!(scene.state(id), SiteState::Expired);
    let day = Lifetime::Preset(Preset::Day);
    let _site = done(scene.db.set_lifetime(id, day, &scene.alice, &ctx(NOW)));
    assert_eq!(scene.settle(NOW), (0, 0));
    assert_eq!(scene.state(id), SiteState::Published);
    assert_eq!(scene.state(forever), SiteState::Published);
}

/// The grace is counted by the passes, so nobody loses a site because the machine was off.
#[test]
fn the_grace_counts_only_while_somebody_looks() {
    let scene = Scene::new();
    let id = scene.published("garden", Preset::Day);
    let mut now = NOW + DAY;
    assert_eq!(scene.settle(now), (1, 0));
    // An hour at most for each pass, however far apart they are.
    for _pass in 0..7 * 24 - 1 {
        now += 30 * DAY;
        assert_eq!(scene.settle(now), (0, 0));
    }
    assert_eq!(scene.state(id), SiteState::Expired);
    assert_eq!(scene.settle(now + HOUR), (0, 1));
}

/// Decided in ADR 0056: the end comes also then, but nobody loses a site that nobody could extend.
#[test]
fn a_disabled_account_or_zone_keeps_its_ended_sites() {
    for by_zone in [false, true] {
        let scene = Scene::new();
        let switch = |on| {
            if by_zone {
                scene.zone(on);
            } else {
                scene.alice(if on {
                    AccountState::Active
                } else {
                    AccountState::Disabled
                });
            }
        };
        let id = scene.published("garden", Preset::Day);
        let later = scene.published("shed", Preset::Month);
        switch(false);
        assert_eq!(scene.routes(), Vec::<String>::new());
        let end = NOW + DAY;
        assert_eq!(scene.settle(end), (1, 0));
        scene.settle_through(end, end + GRACE + HOUR);
        assert_eq!(scene.state(id), SiteState::Expired);
        switch(true);
        // What has not ended is as before, the other one has its whole grace.
        assert_eq!(scene.routes(), ["shed.internal-account"]);
        assert_eq!(scene.state(later), SiteState::Published);
        let on = end + GRACE + HOUR;
        // Said again, it starts nothing anew.
        scene.settle_through(on, on + HOUR);
        switch(true);
        scene.settle_through(on + HOUR, on + GRACE - 1);
        assert_eq!(scene.state(id), SiteState::Expired);
        assert_eq!(scene.settle(on + GRACE), (0, 1));
    }
}

/// Another account and another zone are not concerned when one is enabled.
#[test]
fn only_the_own_sites_start_their_grace_anew() {
    let scene = Scene::new();
    let id = scene.published("garden", Preset::Day);
    let end = NOW + DAY;
    let _done = scene.settle(end);
    scene.settle_through(end, end + HOUR);
    let before = scene.site(id);
    let mut conn = scene.db.lock().unwrap();
    let tx = conn.transaction().unwrap();
    let bob = scene.bob.user_id();
    restart_grace_of_account(&tx, bob).unwrap();
    let other: i64 = tx
        .query_row("SELECT max(id) + 1 FROM zones", [], |row| row.get(0))
        .unwrap();
    restart_grace_of_zone(&tx, other).unwrap();
    assert_eq!(site_of(&tx, id).unwrap(), Some(before));
}

#[test]
fn a_pass_does_a_bounded_part() {
    let scene = Scene::new();
    let ids: Vec<i64> = (0..5_i64)
        .map(|number| {
            let id = scene.new_site(&format!("site-{number}"));
            let until = Lifetime::Until(NOW + DAY - number);
            let _site = scene.publish(id, id, Some(until), NOW);
            id
        })
        .collect();
    let pass = |now, most| {
        let settled = scene.db.settle_sites(now, limit(most)).unwrap();
        (settled.ended, settled.deleted, settled.more)
    };
    let end = NOW + DAY;
    assert_eq!(pass(end, 2), (2, 0, true));
    let expired = |id: &i64| scene.state(*id) == SiteState::Expired;
    assert_eq!(
        ids.iter().map(expired).collect::<Vec<_>>(),
        [true, true, false, false, false]
    );
    assert_eq!(pass(end, 2), (2, 0, true));
    assert_eq!(pass(end, 2), (1, 0, false));
    assert_eq!(pass(end, 2), (0, 0, false));
    let mut now = end;
    while now < end + GRACE - HOUR {
        now += HOUR;
        assert_eq!(pass(now, 2), (0, 0, false));
    }
    now += HOUR;
    assert_eq!(pass(now, 2), (0, 2, true));
    assert_eq!(pass(now, 4), (0, 3, false));
    assert_eq!(scene.db.site_removals(0, 9).unwrap().len(), 5);
}

/// Without the settings nobody knows how long the grace is. Sites end all the same.
#[test]
fn settings_that_cannot_be_read_delete_nothing() {
    let scene = Scene::new();
    let id = scene.published("garden", Preset::Day);
    let other = scene.published("shed", Preset::Month);
    scene.settings("{}");
    let end = NOW + DAY;
    let settle = |now| scene.db.settle_sites(now, limit(9)).unwrap();
    let broken = |ended| Settled {
        ended,
        deleted: 0,
        settings_broken: true,
        ..Settled::default()
    };
    assert_eq!(settle(end), broken(1));
    for hour in 1..=7 * 24 {
        assert_eq!(settle(end + hour * HOUR), broken(0));
    }
    assert_eq!(
        scene.db.broken_site_settings().unwrap(),
        ["the settings group lifetimes cannot be read"]
    );
    let day = Lifetime::Preset(Preset::Day);
    let step = scene.db.set_lifetime(other, day, &scene.alice, &ctx(NOW));
    assert!(matches!(step, Err(DbError::Corrupt(_))));
    scene.settings(r#"{"default_lifetime":"30d","max_days":365,"grace_days":7}"#);
    assert_eq!(scene.settle(end + 7 * DAY), (0, 1));
    assert_eq!(scene.db.site_by_id(id, Whose::Everybody).unwrap(), None);
}

/// The settings decide about the longest lifetime and the grace; permanent is for accounts.
#[test]
fn the_settings_and_the_account_bound_a_lifetime() {
    let scene = Scene::new();
    scene.settings(r#"{"default_lifetime":"1d","max_days":40,"grace_days":1}"#);
    let id = scene.published("garden", Preset::Permanent);
    assert_eq!(scene.site(id).expires_at, None);
    let set = |until| {
        let until = Lifetime::Until(until);
        scene
            .db
            .set_lifetime(id, until, &scene.alice, &ctx(NOW))
            .unwrap()
    };
    assert_eq!(
        set(NOW + 40 * DAY + 1),
        SiteStep::Lifetime(LifetimeError::TooLate(40))
    );
    assert!(matches!(set(NOW + 40 * DAY), SiteStep::Done(..)));

    // The table does not take a site for good that is nobody's.
    let conn = scene.db.lock().unwrap();
    let forced = conn.execute(
        "UPDATE sites SET owner_id = NULL, chosen = 0, expires_at = NULL WHERE id = ?1",
        [id],
    );
    assert!(forced.is_err());
}

/// The property test of core found it: an expired site whose publish with a new end failed had that end and was
/// deleted after the grace all the same, though its row said never.
#[test]
fn a_failed_publish_leaves_an_expired_site_its_end() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.published("garden", Preset::Day);
    let end = NOW + DAY;
    assert_eq!(scene.settle(end), (1, 0));
    let now = ctx(end);
    for (number, preset, new_end) in [
        (71, Preset::Permanent, End::Never),
        (72, Preset::Week, End::At(end + 7 * DAY)),
    ] {
        let one = draft(number);
        let new = Some(Lifetime::Preset(preset));
        let _site = done(db.start_version(id, &one, &scene.alice, &now));
        let begun = done(db.begin_publish(id, &one, new, &scene.alice, &now));
        assert_eq!(
            (begun.state, begun.expires_at),
            (SiteState::Expired, Some(end))
        );
        assert_eq!(
            begun.life().version,
            Some(Version::Publishing {
                goes_online: true,
                end: Some(new_end)
            })
        );
        let failed = done(db.fail_publish(id, &one, &now));
        assert_eq!(
            (failed.state, failed.expires_at),
            (SiteState::Expired, Some(end))
        );
        assert_eq!(failed.life().version, Some(Version::Draft));
        assert!(failed.grace_from.is_some() && scene.routes().is_empty());
        let _site = done(db.drop_version(id, &one, Whose::Everybody, &now));
    }
    // With the version it comes back, and the table takes no grace without an end.
    let site = scene.publish(id, 73, Some(Lifetime::Preset(Preset::Permanent)), end);
    assert_eq!(
        (site.state, site.expires_at, site.grace_from),
        (SiteState::Published, None, None)
    );
    let forced = db.lock().unwrap().execute(
        "UPDATE sites SET state = 'expired', grace_from = 1 WHERE id = ?1",
        [id],
    );
    assert!(forced.is_err());
}

/// An end that somebody sets while a version is published counts. Without one the old version ends by its own end, and the
/// new one comes with its own.
#[test]
fn an_end_set_during_a_publish_counts() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.published("garden", Preset::Hour);
    let _site = done(db.start_version(id, &draft(80), &scene.alice, &ctx(NOW)));
    let _site = done(db.begin_publish(id, &draft(80), WEEK, &scene.alice, &ctx(NOW)));
    let day = Lifetime::Preset(Preset::Day);
    let _site = done(db.set_lifetime(id, day, &scene.alice, &ctx(NOW)));
    let site = done(db.finish_publish(id, &draft(80), &USAGE, &ctx(NOW)));
    assert_eq!(site.expires_at, Some(NOW + DAY));
    let _site = done(db.start_version(id, &draft(81), &scene.alice, &ctx(NOW)));
    let _site = done(db.begin_publish(id, &draft(81), WEEK, &scene.alice, &ctx(NOW)));
    assert_eq!(scene.settle(NOW + DAY), (1, 0));
    let site = done(db.finish_publish(id, &draft(81), &USAGE, &ctx(NOW + DAY)));
    assert_eq!(
        (site.state, site.expires_at),
        (SiteState::Published, Some(NOW + 7 * DAY))
    );
}

/// A publish that is cut off and finished after the end of the site brings nothing online.
#[test]
fn a_publish_that_is_finished_too_late_stays_offline() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.new_site("garden");
    let _site = done(db.start_version(id, &draft(1), &scene.alice, &ctx(NOW)));
    let hour = Some(Lifetime::Preset(Preset::Hour));
    let _site = done(db.begin_publish(id, &draft(1), hour, &scene.alice, &ctx(NOW)));
    assert_eq!(scene.settle(NOW + HOUR), (0, 0), "it is a draft");
    let site = done(db.finish_publish(id, &draft(1), &USAGE, &ctx(NOW + HOUR)));
    assert_eq!(
        (site.state, site.first_published_at),
        (SiteState::Expired, None)
    );
    assert!(site.grace_from.is_some());
    // An expired site needs a new end for a new version, and comes back with it.
    let _site = done(db.start_version(id, &draft(2), &scene.alice, &ctx(NOW + HOUR)));
    let begin =
        |lifetime| db.begin_publish(id, &draft(2), lifetime, &scene.alice, &ctx(NOW + HOUR));
    assert_eq!(begin(None).unwrap(), SiteStep::Refused(Refusal::NeedsEnd));
    assert_eq!(done(begin(hour)).state, SiteState::Expired);
    let site = done(db.finish_publish(id, &draft(2), &USAGE, &ctx(NOW + HOUR)));
    assert_eq!((site.state, site.grace_from), (SiteState::Published, None));
}

#[test]
fn an_account_knows_what_it_uses() {
    let scene = Scene::new();
    let alice = scene.alice.user_id();
    let used = || scene.db.hosting_usage(alice).unwrap();
    assert_eq!(used(), HostingUsage::default());
    let id = scene.published("garden", Preset::Week);
    let _other = scene.published("shed", Preset::Week);
    let _empty = scene.new_site("empty");
    let _site = done(
        scene
            .db
            .start_version(id, &draft(50), &scene.alice, &ctx(NOW)),
    );
    let huge = SiteUsage {
        bytes: 70,
        files: 5,
        folders: 7,
    };
    assert!(
        scene
            .db
            .note_draft_usage(id, &draft(50), &huge, NOW + 1)
            .unwrap()
    );
    assert_eq!(scene.site(id).version.unwrap().updated_at, NOW + 1);
    assert_eq!(
        used(),
        HostingUsage {
            sites: 3,
            drafts: 1,
            usage: SiteUsage {
                bytes: 2070,
                files: 11,
                folders: 11,
            },
        }
    );
    let bob = scene.bob.user_id();
    assert_eq!(
        scene.db.hosting_usage(bob).unwrap(),
        HostingUsage::default()
    );
    assert_eq!((stored(5), stored(u64::MAX)), (5, i64::MAX));
}

/// (writes, answers) of the steps: a pass over the routes follows each that says whether a site is served.
#[test]
fn the_routes_hear_of_every_answer_about_a_state() {
    let scene = Scene::new();
    let db = &scene.db;
    let told = |step: &dyn Fn() -> Result<SiteStep, DbError>| {
        let before = served();
        let _step = step().unwrap();
        let now = served();
        (
            now.writes.wrapping_sub(before.writes),
            now.answers.wrapping_sub(before.answers),
        )
    };
    let id = scene.published("garden", Preset::Week);
    let (alice, bob) = (&scene.alice, &scene.bob);
    let one = draft(90);
    let day = Lifetime::Preset(Preset::Day);
    let now = ctx(NOW);
    assert_eq!(told(&|| db.start_version(id, &one, alice, &now)), (0, 0));
    assert_eq!(
        told(&|| db.begin_publish(id, &one, None, alice, &now)),
        (0, 0)
    );
    assert_eq!(told(&|| db.fail_publish(id, &one, &now)), (0, 0));
    assert_eq!(
        told(&|| db.begin_publish(id, &one, None, alice, &now)),
        (0, 0)
    );
    assert_eq!(
        told(&|| db.finish_publish(id, &one, &USAGE, &dry(NOW))),
        (0, 0)
    );
    assert_eq!(told(&|| db.finish_publish(id, &one, &USAGE, &now)), (1, 1));
    assert_eq!(told(&|| db.finish_publish(id, &one, &USAGE, &now)), (0, 0));
    assert_eq!(told(&|| db.finish_publish(99, &one, &USAGE, &now)), (0, 1));
    assert_eq!(
        told(&|| db.take_site_down(id, Whose::Everybody, &dry(NOW))),
        (0, 0)
    );
    assert_eq!(
        told(&|| db.take_site_down(id, Whose::Everybody, &now)),
        (1, 1)
    );
    assert_eq!(
        told(&|| db.take_site_down(id, Whose::Everybody, &now)),
        (0, 1)
    );
    assert_eq!(
        told(&|| db.take_site_down(99, Whose::Everybody, &now)),
        (0, 1)
    );
    assert_eq!(told(&|| db.put_site_up(id, alice, &now)), (1, 1));
    assert_eq!(told(&|| db.put_site_up(id, alice, &now)), (0, 1));
    assert_eq!(told(&|| db.put_site_up(id, bob, &now)), (0, 1));
    assert_eq!(told(&|| db.set_lifetime(id, day, alice, &now)), (1, 1));
    assert_eq!(told(&|| db.set_lifetime(id, day, alice, &now)), (0, 1));
    assert_eq!(told(&|| db.set_lifetime(id, day, bob, &now)), (0, 1));
    let before = served().writes;
    assert_eq!(scene.settle(NOW + DAY), (1, 0));
    assert_eq!(served().writes.wrapping_sub(before), 1);
}

/// A token without the scope and a disabled account cannot touch a site.
#[test]
fn the_right_to_host_is_asked_for_every_time() {
    let scene = Scene::new();
    let id = scene.published("garden", Preset::Week);
    let none = Scopes::parse(["sites:read"]).unwrap();
    let token = SiteOwner::Token {
        user_id: scene.alice.user_id(),
        scopes: &none,
    };
    let start = |host| scene.db.start_version(id, &draft(5), host, &ctx(NOW));
    assert!(matches!(start(&token), Ok(SiteStep::Denied(_))));
    scene.alice(AccountState::Disabled);
    assert!(matches!(
        start(&scene.alice),
        Err(DbError::AccountDisabled(_))
    ));
}

/// #49, V1: somebody looks at a site, its owner deletes it, and another account gets the free name and publishes. What
/// the first one still sends is about the old site.
#[test]
fn a_late_deletion_does_not_hit_the_next_site_of_the_name() {
    let scene = Scene::new();
    let db = &scene.db;
    let old = scene.new_site("garden");
    let seen = scene.site(old).etag();
    let _site = scene.delete(old, NOW);
    let SiteCreation::Created { site, .. } = scene.make("garden", &scene.bob, NOW) else {
        panic!("the name is free");
    };
    assert_ne!(site.etag(), seen, "the same but for its id and its owner");
    for whose in [
        Whose::Account(scene.alice.user_id()),
        Whose::Account(scene.bob.user_id()),
        Whose::Everybody,
    ] {
        let late = db.delete_site(old, whose, &ctx(NOW)).unwrap();
        assert_eq!(late, SiteStep::NotFound);
    }
    let alice = Whose::Account(scene.alice.user_id());
    let foreign = db.delete_site(site.id, alice, &ctx(NOW)).unwrap();
    assert_eq!(foreign, SiteStep::NotFound);
    assert_eq!(
        db.site_by_id(site.id, Whose::Everybody).unwrap(),
        Some(*site)
    );
}

/// Every write that somebody asks for compares the tag in its transaction.
#[test]
fn a_site_that_changed_meanwhile_is_not_written() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.published("garden", Preset::Week);
    let mine = Whose::Account(scene.alice.user_id());
    let condition = |etag: &str| Preconditions {
        if_match: Some(stuffcloud_core::etag::Condition::parse(&format!("\"{etag}\"")).unwrap()),
        if_none_match: None,
    };
    let stale = condition(&scene.site(id).etag());
    let _site = done(db.start_version(id, &draft(8), &scene.alice, &ctx(NOW + 1)));
    let current = scene.site(id);
    let target = SiteTarget {
        id,
        preconditions: Some(&stale),
    };
    let day = Lifetime::Preset(Preset::Day);
    let (alice, now) = (&scene.alice, &ctx(NOW + 2));
    for step in [
        db.start_version(target, &draft(9), alice, now),
        db.begin_publish(target, &draft(8), Some(day), alice, now),
        db.drop_version(target, &draft(8), mine, now),
        db.change_visibility(target, alice, Visibility::Internal, now),
        db.set_lifetime(target, day, alice, now),
        db.take_site_down(target, mine, now),
        db.put_site_up(target, alice, now),
        db.delete_site(target, mine, now),
    ] {
        assert_eq!(step.unwrap(), SiteStep::PreconditionFailed);
    }
    assert_eq!(scene.site(id), current);
    // A file that arrives is no such change.
    assert!(db.note_draft_usage(id, &draft(8), &USAGE, NOW + 9).unwrap());
    assert_eq!(scene.site(id).etag(), current.etag());
    let fresh = condition(&current.etag());
    let target = SiteTarget {
        id,
        preconditions: Some(&fresh),
    };
    let down = done(db.take_site_down(target, mine, now));
    assert_ne!(down.etag(), current.etag());
}

/// #49, V3: whoever drops a version says which one, and the clean-up also since when nobody has used it.
#[test]
fn only_the_version_that_is_meant_is_dropped() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.new_site("garden");
    let _site = done(db.start_version(id, &draft(1), &scene.alice, &ctx(NOW)));
    let _site = done(db.drop_version(id, &draft(1), Whose::Everybody, &ctx(NOW)));
    let _site = done(db.start_version(id, &draft(2), &scene.alice, &ctx(NOW + 5)));
    let none = SiteStep::Refused(Refusal::NoVersion);
    let late = db.drop_version(id, &draft(1), Whose::Everybody, &ctx(NOW + 6));
    assert_eq!(late.unwrap(), none);
    let bob = Whose::Account(scene.bob.user_id());
    let foreign = db.drop_version(id, &draft(2), bob, &ctx(NOW + 6));
    assert_eq!(foreign.unwrap(), SiteStep::NotFound);
    let clean = |draft: &str, since| {
        db.drop_idle_version(id, draft, since, &ctx(NOW + DAY))
            .unwrap()
    };
    assert_eq!(clean(&draft(1), NOW + 5), none);
    assert_eq!(clean(&draft(2), NOW + 4), none, "used a moment later");
    assert!(scene.site(id).version.is_some());
    assert!(matches!(clean(&draft(2), NOW + 5), SiteStep::Done(..)));
    assert_eq!(scene.site(id).version, None);
}

/// #49, V4: whoever stops a publish is in the log with it, and the one who published is not said to have taken the site
/// offline.
#[test]
fn the_audit_log_has_what_happens_to_a_version() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.new_site("garden");
    let by = |actor: &str| WriteContext {
        actor: Some(actor.to_owned()),
        ..ctx(NOW)
    };
    let rows = |skip: usize| {
        let rows = db.audit_log().unwrap().into_iter();
        rows.filter(|row| row.kind == SITE_KIND)
            .skip(skip)
            .map(|row| (row.actor.unwrap_or_default(), row.action))
            .collect::<Vec<_>>()
    };
    let before = rows(0).len();
    let row = |actor: &str, action: &str| (actor.to_owned(), action.to_owned());
    let publish = |number: i64, stop: bool| {
        let draft = draft(number);
        let _site = done(db.start_version(id, &draft, &scene.alice, &by("alice")));
        let _site = done(db.begin_publish(id, &draft, WEEK, &scene.alice, &by("alice")));
        if stop {
            let _site = done(db.take_site_down(id, Whose::Everybody, &by("mod")));
        }
        // The app finishes it by itself, for whoever began it.
        done(db.finish_publish(id, &draft, &USAGE, &ctx(NOW))).state
    };
    // The first version, and a later one of a site that is online.
    assert_eq!(publish(1, true), SiteState::Unpublished);
    let stopped = [
        row("mod", SITE_UNPUBLISHED),
        row("alice", SITE_VERSION_STORED),
    ];
    assert_eq!(rows(before), stopped);
    assert_eq!(publish(2, false), SiteState::Published);
    assert_eq!(rows(before + 2), [row("alice", SITE_PUBLISHED)]);
    assert_eq!(publish(3, true), SiteState::Unpublished);
    assert_eq!(rows(before + 3), stopped);
    let _site = done(db.start_version(id, &draft(4), &scene.alice, &by("alice")));
    let _site = done(db.drop_version(id, &draft(4), Whose::Everybody, &by("mod")));
    assert_eq!(rows(before + 5), [row("mod", SITE_VERSION_DROPPED)]);
    // Who began a publish that failed is forgotten, and the next one has its own.
    let begun_by = || {
        let conn = db.lock().unwrap();
        let read = |row: &rusqlite::Row<'_>| row.get::<_, Option<String>>(0);
        conn.query_row("SELECT publish_actor FROM site_drafts", [], read)
            .unwrap()
    };
    let five = draft(5);
    let _site = done(db.start_version(id, &five, &scene.alice, &by("alice")));
    assert_eq!(begun_by(), None);
    let _site = done(db.begin_publish(id, &five, WEEK, &scene.alice, &by("alice")));
    assert_eq!(begun_by().as_deref(), Some("alice"));
    let _site = done(db.fail_publish(id, &five, &ctx(NOW)));
    assert_eq!(begun_by(), None);
    let _site = done(db.begin_publish(id, &five, WEEK, &scene.alice, &by("token")));
    let _site = done(db.finish_publish(id, &five, &USAGE, &ctx(NOW)));
    assert_eq!(rows(before + 6), [row("token", SITE_PUBLISHED)]);
}

/// Review of #500: a zone whose row cannot be read keeps its own sites, and those of the other zones are deleted.
#[test]
fn a_zone_that_cannot_be_read_holds_up_no_other_site() {
    let scene = Scene::new();
    let _written = scene
        .db
        .put_zone(
            &Domain::parse("example.net").unwrap(),
            &Zone::default(),
            None,
            &Preconditions::default(),
            &ctx(NOW),
        )
        .unwrap();
    let ids: Vec<i64> = ["one", "two", "three"]
        .into_iter()
        .map(|name| scene.published(name, Preset::Day))
        .collect();
    let set = |assignments: &str| {
        let conn = scene.db.lock().unwrap();
        conn.execute_batch(&format!(
            "PRAGMA ignore_check_constraints = ON; {assignments}; PRAGMA ignore_check_constraints = OFF;"
        ))
        .unwrap();
    };
    // The last one is in the other zone.
    set(&format!(
        "UPDATE sites SET zone_id = (SELECT id FROM zones WHERE dns_name = 'example.net') WHERE id = {}",
        ids[2]
    ));
    let end = NOW + DAY;
    let settle = |now| scene.db.settle_sites(now, limit(9)).unwrap();
    assert_eq!(settle(end).ended, 3);
    let mut now = end;
    while now < end + GRACE - HOUR {
        now += HOUR;
        assert_eq!(settle(now), Settled::default());
    }
    set("UPDATE zones SET hosting_roles = 'later' WHERE dns_name = 'example.org'");
    let kept = |deleted| Settled {
        deleted,
        unreadable: vec![ids[0], ids[1]],
        ..Settled::default()
    };
    assert_eq!(settle(end + GRACE), kept(1));
    assert_eq!(settle(end + GRACE), kept(0));
    set("UPDATE zones SET hosting_roles = 'user' WHERE dns_name = 'example.org'");
    assert_eq!(settle(end + GRACE).deleted, 2);
}

/// Decided in ADR 0056 (#49, K1): who may not host any more cannot extend a site either, so it is kept as with a disabled
/// zone. With the right back its time starts anew.
#[test]
fn a_site_is_kept_while_its_owner_may_not_host() {
    let hosting = |roles: &[Role], accounts: Option<&[&str]>| Zone {
        hosting_roles: roles.to_vec(),
        hosting_accounts: accounts
            .map(|list| list.iter().map(|login| (*login).to_owned()).collect()),
        ..Zone::default()
    };
    let everybody = hosting(&[Role::User, Role::Moderator, Role::Admin], None);
    let set_zone = |scene: &Scene, zone: &Zone| {
        let none = Preconditions::default();
        let _written = scene
            .db
            .put_zone(&org(), zone, None, &none, &ctx(NOW))
            .unwrap();
    };
    let set_role = |scene: &Scene, role| {
        let spec = AdminAccountSpec {
            role,
            state: AccountState::Active,
        };
        let login = Login::parse("alice").unwrap();
        let none = Preconditions::default();
        let _written = scene
            .db
            .put_person(&login, spec, None, &none, &ctx(NOW))
            .unwrap();
    };
    let staff = hosting(&[Role::Moderator, Role::Admin], None);
    let listed = hosting(&[Role::User], Some(&["alice"]));
    let unlisted = hosting(&[Role::User], Some(&["bob"]));
    // The zone without the right, and the zone that gives it back; without one the role of alice does.
    for (without, back) in [
        (&staff, Some(&everybody)),
        (&unlisted, Some(&listed)),
        (&staff, None),
    ] {
        let scene = Scene::new();
        let id = scene.published("garden", Preset::Day);
        let forever = scene.published("shed", Preset::Permanent);
        let SiteCreation::Created { site: other, .. } = scene.make("pond", &scene.bob, NOW) else {
            panic!("the site was refused");
        };
        set_zone(&scene, without);
        let end = NOW + DAY;
        assert_eq!(scene.settle(end), (1, 0), "the end comes all the same");
        let long = end + GRACE + 2 * HOUR;
        scene.settle_through(end, long);
        assert_eq!(scene.state(id), SiteState::Expired);
        match back {
            Some(zone) => set_zone(&scene, zone),
            None => set_role(&scene, Role::Moderator),
        }
        scene.settle_through(long, long + GRACE - 1);
        assert_eq!(scene.state(id), SiteState::Expired);
        assert_eq!(scene.settle(long + GRACE), (0, 1));
        assert_eq!(scene.state(forever), SiteState::Published);
        // Bob may have lost the right too, which changes nothing else (ADR 0078).
        let pond = Site {
            hosting_lost: None,
            blocked_at: None,
            ..scene.site(other.id)
        };
        assert_eq!(pond, *other);
    }
}

/// The same for the role of a service account.
#[test]
fn a_service_account_that_may_host_again_has_its_whole_grace() {
    let scene = Scene::new();
    let login = Login::parse("deploy").unwrap();
    let role = |role| {
        let none = Preconditions::default();
        let _written = scene
            .db
            .put_service_account(&login, role, &none, &ctx(NOW))
            .unwrap();
    };
    role(Role::User);
    let user_id = scene.db.service_account(&login).unwrap().unwrap().id;
    let scopes = Scopes::parse(["sites:write"]).unwrap();
    let deploy = SiteOwner::Token {
        user_id,
        scopes: &scopes,
    };
    let SiteCreation::Created { site, .. } = scene.make("garden", &deploy, NOW) else {
        panic!("the site was refused");
    };
    let day = Some(Lifetime::Preset(Preset::Day));
    let _site = done(
        scene
            .db
            .start_version(site.id, &draft(1), &deploy, &ctx(NOW)),
    );
    let _site = done(
        scene
            .db
            .begin_publish(site.id, &draft(1), day, &deploy, &ctx(NOW)),
    );
    let _site = done(
        scene
            .db
            .finish_publish(site.id, &draft(1), &USAGE, &ctx(NOW)),
    );
    let end = NOW + DAY;
    scene.settle_through(end, end + 3 * HOUR);
    let before = scene.site(site.id).grace_from.unwrap();
    role(Role::Moderator);
    assert_eq!(scene.site(site.id).grace_from, Some(before + 3 * HOUR));
    // It has no sessions, and its sites are deleted like those of a person.
    let next = end + 3 * HOUR + GRACE;
    scene.settle_through(end + 3 * HOUR, next - 1);
    assert_eq!(scene.settle(next), (0, 1));
}

/// Sites that are kept for good fill no pass: those behind them have their turn.
#[test]
fn sites_that_are_kept_hold_up_no_other() {
    let scene = Scene::new();
    for number in 0..5 {
        let _id = scene.published(&format!("site-{number}"), Preset::Day);
    }
    let SiteCreation::Created { site, .. } = scene.make("pond", &scene.bob, NOW) else {
        panic!("the site was refused");
    };
    let bob = &scene.bob;
    let day = Some(Lifetime::Preset(Preset::Day));
    let _site = done(scene.db.start_version(site.id, &draft(99), bob, &ctx(NOW)));
    let _site = done(
        scene
            .db
            .begin_publish(site.id, &draft(99), day, bob, &ctx(NOW)),
    );
    let _site = done(
        scene
            .db
            .finish_publish(site.id, &draft(99), &USAGE, &ctx(NOW)),
    );
    let zone = Zone {
        hosting_accounts: Some(vec!["bob".to_owned()]),
        ..Zone::default()
    };
    let none = Preconditions::default();
    let _written = scene
        .db
        .put_zone(&org(), &zone, None, &none, &ctx(NOW))
        .unwrap();
    let end = NOW + DAY;
    scene.settle_through(end, end + GRACE - HOUR);
    let settled = scene.db.settle_sites(end + GRACE, limit(2)).unwrap();
    assert_eq!((settled.deleted, settled.more), (1, false));
    assert_eq!(
        scene.db.site_by_id(site.id, Whose::Everybody).unwrap(),
        None
    );
}

/// #49, K2: a row that this build cannot read is left out and named, whichever step meets it.
#[test]
fn a_row_that_cannot_be_read_holds_up_no_other_site() {
    let scene = Scene::new();
    let ids: Vec<i64> = ["one", "two", "three"]
        .into_iter()
        .map(|name| scene.published(name, Preset::Day))
        .collect();
    let set = |state: &str| {
        let conn = scene.db.lock().unwrap();
        conn.execute_batch(&format!(
            "PRAGMA ignore_check_constraints = ON; UPDATE sites SET state = '{state}' WHERE id = {};
             PRAGMA ignore_check_constraints = OFF;",
            ids[0]
        ))
        .unwrap();
    };
    let settle = |now| scene.db.settle_sites(now, limit(1)).unwrap();
    let left_out = |ended, deleted, more| Settled {
        ended,
        deleted,
        more,
        unreadable: vec![ids[0]],
        ..Settled::default()
    };
    set("later");
    let end = NOW + DAY;
    assert_eq!(settle(end), left_out(1, 0, true));
    assert_eq!(settle(end), left_out(1, 0, true));
    assert_eq!(settle(end), left_out(0, 0, false));
    set("published");
    assert_eq!(settle(end).ended, 1);
    let mut now = end;
    while now < end + GRACE - HOUR {
        now += HOUR;
        assert_eq!(settle(now), Settled::default());
    }
    set("later");
    assert_eq!(settle(end + GRACE), left_out(0, 1, true));
    assert_eq!(settle(end + GRACE), left_out(0, 1, true));
    assert_eq!(settle(end + GRACE), left_out(0, 0, false));

    set("published");
    let _site = done(scene.db.set_lifetime(
        ids[0],
        Lifetime::Preset(Preset::Permanent),
        &scene.alice,
        &ctx(NOW),
    ));
    let _site = done(
        scene
            .db
            .start_version(ids[0], &draft(7), &scene.alice, &ctx(NOW)),
    );
    let _site = done(
        scene
            .db
            .begin_publish(ids[0], &draft(7), None, &scene.alice, &ctx(NOW)),
    );
    set("later");
    let named = SiteBatch {
        sites: Vec::new(),
        unreadable: vec![ids[0]],
    };
    assert_eq!(scene.db.publishes_to_finish(0, limit(9)).unwrap(), named);
    assert_eq!(scene.db.sites_with_drafts(0, limit(9)).unwrap(), named);
    assert_eq!(named.last(), Some(ids[0]));
    assert_eq!(SiteBatch::default().last(), None);
}

/// A pass that has done its share looks no further: the row after its last site is one of the next pass.
#[test]
fn a_pass_ends_with_its_last_site() {
    let scene = Scene::new();
    let _readable = scene.published("one", Preset::Day);
    let broken = scene.published("two", Preset::Day);
    let set = |state: &str| {
        let conn = scene.db.lock().unwrap();
        conn.execute_batch(&format!(
            "PRAGMA ignore_check_constraints = ON; UPDATE sites SET state = '{state}' WHERE id = {broken};
             PRAGMA ignore_check_constraints = OFF;"
        ))
        .unwrap();
    };
    let settle = |now| scene.db.settle_sites(now, limit(1)).unwrap();
    let one = |ended, deleted| Settled {
        ended,
        deleted,
        more: true,
        ..Settled::default()
    };
    let named = Settled {
        unreadable: vec![broken],
        ..Settled::default()
    };
    let end = NOW + DAY;
    set("later");
    assert_eq!(settle(end), one(1, 0));
    assert_eq!(settle(end), named);
    set("published");
    assert_eq!(settle(end), one(1, 0));
    let mut now = end;
    while now < end + GRACE - HOUR {
        now += HOUR;
        assert_eq!(settle(now), Settled::default());
    }
    set("later");
    assert_eq!(settle(end + GRACE), one(0, 1));
    assert_eq!(settle(end + GRACE), named);
}

/// A loop over the batches ends when one does not bring it further.
#[test]
fn only_a_higher_id_moves_on() {
    assert!(!moves_on(5, 4));
    assert!(!moves_on(5, 5));
    assert!(moves_on(5, 6));
}

/// The marks that say into which drafts an archive is unpacked.
fn marks(db: &Database) -> i64 {
    db.lock()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM instance_state WHERE name LIKE 'site_archive:%'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn an_archive_is_a_version_when_it_is_whole() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.new_site("garden");
    let one = draft(1);
    let start = |host, ctx: &WriteContext| db.start_filling(id, &one, host, ctx);
    assert_eq!(start(&scene.bob, &ctx(NOW)).unwrap(), SiteStep::NotFound);
    let _site = done(start(&scene.alice, &dry(NOW)));
    assert_eq!((scene.site(id).version, marks(db)), (None, 0));
    let started = done(start(&scene.alice, &ctx(NOW)));
    let stage = |site: &Site| site.version.as_ref().map(|version| version.stage);
    assert_eq!(stage(&started), Some(Version::Filling));
    assert_eq!(scene.site(id), started);
    let again = start(&scene.alice, &ctx(NOW)).unwrap();
    assert_eq!(again, SiteStep::Refused(Refusal::VersionExists));
    let publish = db.begin_publish(id, &one, WEEK, &scene.alice, &ctx(NOW));
    assert_eq!(publish.unwrap(), SiteStep::Refused(Refusal::Filling));

    // Another draft, and a site that is not there.
    for end in [Database::finish_filling, Database::fail_filling] {
        let none = SiteStep::Refused(Refusal::NoVersion);
        assert_eq!(end(db, id, &draft(2), &ctx(NOW)).unwrap(), none);
        assert_eq!(end(db, 99, &one, &ctx(NOW)).unwrap(), SiteStep::NotFound);
    }
    let whole = done(db.finish_filling(id, &one, &ctx(NOW + 1)));
    assert_eq!((stage(&whole), marks(db)), (Some(Version::Draft), 0));
    assert_ne!(whole.etag(), started.etag());
    // It is a version like any other now.
    let late = db.fail_filling(id, &one, &ctx(NOW)).unwrap();
    assert_eq!(late, SiteStep::Refused(Refusal::NoVersion));
    let _site = done(db.begin_publish(id, &one, WEEK, &scene.alice, &ctx(NOW)));
}

#[test]
fn an_archive_that_is_not_whole_leaves_only_its_draft_to_the_clean_up() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.published("garden", Preset::Week);
    let before = scene.site(id);
    let actions = || scene.audit(0).len();
    let rows = actions();
    let _site = done(db.start_filling(id, &draft(5), &scene.alice, &ctx(NOW)));
    let after = Site {
        updated_at: NOW + 1,
        ..before
    };
    assert_eq!(done(db.fail_filling(id, &draft(5), &ctx(NOW + 1))), after);
    assert_eq!((marks(db), actions()), (0, rows));
    let left = || -> Vec<String> {
        let removals = db.site_removals(0, 9).unwrap();
        assert!(removals.iter().all(|removal| removal.site.is_none()));
        removals
            .into_iter()
            .filter_map(|entry| entry.draft)
            .collect()
    };
    assert_eq!(left(), [draft(5)]);

    // Its owner drops it, or deletes the whole site: no mark stays.
    let mine = Whose::Account(scene.alice.user_id());
    let _site = done(db.start_filling(id, &draft(6), &scene.alice, &ctx(NOW)));
    let _site = done(db.drop_version(id, &draft(6), mine, &ctx(NOW)));
    assert_eq!((marks(db), left()), (0, vec![draft(5), draft(6)]));
    let other = scene.new_site("other");
    let _site = done(db.start_filling(other, &draft(7), &scene.alice, &ctx(NOW)));
    let _site = scene.delete(other, NOW);
    assert_eq!((marks(db), left().len()), (0, 3));
}

#[test]
fn archives_that_were_cut_off_are_found_again() {
    let scene = Scene::new();
    let db = &scene.db;
    let sites = ["one", "two", "three"].map(|name| scene.new_site(name));
    let found = |after| -> Vec<i64> {
        let batch = db.sites_being_filled(after, limit(9)).unwrap();
        batch.sites.iter().map(|site| site.id).collect()
    };
    assert_eq!(found(0), Vec::<i64>::new());
    let _site = done(db.start_filling(sites[0], &draft(1), &scene.alice, &ctx(NOW)));
    let _site = done(db.start_version(sites[1], &draft(2), &scene.alice, &ctx(NOW)));
    let _site = done(db.start_filling(sites[2], &draft(3), &scene.alice, &ctx(NOW)));
    assert_eq!(found(0), [sites[0], sites[2]]);
    assert_eq!(found(sites[0]), [sites[2]]);
    assert_eq!(db.sites_being_filled(0, limit(1)).unwrap().sites.len(), 1);
}
