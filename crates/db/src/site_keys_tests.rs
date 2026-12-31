//! Tests of [`crate::site_keys`], and of what a key does in [`crate::site_life`], [`crate::site_files`] and [`crate::routes`].

use std::sync::{Arc, Barrier};

use proptest::prelude::*;
use stuffcloud_core::body::canonical;
use stuffcloud_core::hosting::HostingDenial;
use stuffcloud_core::lifetime::{Lifetime, LifetimeError, Preset};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::site_report::{Reason, Report, ReportId};
use stuffcloud_core::site_request::SiteQuery;
use stuffcloud_core::site_state::{Refusal, SiteState};
use stuffcloud_core::site_text::{PageForm, TextFileRecord, TextRecord};
use stuffcloud_core::subdomain::Subdomain;
use stuffcloud_core::zone::Zone;

use super::*;
use crate::tests::database_proptest;
use crate::{
    CaseStep, Change, Credential, CredentialKind, NameRelease, NameReleased, NewText,
    Preconditions, Site, SiteHolder, SiteOwner, SiteStep, SiteUsage, TextStart, UploadRequest,
    UploadRoom, Whose, edit_links::edit_link_actor,
};

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
const MB: u64 = 1_000_000;
const APP: &str = "app.example.com";
const USAGE: SiteUsage = SiteUsage {
    bytes: 1000,
    files: 3,
    folders: 2,
};

fn ctx(now: i64) -> WriteContext {
    WriteContext {
        now,
        actor: Some(ANONYMOUS_ACTOR.to_owned()),
        dry_run: false,
    }
}

fn dry(now: i64) -> WriteContext {
    WriteContext {
        dry_run: true,
        ..ctx(now)
    }
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

fn draft(number: i64) -> String {
    format!("{number:032x}")
}

fn hash(number: u8) -> TokenHash {
    crate::token_hash(&stuffcloud_core::token::Token::from_bytes([number; 32]))
}

fn at_most(number: u32) -> NonZeroU32 {
    NonZeroU32::new(number).unwrap()
}

fn done(step: Result<SiteStep, DbError>) -> Site {
    match step.unwrap() {
        SiteStep::Done(Change::Updated, site) => *site,
        other => panic!("{other:?}"),
    }
}

struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
    alice: SiteOwner<'static>,
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::tests::migrated(&dir.path().join("keys.sqlite3"));
        let alice = SiteOwner::Session {
            user_id: db
                .create_user("alice", UserKind::Person, Role::Admin, None, 1)
                .unwrap()
                .id,
        };
        let scene = Self {
            _dir: dir,
            db,
            alice,
        };
        scene.zone(true, true);
        scene
    }

    fn zone(&self, enabled: bool, anonymous_hosting: bool) {
        self.zone_named("example.org", enabled, anonymous_hosting);
    }

    fn zone_named(&self, domain: &str, enabled: bool, anonymous_hosting: bool) {
        let zone = Zone {
            enabled,
            anonymous_hosting,
            public_sites: true,
            ..Zone::default()
        };
        let domain = Domain::parse(domain).unwrap();
        let _written = self
            .db
            .put_zone(&domain, &zone, None, &Preconditions::default(), &ctx(NOW))
            .unwrap();
    }

    fn settings(&self, settings: &AnonymousSites) {
        let none = Preconditions::default();
        let _written = self
            .db
            .put(
                "settings",
                AnonymousSites::GROUP,
                &canonical(settings),
                &none,
                &ctx(NOW),
            )
            .unwrap();
    }

    fn create(&self, number: u8, ctx: &WriteContext) -> SiteCreation {
        let new = NewAnonymousSite {
            zone: &org(),
            draws: &[[number % 32; RANDOM_LEN]],
            app_host: APP,
            token_hash: &hash(number),
        };
        self.db.create_anonymous_site(&new, ctx).unwrap()
    }

    /// A site whose key has the hash `hash(number)`.
    fn site(&self, number: u8, now: i64) -> i64 {
        match self.create(number, &ctx(now)) {
            SiteCreation::Created { site, .. } => site.id,
            other => panic!("{other:?}"),
        }
    }

    fn of_alice(&self, name: &str, now: i64) -> i64 {
        let new = NewSite {
            zone: &org(),
            name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
            visibility: Visibility::Internal,
            app_host: APP,
        };
        let created = self.db.create_site(&new, &self.alice.into(), &ctx(now));
        match created.unwrap() {
            SiteCreation::Created { site, .. } => site.id,
            other => panic!("{other:?}"),
        }
    }

    fn begin(&self, id: i64, version: i64, lifetime: Option<Lifetime>, now: i64) -> SiteStep {
        let (key, draft) = (SiteHolder::Key(id), draft(version));
        let _site = done(self.db.start_version(id, &draft, key, &ctx(now)));
        self.db
            .begin_publish(id, &draft, lifetime, key, &ctx(now))
            .unwrap()
    }

    fn publish(&self, id: i64, version: i64, lifetime: Option<Lifetime>, now: i64) -> Site {
        let _begun = done(Ok(self.begin(id, version, lifetime, now)));
        done(
            self.db
                .finish_publish(id, &draft(version), &USAGE, &ctx(now)),
        )
    }

    fn get(&self, id: i64) -> Option<Site> {
        self.db.site_by_id(id, Whose::Everybody).unwrap()
    }

    fn routes(&self) -> usize {
        let routes = self.db.serving().unwrap().routes;
        routes.values().map(std::collections::BTreeSet::len).sum()
    }

    fn reserve<'o>(
        &self,
        id: i64,
        version: i64,
        holder: impl Into<SiteHolder<'o>>,
        bytes: u64,
    ) -> UploadRoom {
        let request = UploadRequest {
            site: id,
            draft: &draft(version),
            filling: false,
            needs: SiteUsage {
                bytes,
                ..SiteUsage::default()
            },
            now: NOW,
        };
        self.db.reserve_upload(&request, holder).unwrap()
    }

    fn drafts_deleted(&self, now: i64) -> usize {
        let deleted = self.db.delete_anonymous_drafts(0, at_most(100), now);
        deleted.unwrap().deleted
    }

    fn settle(&self, now: i64) -> (usize, usize) {
        let settled = self.db.settle_sites(now, at_most(100)).unwrap();
        (settled.ended, settled.deleted)
    }
}

#[test]
fn a_site_comes_with_its_key() {
    let scene = Scene::new();
    let db = &scene.db;
    let dry = WriteContext {
        dry_run: true,
        ..ctx(NOW)
    };
    let before = db.audit_log().unwrap().len();
    assert!(matches!(
        scene.create(1, &dry),
        SiteCreation::Created { .. }
    ));
    assert_eq!(db.find_site_key(&hash(1)).unwrap(), None);
    assert_eq!(db.audit_log().unwrap().len(), before);

    let one = scene.site(1, NOW);
    let two = scene.site(2, NOW);
    assert_eq!(db.find_site_key(&hash(1)).unwrap(), Some(one));
    assert_eq!(db.find_site_key(&hash(2)).unwrap(), Some(two));
    assert_eq!(db.find_site_key(&hash(3)).unwrap(), None);
    let site = scene.get(one).unwrap();
    assert_eq!(site.owner_id, None);
    assert_eq!(site.visibility, Visibility::Internal);
    assert!(!site.chosen);
    let log = db.audit_log().unwrap();
    let last = log.last().unwrap();
    assert_eq!(last.actor.as_deref(), Some("anonymous"));
    assert_eq!(
        (last.action.as_str(), last.key.as_str()),
        ("created", &*two.to_string())
    );
    assert_eq!(site_key_actor(one), format!("site:{one}/key"));
    assert_ne!(site_key_actor(one), edit_link_actor(one));

    // The key goes with the site.
    let step = db.delete_site(one, Whose::Keyed(one), &ctx(NOW)).unwrap();
    assert!(matches!(step, SiteStep::Done(Change::Deleted, _)));
    assert_eq!(db.find_site_key(&hash(1)).unwrap(), None);
    assert_eq!(db.find_site_key(&hash(2)).unwrap(), Some(two));
}

#[test]
fn the_table_has_whole_hashes_that_are_there_once() {
    let scene = Scene::new();
    let (one, two) = (scene.site(1, NOW), scene.of_alice("garden", NOW));
    let insert = |site: i64, hash: &[u8]| {
        scene.db.lock().unwrap().execute(
            "INSERT INTO site_keys (site_id, token_hash, created_at) VALUES (?1, ?2, 1)",
            params![site, hash],
        )
    };
    assert!(insert(two, &[9; 31]).is_err());
    assert!(insert(two, &hash(1)[..]).is_err());
    assert!(insert(one, &hash(9)[..]).is_err());
    // Nothing writes this, and if anything did, the key would still open no site of an account.
    assert!(insert(two, &hash(9)[..]).is_ok());
    assert_eq!(scene.db.find_site_key(&hash(9)).unwrap(), None);
}

#[test]
fn every_refusal_of_a_new_site_is_an_outcome_and_leaves_nothing() {
    let scene = Scene::new();
    let nowhere = NewAnonymousSite {
        zone: &Domain::parse("example.net").unwrap(),
        draws: &[[1; RANDOM_LEN]],
        app_host: APP,
        token_hash: &hash(1),
    };
    let refused = |new: &NewAnonymousSite<'_>| scene.db.create_anonymous_site(new, &ctx(NOW));
    assert_eq!(refused(&nowhere).unwrap(), SiteCreation::UnknownZone);
    let undrawn = NewAnonymousSite {
        zone: &org(),
        draws: &[],
        ..nowhere
    };
    assert_eq!(refused(&undrawn).unwrap(), SiteCreation::NoFreeDraw);
    for (enabled, anonymous, denial) in [
        (true, false, HostingDenial::AnonymousNotAllowed),
        (false, true, HostingDenial::ZoneDisabled),
    ] {
        scene.zone(enabled, anonymous);
        assert_eq!(scene.create(1, &ctx(NOW)), SiteCreation::Refused(denial));
    }
    assert_eq!(scene.db.find_site_key(&hash(1)).unwrap(), None);
}

#[test]
fn all_of_them_share_a_number_that_accounts_have_nothing_to_do_with() {
    let scene = Scene::new();
    scene.settings(&AnonymousSites {
        sites: 2,
        ..AnonymousSites::default()
    });
    let _garden = scene.of_alice("garden", NOW);
    let first = scene.site(1, NOW);
    let second = scene.site(2, NOW);
    assert_eq!(
        scene.create(3, &ctx(NOW)),
        SiteCreation::TooManyAnonymous(2)
    );
    let _pond = scene.of_alice("pond", NOW);
    // A published one counts too, and one that is gone does not.
    let _site = scene.publish(second, 1, None, NOW);
    assert_eq!(
        scene.create(3, &ctx(NOW)),
        SiteCreation::TooManyAnonymous(2)
    );
    let _gone = scene.db.delete_site(first, Whose::Keyed(first), &ctx(NOW));
    let _third = scene.site(3, NOW);
}

/// One report about the site `name` of the zone `example.org`.
fn report(scene: &Scene, number: i64, name: &str) {
    let about = Report {
        host: format!("{name}.example.org"),
        reason: Reason::Phishing,
        note: String::new(),
        at: NOW,
    };
    let id = ReportId::from_bytes(i128::from(number).to_be_bytes());
    let _taken = scene.db.take_report(id, &about, NOW).unwrap();
}

/// To make a site, report it, delete it and begin again fills the list of the moderators no further than the limit.
#[test]
fn a_reported_site_keeps_its_place_after_its_deletion() {
    let scene = Scene::new();
    let db = &scene.db;
    let at_most = |sites| {
        scene.settings(&AnonymousSites {
            sites,
            ..AnonymousSites::default()
        });
    };
    // Whether there is room for one more, at a time.
    let taken = |taken: u32, now: i64| {
        at_most(taken.max(1));
        let full = SiteCreation::TooManyAnonymous(taken);
        assert_eq!(scene.create(31, &dry(now)) == full, taken > 0, "{taken}");
        at_most(taken + 1);
        let room = scene.create(31, &dry(now));
        assert!(matches!(room, SiteCreation::Created { .. }), "{room:?}");
        at_most(10);
    };
    let none = Preconditions::default();
    at_most(10);
    let handle = |case, block| {
        let handled = db.handle_case(case, &none, (block, ""), &ctx(NOW)).unwrap();
        assert!(matches!(handled, CaseStep::Done(_)), "{handled:?}");
    };
    let delete = |id| {
        let step = db.delete_site(id, Whose::Everybody, &ctx(NOW)).unwrap();
        assert!(
            matches!(step, SiteStep::Done(Change::Deleted, _)),
            "{step:?}"
        );
    };

    // Sites of accounts are none of these, blocked and reported or not.
    for (number, name, case) in [(101, "blocked", 1), (102, "reported", 2)] {
        let id = scene.of_alice(name, NOW);
        report(&scene, number, name);
        if name == "blocked" {
            handle(case, true);
        }
        delete(id);
    }
    taken(0, NOW);

    // While it is there it counts once, reported or not.
    let one = scene.site(1, NOW);
    let first = scene.get(one).unwrap().name;
    report(&scene, 1, &first);
    report(&scene, 2, &first);
    taken(1, NOW);
    // Its name and its case are one place.
    delete(one);
    taken(1, NOW);
    // The name can be had again, and the case is still open.
    let held = 90 * DAY;
    taken(1, NOW + held);
    // The case is dealt with, and the name is still held.
    handle(3, false);
    taken(1, NOW + held - 1);
    taken(0, NOW + held);

    // One that was blocked.
    let two = scene.site(2, NOW);
    let second = scene.get(two).unwrap().name;
    report(&scene, 3, &second);
    handle(4, true);
    taken(2, NOW);
    delete(two);
    taken(2, NOW);
    // One without a report is gone at once.
    let three = scene.site(3, NOW);
    taken(3, NOW);
    delete(three);
    taken(2, NOW);
    // An admin gives the names back.
    for name in [&first, &second] {
        let release = NameRelease {
            zone: &org(),
            name,
            app_host: APP,
            former_app: false,
        };
        let released = db.release_name(&release, &ctx(NOW)).unwrap();
        assert!(
            matches!(released, NameReleased::Released(_)),
            "{released:?}"
        );
    }
    taken(0, NOW);
}

/// The place is taken in the transaction that counts.
#[test]
fn two_at_once_do_not_both_get_the_last_place() {
    for _round in 0..10 {
        let scene = Scene::new();
        scene.settings(&AnonymousSites {
            sites: 2,
            ..AnonymousSites::default()
        });
        let _first = scene.site(1, NOW);
        let scene = Arc::new(scene);
        let start = Arc::new(Barrier::new(2));
        let threads = [2, 3].map(|number| {
            let (scene, start) = (Arc::clone(&scene), Arc::clone(&start));
            std::thread::spawn(move || {
                let _leader = start.wait();
                matches!(
                    scene.create(number, &ctx(NOW)),
                    SiteCreation::Created { .. }
                )
            })
        });
        let made = threads.map(|thread| thread.join().unwrap());
        assert_eq!(made.iter().filter(|made| **made).count(), 1);
    }
}

#[test]
fn all_of_them_share_the_storage() {
    let scene = Scene::new();
    scene.settings(&AnonymousSites {
        storage_megabytes: 3,
        ..AnonymousSites::default()
    });
    let quotas = scene.db.quotas_for(None).unwrap();
    assert_eq!(quotas.storage_megabytes, 3);
    let (one, two, garden) = (
        scene.site(1, NOW),
        scene.site(2, NOW),
        scene.of_alice("garden", NOW),
    );
    let key = SiteHolder::Key;
    for (site, holder) in [
        (one, key(one)),
        (two, key(two)),
        (garden, (&scene.alice).into()),
    ] {
        let started = scene
            .db
            .start_version(site, &draft(site), holder, &ctx(NOW));
        let _site = done(started);
    }
    assert_eq!(
        scene.reserve(one, one, key(one), 2 * MB),
        UploadRoom::Reserved(quotas)
    );
    assert_eq!(
        scene.reserve(two, two, key(two), MB + 1),
        UploadRoom::StorageFull {
            most: 3 * MB,
            used: 2 * MB
        }
    );
    // The account has its own room, and takes none of theirs.
    assert!(matches!(
        scene.reserve(garden, garden, &scene.alice, 100 * MB),
        UploadRoom::Reserved(_)
    ));
    assert!(matches!(
        scene.reserve(two, two, key(two), MB),
        UploadRoom::Reserved(_)
    ));
    assert!(matches!(
        scene.reserve(one, one, key(one), 1),
        UploadRoom::StorageFull { .. }
    ));
    // Nor does one key open the version of the other.
    assert_eq!(scene.reserve(two, two, key(one), 1), UploadRoom::NotFound);
    assert_eq!(
        scene.reserve(garden, garden, key(garden), 1),
        UploadRoom::NotFound
    );
}

#[test]
fn a_key_does_all_that_its_own_site_needs() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.site(1, NOW);
    let (key, mine) = (SiteHolder::Key(id), Whose::Keyed(id));
    assert_eq!((key.user_id(), key.whose()), (None, mine));
    let site = scene.publish(id, 1, None, NOW);
    assert_eq!(
        (site.state, site.expires_at),
        (SiteState::Published, Some(NOW + 30 * DAY))
    );
    assert_eq!(scene.routes(), 1);
    // A version without a new end keeps the one there is.
    let site = scene.publish(id, 2, None, NOW + HOUR);
    assert_eq!(site.expires_at, Some(NOW + 30 * DAY));
    let day = Lifetime::Preset(Preset::Day);
    let site = done(db.set_lifetime(id, day, key, &ctx(NOW)));
    assert_eq!(site.expires_at, Some(NOW + DAY));
    let site = done(db.take_site_down(id, mine, &ctx(NOW)));
    assert_eq!((site.state, scene.routes()), (SiteState::Unpublished, 0));
    let site = done(db.put_site_up(id, key, &ctx(NOW)));
    assert_eq!((site.state, scene.routes()), (SiteState::Published, 1));
    let _site = done(db.start_version(id, &draft(3), key, &ctx(NOW)));
    let site = done(db.drop_version(id, &draft(3), mine, &ctx(NOW)));
    assert_eq!(site.version, None);
    let query = SiteQuery::parse(None).unwrap();
    let page = db.sites_page(mine, &query).unwrap();
    assert_eq!(page.sites, [(scene.get(id).unwrap(), None)]);
}

/// Neither a key for the site of somebody else, nor one for that of an account, nor an account for the site of a key.
#[test]
fn a_key_is_for_one_site() {
    let scene = Scene::new();
    let db = &scene.db;
    let (one, two) = (scene.site(1, NOW), scene.site(2, NOW));
    let garden = scene.of_alice("garden", NOW);
    let day = Lifetime::Preset(Preset::Day);
    let query = SiteQuery::parse(None).unwrap();
    for (site, holder) in [
        (two, SiteHolder::Key(one)),
        (garden, SiteHolder::Key(one)),
        (garden, SiteHolder::Key(garden)),
        (one, (&scene.alice).into()),
    ] {
        let whose = holder.whose();
        for step in [
            db.start_version(site, &draft(1), holder, &ctx(NOW)),
            db.begin_publish(site, &draft(1), Some(day), holder, &ctx(NOW)),
            db.put_site_up(site, holder, &ctx(NOW)),
            db.set_lifetime(site, day, holder, &ctx(NOW)),
            db.take_site_down(site, whose, &ctx(NOW)),
            db.drop_version(site, &draft(1), whose, &ctx(NOW)),
            db.delete_site(site, whose, &ctx(NOW)),
        ] {
            assert_eq!(step.unwrap(), SiteStep::NotFound);
        }
        assert_eq!(db.site_by_id(site, whose).unwrap(), None);
    }
    let of_garden = db.sites_page(Whose::Keyed(garden), &query).unwrap();
    assert_eq!(of_garden.sites, []);
    // What an account alone has is not for a key either: it owns nothing.
    for step in [
        db.change_visibility(one, &scene.alice, Visibility::Public, &ctx(NOW)),
        db.remove_site_password(one, Some(&scene.alice), &ctx(NOW)),
    ] {
        assert_eq!(step.unwrap(), SiteStep::NotFound);
    }
}

#[test]
fn no_end_is_later_than_the_time_of_the_site() {
    let scene = Scene::new();
    let db = &scene.db;
    scene.settings(&AnonymousSites {
        max_days: 7,
        ..AnonymousSites::default()
    });
    let id = scene.site(1, NOW);
    let key = SiteHolder::Key(id);
    let preset = |preset| Some(Lifetime::Preset(preset));
    let late = SiteStep::Lifetime(LifetimeError::TooLateWithoutAccount(7));
    let _site = done(db.start_version(id, &draft(1), key, &ctx(NOW)));
    let begin = |lifetime| {
        db.begin_publish(id, &draft(1), lifetime, key, &ctx(NOW))
            .unwrap()
    };
    assert_eq!(
        begin(preset(Preset::Permanent)),
        SiteStep::Lifetime(LifetimeError::NeedsAccount)
    );
    assert_eq!(begin(preset(Preset::Month)), late);
    let _begun = done(Ok(begin(preset(Preset::Hour))));
    let _site = done(db.finish_publish(id, &draft(1), &USAGE, &ctx(NOW)));

    // Two days later five are left, for a new end and for a new version.
    let later = NOW + 2 * DAY;
    let until = |at| db.set_lifetime(id, Lifetime::Until(at), key, &ctx(later));
    let most = NOW + 7 * DAY;
    assert_eq!(until(most + 1).unwrap(), late);
    let ask = db.set_lifetime(id, Lifetime::Preset(Preset::Week), key, &ctx(later));
    assert_eq!(ask.unwrap(), late);
    let ask = db.set_lifetime(id, Lifetime::Preset(Preset::Permanent), key, &ctx(later));
    assert_eq!(
        ask.unwrap(),
        SiteStep::Lifetime(LifetimeError::NeedsAccount)
    );
    assert_eq!(done(until(most)).expires_at, Some(most));
    assert_eq!(scene.begin(id, 2, preset(Preset::Week), later), late);

    // It is over. Without a choice the version gets what is left, and in the end there is nothing.
    let _site = done(until(later + 1));
    let _gone = done(db.drop_version(id, &draft(2), key.whose(), &ctx(later)));
    let site = scene.publish(id, 3, None, most - HOUR);
    assert_eq!(site.expires_at, Some(most));
    assert_eq!(scene.begin(id, 4, None, most), late);
}

/// Nobody gets a second period by taking the site offline while it is published for the first time, and putting it up at the end of it.
#[test]
fn a_site_that_was_put_up_late_has_no_second_period() {
    let begun = NOW + HOUR;
    let most = begun + 30 * DAY;
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.site(1, NOW);
    let key = SiteHolder::Key(id);
    let _begun = done(Ok(scene.begin(id, 1, None, begun)));
    let _stopped = done(db.take_site_down(id, key.whose(), &ctx(begun)));
    let _stored = done(db.finish_publish(id, &draft(1), &USAGE, &ctx(begun)));
    let end = most - HOUR;
    let up = done(db.put_site_up(id, key, &ctx(end)));
    assert_eq!(
        (up.state, up.first_published_at),
        (SiteState::Published, Some(begun))
    );
    let until = |at| db.set_lifetime(id, Lifetime::Until(at), key, &ctx(end));
    let late = SiteStep::Lifetime(LifetimeError::TooLateWithoutAccount(30));
    assert_eq!(until(most + 1).unwrap(), late);
    assert_eq!(done(until(most - 1)).expires_at, Some(most - 1));
    assert_eq!(done(until(most)).expires_at, Some(most));
    // Nor by a new version.
    assert_eq!(
        scene.begin(id, 2, Some(Lifetime::Preset(Preset::Month)), end),
        late
    );
}

/// For an account it goes on meaning what it says: the site was online (ADR 0055). And a draft has not begun.
#[test]
fn the_time_begins_early_without_an_account_only() {
    let scene = Scene::new();
    let db = &scene.db;
    let garden = scene.of_alice("garden", NOW);
    let alice = SiteHolder::from(&scene.alice);
    let _started = done(db.start_version(garden, &draft(1), alice, &ctx(NOW)));
    let _begun = done(db.begin_publish(
        garden,
        &draft(1),
        Some(Lifetime::Preset(Preset::Week)),
        alice,
        &ctx(NOW),
    ));
    let _stopped = done(db.take_site_down(garden, alice.whose(), &ctx(NOW)));
    let stored = done(db.finish_publish(garden, &draft(1), &USAGE, &ctx(NOW)));
    assert_eq!(
        (stored.state, stored.first_published_at),
        (SiteState::Unpublished, None)
    );

    let id = scene.site(1, NOW);
    let key = SiteHolder::Key(id);
    let _started = done(db.start_version(id, &draft(2), key, &ctx(NOW)));
    let dropped = done(db.drop_version(id, &draft(2), key.whose(), &ctx(NOW)));
    // Neither has one whose first version failed, taken offline or not. It goes after a day like every other draft.
    let _begun = done(Ok(scene.begin(id, 3, None, NOW)));
    let _stopped = done(db.take_site_down(id, key.whose(), &ctx(NOW)));
    let failed = done(db.fail_publish(id, &draft(3), &ctx(NOW)));
    for site in [dropped, failed] {
        assert_eq!(
            (site.state, site.first_published_at),
            (SiteState::Draft, None)
        );
    }
    assert_eq!(scene.drafts_deleted(NOW + DAY), 1);
}

/// A new version of a site that is online leaves its end alone, unless it brings one of its own.
#[test]
fn a_new_version_keeps_the_end_of_a_site_that_is_online() {
    let scene = Scene::new();
    let id = scene.site(1, NOW);
    let chosen = NOW + 2 * DAY;
    let first = scene.publish(id, 1, Some(Lifetime::Until(chosen)), NOW);
    assert_eq!(first.expires_at, Some(chosen));
    let second = scene.publish(id, 2, None, NOW + HOUR);
    assert_eq!(second.expires_at, Some(chosen));
    let other = Some(Lifetime::Until(chosen + DAY));
    let third = scene.publish(id, 3, other, NOW + 2 * HOUR);
    assert_eq!(third.expires_at, Some(chosen + DAY));
}

/// One that was taken offline while it was published for the first time was never online, and still has no time without an end.
#[test]
fn a_site_that_was_never_online_has_its_time_too() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.site(1, NOW);
    let key = SiteHolder::Key(id);
    let _begun = done(Ok(scene.begin(id, 1, None, NOW + HOUR)));
    let _stopped = done(db.take_site_down(id, key.whose(), &ctx(NOW + HOUR)));
    let site = done(db.finish_publish(id, &draft(1), &USAGE, &ctx(NOW + HOUR)));
    assert_eq!(
        (site.state, site.first_published_at),
        (SiteState::Unpublished, Some(NOW + HOUR))
    );
    let most = NOW + HOUR + 30 * DAY;
    let until = |at| db.set_lifetime(id, Lifetime::Until(at), key, &ctx(NOW + 9 * DAY));
    assert_eq!(
        until(most + 1).unwrap(),
        SiteStep::Lifetime(LifetimeError::TooLateWithoutAccount(30))
    );
    assert_eq!(done(until(most - 1)).expires_at, Some(most - 1));
    assert_eq!(done(until(most)).expires_at, Some(most));
}

/// The switch of the zone takes all of them offline at once, writes nothing, and gives them back (ADR 0083).
#[test]
fn a_zone_that_allows_none_serves_none() {
    let scene = Scene::new();
    let db = &scene.db;
    let id = scene.site(1, NOW);
    let key = SiteHolder::Key(id);
    let site = scene.publish(id, 1, None, NOW);
    let garden = scene.of_alice("garden", NOW);
    let of_garden = draft(50);
    let _site = done(db.start_version(garden, &of_garden, &scene.alice, &ctx(NOW)));
    let _site = done(db.begin_publish(
        garden,
        &of_garden,
        Some(Lifetime::Preset(Preset::Day)),
        &scene.alice,
        &ctx(NOW),
    ));
    let _site = done(db.finish_publish(garden, &of_garden, &USAGE, &ctx(NOW)));
    assert_eq!(scene.routes(), 2);
    let _site = done(db.start_version(garden, &draft(51), &scene.alice, &ctx(NOW)));
    let day = Lifetime::Preset(Preset::Day);
    for (enabled, anonymous, left, denial) in [
        (true, false, 1, HostingDenial::AnonymousNotAllowed),
        (false, true, 0, HostingDenial::ZoneDisabled),
    ] {
        scene.zone(enabled, anonymous);
        assert_eq!(scene.routes(), left);
        assert_eq!(scene.get(id).unwrap(), site, "nothing is written");
        assert_eq!(db.find_site_key(&hash(1)).unwrap(), Some(id));
        for step in [
            db.start_version(id, &draft(2), key, &ctx(NOW)),
            db.begin_publish(id, &draft(2), None, key, &ctx(NOW)),
            db.put_site_up(id, key, &ctx(NOW)),
            db.set_lifetime(id, day, key, &ctx(NOW)),
        ] {
            assert_eq!(step.unwrap(), SiteStep::Denied(denial));
        }
        // A file neither, and an account may go on with the version that it has.
        assert_eq!(scene.reserve(id, 2, key, 1), UploadRoom::Denied(denial));
        assert_eq!(
            scene.reserve(garden, 51, &scene.alice, 1),
            UploadRoom::Reserved(Quotas::default())
        );
    }
    scene.zone(true, true);
    assert_eq!(scene.routes(), 2);
    // Taking it down and deleting it is always possible.
    scene.zone(false, false);
    let _site = done(db.take_site_down(id, key.whose(), &ctx(NOW)));
    let step = db.delete_site(id, key.whose(), &ctx(NOW)).unwrap();
    assert!(matches!(step, SiteStep::Done(Change::Deleted, _)));
}

#[test]
fn a_write_needs_the_key_when_it_runs() {
    let scene = Scene::new();
    let (one, two) = (scene.site(1, NOW), scene.site(2, NOW));
    let acting = |site, number| {
        let key = ActingKey {
            site,
            token_hash: hash(number),
        };
        scene.db.acting_as(Credential::SiteKey(key), NOW)
    };
    let start = |db: &Database, site, version| {
        db.start_version(site, &draft(version), SiteHolder::Key(site), &ctx(NOW))
    };
    let ended =
        |error| matches!(error, DbError::CredentialEnded(kind) if kind == CredentialKind::SiteKey);
    for wrong in [acting(one, 2), acting(two, 1), acting(one, 3)] {
        assert!(ended(start(&wrong, one, 1).unwrap_err()));
        assert!(ended(wrong.check_caller().unwrap_err()));
    }
    let holder = acting(one, 1);
    let _site = done(start(&holder, one, 1));
    assert_eq!(holder.lost(), None);
    let _gone = scene
        .db
        .delete_site(one, Whose::Everybody, &ctx(NOW))
        .unwrap();
    assert!(ended(start(&holder, one, 2).unwrap_err()));
    assert_eq!(
        DbError::CredentialEnded(CredentialKind::SiteKey).to_string(),
        DbError::CredentialEnded(CredentialKind::EditLink)
            .to_string()
            .replace("edit link", "site key")
    );
}

/// A day from when it was made: an upload now and then keeps nothing.
#[test]
fn a_site_that_was_never_published_goes_after_a_day() {
    let scene = Scene::new();
    let db = &scene.db;
    let empty = scene.site(1, NOW);
    let used = scene.site(2, NOW);
    let later = scene.site(3, NOW + 1);
    let publishing = scene.site(4, NOW);
    let published = scene.site(5, NOW);
    let garden = scene.of_alice("garden", NOW);
    let key = SiteHolder::Key(used);
    let _site = done(db.start_version(used, &draft(1), key, &ctx(NOW + DAY - 1)));
    let _begun = done(Ok(scene.begin(publishing, 2, None, NOW)));
    let _site = scene.publish(published, 3, None, NOW);

    assert_eq!(scene.drafts_deleted(NOW + DAY - 1), 0);
    // One at a time, and each batch goes on where the last one ended.
    let first = db
        .delete_anonymous_drafts(0, at_most(1), NOW + DAY)
        .unwrap();
    assert_eq!((first.deleted, first.last), (1, Some(empty)));
    let second = db
        .delete_anonymous_drafts(empty, at_most(1), NOW + DAY)
        .unwrap();
    assert_eq!((second.deleted, second.last), (1, Some(used)));
    let none = db
        .delete_anonymous_drafts(used, at_most(1), NOW + DAY)
        .unwrap();
    assert_eq!((none.deleted, none.last), (0, None));
    assert!(!db.knows_draft(&draft(9)).unwrap());
    let waiting = db.site_removals(0, 10).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].draft, Some(draft(1)));
    for (site, there) in [
        (empty, false),
        (used, false),
        (later, true),
        (publishing, true),
        (published, true),
        (garden, true),
    ] {
        assert_eq!(scene.get(site).is_some(), there);
    }
    assert_eq!(scene.drafts_deleted(NOW + DAY + 1), 1);
    // Its publish came to nothing, so it is a draft again.
    let _site = done(db.fail_publish(publishing, &draft(2), &ctx(NOW + DAY)));
    assert_eq!(scene.drafts_deleted(NOW + DAY), 1);
    assert_eq!(scene.get(publishing), None);
}

/// Also in a zone that is switched off: nobody could give it more time there either way.
#[test]
fn a_site_that_is_over_is_kept_for_a_day() {
    let scene = Scene::new();
    let id = scene.site(1, NOW);
    let hour = Some(Lifetime::Preset(Preset::Hour));
    let _site = scene.publish(id, 1, hour, NOW);
    let garden = scene.of_alice("garden", NOW);
    let _site = done(
        scene
            .db
            .start_version(garden, &draft(2), &scene.alice, &ctx(NOW)),
    );
    let _site = done(
        scene
            .db
            .begin_publish(garden, &draft(2), hour, &scene.alice, &ctx(NOW)),
    );
    let _site = done(
        scene
            .db
            .finish_publish(garden, &draft(2), &USAGE, &ctx(NOW)),
    );
    scene.zone(false, false);
    let over = NOW + HOUR;
    assert_eq!(scene.settle(NOW), (0, 0));
    assert_eq!(scene.settle(over), (2, 0));
    let mut now = over;
    while now < over + DAY - HOUR {
        now += HOUR;
        assert_eq!(scene.settle(now), (0, 0));
    }
    assert_eq!(scene.settle(over + DAY - 1), (0, 0));
    assert_eq!(scene.settle(over + DAY), (0, 1));
    assert_eq!(scene.get(id), None);
    assert_eq!(scene.get(garden).unwrap().state, SiteState::Expired);
}

#[test]
fn the_options_are_the_zones_that_allow_it() {
    let scene = Scene::new();
    scene.zone_named("example.com", true, false);
    scene.zone_named("example.net", false, true);
    let settings = AnonymousSites {
        max_days: 3,
        ..AnonymousSites::default()
    };
    scene.settings(&settings);
    let options = scene.db.anonymous_options().unwrap();
    let zones: Vec<&str> = options
        .zones
        .iter()
        .map(|zone| zone.domain.as_str())
        .collect();
    assert_eq!(zones, ["example.org"]);
    assert_eq!(options.settings, settings);
    assert_eq!(options.lifetimes, Lifetimes::default());
    assert_eq!(options.unreadable_zones, Vec::<i64>::new());
    assert_eq!(scene.db.anonymous_sites().unwrap(), settings);
}

/// Settings that cannot be read stop everything and never count as the defaults.
#[test]
fn broken_settings_let_nobody_in() {
    let scene = Scene::new();
    let id = scene.site(1, NOW);
    let _site = done(
        scene
            .db
            .start_version(id, &draft(1), SiteHolder::Key(id), &ctx(NOW)),
    );
    scene.settings(&AnonymousSites::default());
    let _rows = scene
        .db
        .lock()
        .unwrap()
        .execute(
            "UPDATE resources SET body = '{}' WHERE key = 'anonymous-sites'",
            [],
        )
        .unwrap();
    let what = "the settings group anonymous-sites cannot be read";
    let broken = |error: DbError| matches!(error, DbError::Corrupt(text) if text == what);
    let new = NewAnonymousSite {
        zone: &org(),
        draws: &[[7; RANDOM_LEN]],
        app_host: APP,
        token_hash: &hash(7),
    };
    let error = scene.db.create_anonymous_site(&new, &ctx(NOW)).unwrap_err();
    assert!(broken(error));
    let begun = scene
        .db
        .begin_publish(id, &draft(1), None, SiteHolder::Key(id), &ctx(NOW));
    assert!(broken(begun.unwrap_err()));
    assert!(broken(scene.db.quotas_for(None).unwrap_err()));
    assert!(broken(scene.db.anonymous_options().unwrap_err()));
    // Accounts go on.
    let _garden = scene.of_alice("garden", NOW);
}

fn record(etag: &str) -> TextRecord {
    TextRecord {
        title: String::new(),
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

impl Scene {
    fn start_text<'o>(
        &self,
        (id, version, etag): (i64, i64, &str),
        lifetime: Option<Lifetime>,
        holder: impl Into<SiteHolder<'o>>,
        now: i64,
    ) -> TextStart {
        let new = NewText {
            site: id,
            preconditions: &Preconditions::default(),
            draft: &draft(version),
            record: &record(etag),
            page: PageForm {
                renderer: 1,
                pictures: false,
            },
            usage: USAGE,
            lifetime,
            replaces_files: false,
        };
        self.db.start_text(&new, holder, &ctx(now)).unwrap()
    }

    fn begin_text(&self, id: i64, version: i64, lifetime: Option<Lifetime>, now: i64) -> SiteStep {
        let key = SiteHolder::Key(id);
        self.db
            .begin_text(id, &draft(version), lifetime, key, &ctx(now))
            .unwrap()
    }

    fn text(&self, id: i64, version: i64, lifetime: Option<Lifetime>, now: i64) -> Site {
        let etag = version.to_string();
        let start = self.start_text((id, version, &etag), lifetime, SiteHolder::Key(id), now);
        assert!(matches!(start, TextStart::Started(..)), "{start:?}");
        let _begun = done(Ok(self.begin_text(id, version, lifetime, now)));
        done(
            self.db
                .finish_publish(id, &draft(version), &USAGE, &ctx(now)),
        )
    }
}

/// A text ends like every other site without an account, whoever asks for more.
#[test]
fn a_text_with_a_key_ends_in_time() {
    let scene = Scene::new();
    scene.settings(&AnonymousSites {
        max_days: 7,
        ..AnonymousSites::default()
    });
    let id = scene.site(1, NOW);
    let key = SiteHolder::Key(id);
    for (lifetime, error) in [
        (Preset::Permanent, LifetimeError::NeedsAccount),
        (Preset::Month, LifetimeError::TooLateWithoutAccount(7)),
    ] {
        let lifetime = Some(Lifetime::Preset(lifetime));
        assert_eq!(
            scene.start_text((id, 1, "1"), lifetime, key, NOW),
            TextStart::Stopped(SiteStep::Lifetime(error))
        );
    }
    // The default of the server is longer, so it is cut.
    let site = scene.text(id, 1, None, NOW);
    assert_eq!(site.state, SiteState::Published);
    assert_eq!(site.expires_at, Some(NOW + 7 * DAY));
    assert_eq!(site.text.unwrap().record, record("1"));
    // Another version keeps the end, and a new one counts from the first publish.
    let site = scene.text(id, 2, None, NOW + DAY);
    assert_eq!(site.expires_at, Some(NOW + 7 * DAY));
    let day = Some(Lifetime::Preset(Preset::Day));
    let site = scene.text(id, 3, day, NOW + DAY);
    assert_eq!(site.expires_at, Some(NOW + 2 * DAY));
    let week = Some(Lifetime::Preset(Preset::Week));
    let late = SiteStep::Lifetime(LifetimeError::TooLateWithoutAccount(7));
    assert_eq!(
        scene.start_text((id, 4, "4"), week, key, NOW + DAY),
        TextStart::Stopped(late.clone())
    );
    // The transaction that publishes looks again.
    let start = scene.start_text((id, 4, "4"), None, key, NOW + DAY);
    assert!(matches!(start, TextStart::Started(..)));
    assert_eq!(scene.begin_text(id, 4, week, NOW + DAY), late);
}

/// Whoever has a key writes the text of that one site, and nobody else does.
#[test]
fn a_text_with_a_key_is_written_with_that_key() {
    let scene = Scene::new();
    let (one, two) = (scene.site(1, NOW), scene.site(2, NOW));
    let garden = scene.of_alice("garden", NOW);
    let gone = TextStart::Stopped(SiteStep::NotFound);
    for (site, holder) in [
        (one, SiteHolder::Key(two)),
        (one, (&scene.alice).into()),
        (garden, SiteHolder::Key(garden)),
        (garden, SiteHolder::Key(one)),
    ] {
        assert_eq!(scene.start_text((site, 1, "1"), None, holder, NOW), gone);
    }
    let start = scene.start_text((one, 1, "1"), None, SiteHolder::Key(one), NOW);
    assert!(matches!(start, TextStart::Started(..)));
    for holder in [SiteHolder::Key(two), (&scene.alice).into()] {
        let step = scene.db.begin_text(one, &draft(1), None, holder, &ctx(NOW));
        assert_eq!(step.unwrap(), SiteStep::NotFound);
    }
    // Not where the zone allows it no more.
    scene.zone(true, false);
    let denied = SiteStep::Denied(HostingDenial::AnonymousNotAllowed);
    assert_eq!(scene.begin_text(one, 1, None, NOW), denied);
    assert_eq!(
        scene.start_text((two, 2, "2"), None, SiteHolder::Key(two), NOW),
        TextStart::Stopped(denied)
    );
}

/// All sites without an account share their room, whatever they are, and an account has its own.
#[test]
fn texts_with_a_key_share_the_room() {
    let scene = Scene::new();
    scene.settings(&AnonymousSites {
        storage_megabytes: 1,
        ..AnonymousSites::default()
    });
    let files = scene.site(1, NOW);
    let _site = done(
        scene
            .db
            .start_version(files, &draft(9), SiteHolder::Key(files), &ctx(NOW)),
    );
    let room = MB - USAGE.storage();
    let one_too_many = room + 1;
    assert!(matches!(
        scene.reserve(files, 9, SiteHolder::Key(files), one_too_many),
        UploadRoom::Reserved(_)
    ));
    let text = scene.site(2, NOW);
    let full = scene.start_text((text, 1, "1"), None, SiteHolder::Key(text), NOW);
    assert_eq!(
        full,
        TextStart::StorageFull {
            most: MB,
            used: one_too_many
        }
    );
    let garden = scene.of_alice("garden", NOW);
    let own = scene.start_text((garden, 2, "2"), None, &scene.alice, NOW);
    assert!(matches!(own, TextStart::Started(..)), "{own:?}");
    scene.settings(&AnonymousSites {
        storage_megabytes: 2,
        ..AnonymousSites::default()
    });
    let fits = scene.start_text((text, 1, "1"), None, SiteHolder::Key(text), NOW);
    assert!(matches!(fits, TextStart::Started(..)), "{fits:?}");
}

/// The key is the one secret of such a text: it has no edit link, also not from the host.
#[test]
fn a_text_with_a_key_has_no_edit_link_and_no_files() {
    let scene = Scene::new();
    let id = scene.site(1, NOW);
    let _site = scene.text(id, 1, None, NOW);
    for whose in [Whose::Keyed(id), Whose::Everybody] {
        let step = scene.db.set_edit_link(id, &hash(8), whose, &ctx(NOW));
        assert_eq!(step.unwrap(), SiteStep::Refused(Refusal::HasKey));
    }
    let key = SiteHolder::Key(id);
    let step = scene.db.start_version(id, &draft(2), key, &ctx(NOW));
    assert_eq!(step.unwrap(), SiteStep::Refused(Refusal::Text));
    let files = scene.site(2, NOW);
    let _site = scene.publish(files, 3, None, NOW);
    assert_eq!(
        scene.start_text((files, 4, "4"), None, SiteHolder::Key(files), NOW),
        TextStart::Stopped(SiteStep::Refused(Refusal::Files))
    );
}

/// The networks of the operator come from the group, and none while it cannot be read.
#[test]
fn the_local_addresses_are_those_of_the_settings() {
    let scene = Scene::new();
    let local = || scene.db.local_addresses().unwrap();
    assert_eq!(local(), LocalAddresses::default());
    let settings = AnonymousSites {
        networks: vec!["2001:db8:12::/48".to_owned()],
        ..AnonymousSites::default()
    };
    scene.settings(&settings);
    assert_eq!(local(), settings.local_addresses());
    assert_ne!(local(), LocalAddresses::default());
    let broken = "UPDATE resources SET body = '{}' WHERE kind = 'settings'";
    let _rows = scene.db.lock().unwrap().execute(broken, []).unwrap();
    assert!(scene.db.anonymous_sites().is_err());
    assert_eq!(local(), LocalAddresses::default());
    let _rows = scene
        .db
        .lock()
        .unwrap()
        .execute("DROP TABLE resources", [])
        .unwrap();
    assert!(scene.db.local_addresses().is_err());
}

database_proptest! {
    #![cases(24)]

    /// Whatever comes in whatever order: never more sites than there may be, and never more bytes.
    #[test]
    fn the_limits_hold_for_all_of_them(
        most in 1_u32..5,
        steps in prop::collection::vec((0_u8..3, 0_usize..6, 1_u64..2 * MB), 1..30),
    ) {
        let scene = Scene::new();
        scene.settings(&AnonymousSites { sites: most, storage_megabytes: 2, ..AnonymousSites::default() });
        let (mut next, mut sites) = (0_u8, Vec::<(i64, u64)>::new());
        for (what, which, bytes) in steps {
            let used: u64 = sites.iter().map(|(_id, bytes)| bytes).sum();
            let after = used.saturating_add(bytes);
            match (what, sites.get(which).copied()) {
                (0, _) => {
                    next = next.saturating_add(1);
                    match scene.create(next, &ctx(NOW)) {
                        SiteCreation::Created { site, .. } => {
                            prop_assert!(sites.len() < usize::try_from(most).unwrap());
                            let key = SiteHolder::Key(site.id);
                            let _site = done(scene.db.start_version(site.id, &draft(site.id), key, &ctx(NOW)));
                            sites.push((site.id, 0));
                        }
                        SiteCreation::TooManyAnonymous(number) => {
                            prop_assert_eq!(number, most);
                            prop_assert_eq!(sites.len(), usize::try_from(most).unwrap());
                        }
                        other => prop_assert!(false, "{:?}", other),
                    }
                }
                (1, Some((id, _bytes))) => {
                    match scene.reserve(id, id, SiteHolder::Key(id), bytes) {
                        UploadRoom::Reserved(_) => {
                            prop_assert!(after <= 2 * MB);
                            sites[which].1 = sites[which].1.saturating_add(bytes);
                        }
                        UploadRoom::StorageFull { most, used: said } => {
                            prop_assert_eq!((most, said), (2 * MB, used));
                            prop_assert!(after > 2 * MB);
                        }
                        other => prop_assert!(false, "{:?}", other),
                    }
                }
                (2, Some((id, _bytes))) => {
                    let step = scene.db.delete_site(id, Whose::Keyed(id), &ctx(NOW)).unwrap();
                    prop_assert!(matches!(step, SiteStep::Done(Change::Deleted, _)));
                    let _gone = sites.remove(which);
                }
                _nothing => {}
            }
        }
    }
}
