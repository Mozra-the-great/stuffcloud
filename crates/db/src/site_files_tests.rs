//! Tests of [`crate::site_files`].

use std::sync::{Arc, Barrier};

use proptest::prelude::*;
use stuffcloud_core::account::Login;
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::subdomain::Subdomain;
use stuffcloud_core::zone::{Domain, Zone};

use super::*;
use crate::site_life::SiteStep;
use crate::sites::{NewSite, SiteCreation, SiteName, SiteTarget};
use crate::store::Preconditions;

const NOW: i64 = 1_800_000_000_000;
const MB: u64 = 1_000_000;
const APP: &str = "app.example.com";

fn ctx(now: i64) -> WriteContext {
    WriteContext {
        now,
        actor: None,
        dry_run: false,
    }
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

fn draft(number: i64) -> String {
    format!("{number:032x}")
}

fn at_most(number: u32) -> NonZeroU32 {
    NonZeroU32::new(number).unwrap()
}

struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
    alice: SiteOwner<'static>,
    bob: SiteOwner<'static>,
}

impl Scene {
    /// Two accounts with `megabytes` of storage each.
    fn new(megabytes: u32) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::tests::migrated(&dir.path().join("files.sqlite3"));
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
        scene.zone("example.org", &Zone::default());
        scene.quotas(megabytes);
        scene
    }

    fn zone(&self, domain: &str, zone: &Zone) {
        let domain = Domain::parse(domain).unwrap();
        let none = Preconditions::default();
        let _written = self
            .db
            .put_zone(&domain, zone, None, &none, &ctx(NOW))
            .unwrap();
    }

    fn quotas(&self, megabytes: u32) {
        let quotas = Quotas {
            storage_megabytes: megabytes,
            ..Quotas::default()
        };
        let body = stuffcloud_core::body::canonical(&quotas);
        let none = Preconditions::default();
        let _written = self
            .db
            .put("settings", Quotas::GROUP, &body, &none, &ctx(NOW))
            .unwrap();
    }

    fn site(&self, name: &str, owner: &SiteOwner<'_>, now: i64) -> i64 {
        let created = self.db.create_site(
            &NewSite {
                zone: &org(),
                name: SiteName::Chosen(&Subdomain::parse(name).unwrap()),
                visibility: Visibility::Internal,
                app_host: APP,
            },
            &SiteHost::from(*owner),
            &ctx(now),
        );
        match created.unwrap() {
            SiteCreation::Created { site, .. } => site.id,
            other => panic!("{other:?}"),
        }
    }

    /// A site with a new version that has the id `draft(id)`.
    fn uploading(&self, name: &str, owner: &SiteOwner<'_>) -> i64 {
        let id = self.site(name, owner, NOW);
        done(self.db.start_version(id, &draft(id), owner, &ctx(NOW)));
        id
    }

    /// Room for content alone.
    fn reserve(&self, site: i64, owner: &SiteOwner<'_>, bytes: u64) -> UploadRoom {
        self.reserve_all(site, owner, content(bytes))
    }

    fn reserve_all(&self, site: i64, owner: &SiteOwner<'_>, needs: SiteUsage) -> UploadRoom {
        let request = UploadRequest {
            site,
            draft: &draft(site),
            filling: false,
            needs,
            now: NOW + 5,
        };
        self.db.reserve_upload(&request, owner).unwrap()
    }

    fn fits(&self, site: i64, bytes: u64) -> bool {
        match self.reserve(site, &self.alice, bytes) {
            UploadRoom::Reserved(_) => true,
            UploadRoom::StorageFull { .. } => false,
            other => panic!("{other:?}"),
        }
    }

    fn uses(&self, owner: &SiteOwner<'_>) -> SiteUsage {
        self.db.hosting_usage(owner.user_id()).unwrap().usage
    }
}

#[track_caller]
fn done(step: Result<SiteStep, DbError>) {
    let step = step.unwrap();
    assert!(matches!(step, SiteStep::Done(..)), "{step:?}");
}

fn content(bytes: u64) -> SiteUsage {
    SiteUsage {
        bytes,
        ..SiteUsage::default()
    }
}

/// A file of this size in a directory of its own.
fn announced_as(bytes: u32) -> SiteUsage {
    SiteUsage {
        bytes: bytes.into(),
        files: 1,
        folders: 1,
    }
}

fn bytes(bytes: i64) -> UsageChange {
    UsageChange {
        bytes,
        ..UsageChange::default()
    }
}

/// #50: an account with a limit of its own has that one, in both directions, and nobody else has it.
#[test]
fn an_account_can_have_more_or_less_room_than_the_others() {
    let scene = Scene::new(2);
    let site = scene.uploading("one", &scene.alice);
    let foreign = scene.uploading("two", &scene.bob);
    let own = |megabytes| {
        let limits = AccountLimits {
            storage_megabytes: megabytes,
            ..AccountLimits::default()
        };
        let login = Login::parse("alice").unwrap();
        let none = Preconditions::default();
        let _written = scene
            .db
            .put_account_limits(&login, &limits, &none, &ctx(NOW))
            .unwrap();
        let options = scene.db.hosting_options(&scene.alice).unwrap();
        assert_eq!(options.quotas.storage_megabytes, megabytes.unwrap_or(2));
    };
    own(Some(3));
    assert!(scene.fits(site, 3 * MB));
    assert!(!scene.fits(site, 1));
    // Less than it has: nothing goes, and nothing comes.
    for megabytes in [Some(1), Some(0), None] {
        own(megabytes);
        assert_eq!(
            scene.reserve(site, &scene.alice, 1),
            UploadRoom::StorageFull {
                most: u64::from(megabytes.unwrap_or(2)) * MB,
                used: 3 * MB
            }
        );
        assert_eq!(scene.uses(&scene.alice).bytes, 3 * MB);
    }
    assert!(matches!(
        scene.reserve(foreign, &scene.bob, 2 * MB),
        UploadRoom::Reserved(_)
    ));
}

/// #49, T4: the room is taken in the transaction that compares, with everything the account has.
#[test]
fn room_is_reserved_up_to_the_last_byte() {
    let scene = Scene::new(3);
    let (one, two) = (
        scene.uploading("one", &scene.alice),
        scene.uploading("two", &scene.alice),
    );
    let owner = Some(scene.alice.user_id());
    let quotas = scene.db.quotas_for(owner).unwrap();
    assert_eq!(
        scene.reserve(one, &scene.alice, 2 * MB),
        UploadRoom::Reserved(quotas)
    );
    assert_eq!(
        scene.reserve(two, &scene.alice, MB + 1),
        UploadRoom::StorageFull {
            most: 3 * MB,
            used: 2 * MB
        }
    );
    assert!(!scene.fits(two, u64::MAX));
    assert!(scene.fits(two, MB));
    assert!(!scene.fits(one, 1));
    assert!(scene.fits(one, 0));
    // Somebody else has room of their own.
    let foreign = scene.uploading("three", &scene.bob);
    assert!(matches!(
        scene.reserve(foreign, &scene.bob, 3 * MB),
        UploadRoom::Reserved(_)
    ));

    // The file was smaller than announced, and it was one.
    let change = UsageChange {
        bytes: 10,
        files: 1,
        folders: 2,
    };
    scene
        .db
        .settle_upload(&draft(one), &content(2 * MB), &change, NOW + 6)
        .unwrap();
    let version = scene
        .db
        .site_by_id(one, Whose::Everybody)
        .unwrap()
        .unwrap()
        .version;
    let version = version.unwrap();
    assert_eq!(version.updated_at, NOW + 6);
    let expected = SiteUsage {
        bytes: 10,
        files: 1,
        folders: 2,
    };
    assert_eq!(version.usage, expected);
    let entries = 3 * 4096;
    assert!(!scene.fits(one, 2 * MB - 9 - entries));
    assert!(scene.fits(one, 2 * MB - 10 - entries));
    assert!(!scene.fits(one, 1));

    // What is published counts as well, and what is deleted does not, also while its files wait to go.
    let week = Some(stuffcloud_core::lifetime::Lifetime::Preset(
        stuffcloud_core::lifetime::Preset::Week,
    ));
    let ctx = ctx(NOW);
    done(
        scene
            .db
            .begin_publish(one, &draft(one), week, &scene.alice, &ctx),
    );
    let usage = SiteUsage {
        bytes: 2 * MB - 4096,
        files: 1,
        folders: 0,
    };
    done(scene.db.finish_publish(one, &draft(one), &usage, &ctx));
    assert!(scene.db.has_site_files().unwrap());
    assert!(!scene.fits(two, 1));
    done(scene.db.delete_site(one, Whose::Everybody, &ctx));
    assert_eq!(scene.db.waiting_removals().unwrap().count, 1);
    assert!(!scene.db.has_site_files().unwrap());
    assert!(scene.fits(two, 2 * MB));
}

/// #503: files without content took no room, so an account could fill the disk with them.
#[test]
fn empty_files_and_directories_take_room() {
    let scene = Scene::new(1);
    let id = scene.uploading("one", &scene.alice);
    let other = scene.uploading("two", &scene.alice);
    let empty = SiteUsage {
        bytes: 0,
        files: 1,
        folders: 2,
    };
    // 12 288 bytes each: 81 of them fit into a megabyte.
    let fits = (0..200)
        .take_while(|number| {
            let site = if number % 2 == 0 { id } else { other };
            let room = scene.reserve_all(site, &scene.alice, empty);
            matches!(room, UploadRoom::Reserved(_))
        })
        .count();
    assert_eq!(fits, 81);
    let used = 81 * 12_288;
    assert_eq!(scene.uses(&scene.alice).storage(), used);
    let full = UploadRoom::StorageFull { most: MB, used };
    assert_eq!(scene.reserve_all(id, &scene.alice, empty), full);
    assert!(!scene.fits(id, MB - used + 1));
    assert!(scene.fits(id, MB - used));
    // An upload that did not arrive gives all of it back.
    let nothing = UsageChange::default();
    scene
        .db
        .settle_upload(&draft(id), &empty, &nothing, NOW)
        .unwrap();
    assert_eq!(scene.uses(&scene.alice).storage(), MB - 12_288);
}

#[test]
fn room_is_only_for_the_own_version_that_is_being_filled() {
    let scene = Scene::new(3);
    let id = scene.uploading("one", &scene.alice);
    assert_eq!(scene.reserve(id, &scene.bob, 1), UploadRoom::NotFound);
    assert_eq!(scene.reserve(id + 1, &scene.alice, 1), UploadRoom::NotFound);
    let empty = scene.site("two", &scene.alice, NOW);
    let none = UploadRoom::Refused(Refusal::NoVersion);
    assert_eq!(scene.reserve(empty, &scene.alice, 1), none);
    let other = UploadRequest {
        site: id,
        draft: &draft(77),
        filling: false,
        needs: content(1),
        now: NOW,
    };
    assert_eq!(scene.db.reserve_upload(&other, &scene.alice).unwrap(), none);
    assert_eq!(scene.uses(&scene.alice), SiteUsage::default());

    let hour = Some(stuffcloud_core::lifetime::Lifetime::Preset(
        stuffcloud_core::lifetime::Preset::Hour,
    ));
    assert!(scene.fits(id, 7));
    done(
        scene
            .db
            .begin_publish(id, &draft(id), hour, &scene.alice, &ctx(NOW)),
    );
    let publishing = UploadRoom::Refused(Refusal::Publishing);
    assert_eq!(scene.reserve(id, &scene.alice, 1), publishing);
    // The publish may fail, and then the reservation of an upload that ended meanwhile must not stay.
    scene
        .db
        .settle_upload(&draft(id), &content(7), &bytes(0), NOW)
        .unwrap();
    done(scene.db.fail_publish(id, &draft(id), &ctx(NOW)));
    assert_eq!(scene.uses(&scene.alice), SiteUsage::default());
    // For a version that is gone there is nothing to note.
    scene
        .db
        .settle_upload(&draft(99), &content(7), &bytes(5), NOW)
        .unwrap();
}

/// #49, T4: of many uploads at the same moment exactly as many get room as fit.
#[test]
fn uploads_at_once_do_not_get_past_the_limit() {
    let scene = Arc::new(Scene::new(3));
    let ids = [
        scene.uploading("one", &scene.alice),
        scene.uploading("two", &scene.alice),
    ];
    let start = Arc::new(Barrier::new(8));
    let threads: Vec<_> = (0..8)
        .map(|number| {
            let (scene, start) = (Arc::clone(&scene), Arc::clone(&start));
            std::thread::spawn(move || {
                let _leader = start.wait();
                scene.fits(ids[number % 2], MB)
            })
        })
        .collect();
    let got = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .filter(|fits| *fits)
        .count();
    assert_eq!(got, 3);
    assert_eq!(scene.uses(&scene.alice).bytes, 3 * MB);
}

crate::tests::database_proptest! {
    #![cases(48)]

    /// Whatever the order in which uploads begin and end: when all are over, the version uses what they stored.
    #[test]
    fn reservations_leave_nothing_behind(
        uploads in prop::collection::vec((0_u32..500_000, 0_u32..500_000, any::<bool>()), 1..5)
    ) {
        let scene = Scene::new(3);
        let id = scene.uploading("one", &scene.alice);
        for (announced, _stored, _early) in &uploads {
            let room = scene.reserve_all(id, &scene.alice, announced_as(*announced));
            assert!(matches!(room, UploadRoom::Reserved(_)), "{room:?}");
        }
        let (early, late): (Vec<_>, Vec<_>) = uploads.iter().partition(|(_, _, early)| *early);
        for &(announced, stored, _) in early.into_iter().chain(late) {
            let change = UsageChange { bytes: i64::from(stored), files: 1, folders: 0 };
            scene.db.settle_upload(&draft(id), &announced_as(announced), &change, NOW).unwrap();
        }
        let expected = SiteUsage {
            bytes: uploads.iter().map(|(_, stored, _)| u64::from(*stored)).sum(),
            files: u64::try_from(uploads.len()).unwrap(),
            folders: 0,
        };
        assert_eq!(scene.uses(&scene.alice), expected);
    }
}

#[test]
fn sites_come_in_pages() {
    let scene = Scene::new(3);
    let ids: Vec<i64> = ["one", "two", "three", "four"]
        .into_iter()
        .enumerate()
        .map(|(number, name)| {
            let owner = if number == 1 {
                &scene.bob
            } else {
                &scene.alice
            };
            scene.site(name, owner, NOW)
        })
        .collect();
    let page = |whose, after, limit| {
        let page = scene
            .db
            .sites_page(
                whose,
                &SiteQuery {
                    after,
                    limit,
                    hosting: None,
                },
            )
            .unwrap();
        let sites: Vec<(i64, String)> = page
            .sites
            .into_iter()
            .map(|(site, owner)| (site.id, owner.unwrap()))
            .collect();
        (sites, page.unreadable, page.next)
    };
    let of = |index: usize, login: &str| (ids[index], login.to_owned());
    let alice = Whose::Account(scene.alice.user_id());
    assert_eq!(
        page(alice, 0, 3),
        (
            vec![of(0, "alice"), of(2, "alice"), of(3, "alice")],
            vec![],
            None
        )
    );
    assert_eq!(
        page(alice, 0, 2),
        (vec![of(0, "alice"), of(2, "alice")], vec![], Some(ids[2]))
    );
    assert_eq!(page(alice, ids[2], 2), (vec![of(3, "alice")], vec![], None));
    let everybody = Whose::Everybody;
    assert_eq!(page(everybody, 0, 200).0.len(), 4);
    assert_eq!(
        page(everybody, ids[0], 1),
        (vec![of(1, "bob")], vec![], Some(ids[1]))
    );

    // A row that cannot be read is on its page and hides no other.
    scene
        .db
        .lock()
        .unwrap()
        .execute_batch(&format!(
            "PRAGMA ignore_check_constraints = ON; UPDATE sites SET state = 'later' WHERE id = {};
             PRAGMA ignore_check_constraints = OFF;",
            ids[1]
        ))
        .unwrap();
    assert_eq!(
        page(everybody, 0, 1),
        (vec![of(0, "alice")], vec![], Some(ids[0]))
    );
    assert_eq!(
        page(everybody, ids[0], 1),
        (vec![], vec![ids[1]], Some(ids[1]))
    );
    assert_eq!(
        page(everybody, 0, 4),
        (
            vec![of(0, "alice"), of(2, "alice"), of(3, "alice")],
            vec![ids[1]],
            None
        )
    );
    let none = SitePage::default();
    let empty = scene
        .db
        .sites_page(Whose::Account(99), &SiteQuery::default());
    assert_eq!(empty.unwrap(), none);
}

#[test]
fn the_options_are_the_zones_where_one_may_host() {
    let scene = Scene::new(3);
    scene.zone(
        "public.example",
        &Zone {
            public_sites: true,
            ..Zone::default()
        },
    );
    scene.zone(
        "off.example",
        &Zone {
            enabled: false,
            ..Zone::default()
        },
    );
    scene.zone(
        "bob.example",
        &Zone {
            hosting_accounts: Some(vec!["bob".to_owned()]),
            ..Zone::default()
        },
    );
    // No number is the default, so whoever does not read the group is found out.
    let lifetimes = Lifetimes {
        max_days: 90,
        grace_days: 3,
        ..Lifetimes::default()
    };
    let body = stuffcloud_core::body::canonical(&lifetimes);
    let none = Preconditions::default();
    let _written = scene
        .db
        .put("settings", Lifetimes::GROUP, &body, &none, &ctx(NOW))
        .unwrap();
    assert_eq!(scene.db.lifetimes().unwrap(), lifetimes);
    let options = |owner| {
        let options = scene.db.hosting_options(owner).unwrap();
        assert_eq!(options.quotas.storage_bytes(), 3 * MB);
        assert_eq!(options.lifetimes, lifetimes);
        options
            .zones
            .into_iter()
            .map(|zone| (zone.zone.domain.to_string(), zone.public))
            .collect::<Vec<_>>()
    };
    let zone = |domain: &str, public| (domain.to_owned(), public);
    let both = [zone("example.org", false), zone("public.example", true)];
    assert_eq!(options(&scene.alice), both);
    let [first, second] = both;
    assert_eq!(
        options(&scene.bob),
        [zone("bob.example", false), first, second]
    );
}

/// #49, T5: a name that nobody uses goes after a while. Everything else stays.
#[test]
fn empty_sites_go_after_a_while() {
    let scene = Scene::new(3);
    let gone = |since| {
        scene
            .db
            .delete_empty_sites(since, 0, at_most(2), NOW + 9)
            .unwrap()
            .deleted
    };
    let _uploading = scene.uploading("busy", &scene.alice);
    let old = scene.site("old", &scene.alice, NOW + 1);
    assert_eq!(gone(NOW), 0);
    assert_eq!(gone(NOW + 1), 1);
    assert_eq!(scene.db.site_by_id(old, Whose::Everybody).unwrap(), None);
    assert_eq!(
        scene.db.audit_log().unwrap().last().unwrap().action,
        "deleted"
    );

    // One whose version is dropped has the whole time from then on.
    let dropped = scene.uploading("dropped", &scene.alice);
    let drop = scene
        .db
        .drop_version(dropped, &draft(dropped), Whose::Everybody, &ctx(NOW + 4));
    done(drop);
    assert_eq!(gone(NOW + 3), 0);
    assert_eq!(gone(NOW + 4), 1);

    for name in ["one", "two", "three"] {
        let _id = scene.site(name, &scene.bob, NOW);
    }
    assert_eq!([gone(NOW), gone(NOW), gone(NOW)], [2, 1, 0]);
}

/// #517: whoever goes on after the last one gets past the rows that cannot be read.
#[test]
fn the_next_empty_sites_come_after_the_last_ones() {
    let scene = Scene::new(3);
    let ids = ["one", "two", "three"].map(|name| scene.site(name, &scene.alice, NOW));
    scene
        .db
        .lock()
        .unwrap()
        .execute_batch(
            "PRAGMA ignore_check_constraints = ON;
             UPDATE sites SET visibility = 'x' WHERE name <> 'one';
             PRAGMA ignore_check_constraints = OFF;",
        )
        .unwrap();
    let batch = |after| {
        let limit = at_most(2);
        let batch = scene.db.delete_empty_sites(NOW, after, limit, NOW).unwrap();
        (batch.deleted, batch.last, batch.unreadable)
    };
    assert_eq!(batch(0), (1, Some(ids[1]), vec![ids[1]]));
    assert_eq!(batch(ids[1]), (0, Some(ids[2]), vec![ids[2]]));
    assert_eq!(batch(ids[2]), (0, None, vec![]));
    assert_eq!(batch(0), (0, Some(ids[2]), vec![ids[1], ids[2]]));
}

#[test]
fn a_draft_is_known_until_its_files_are_gone() {
    let scene = Scene::new(3);
    let db = &scene.db;
    assert_eq!(db.waiting_removals().unwrap(), WaitingRemovals::default());
    let id = scene.uploading("one", &scene.alice);
    assert!(db.knows_draft(&draft(id)).unwrap());
    assert!(!db.knows_draft(&draft(id + 1)).unwrap());
    done(db.delete_site(id, Whose::Everybody, &ctx(NOW + 7)));
    let later = scene.uploading("two", &scene.alice);
    done(db.delete_site(later, Whose::Everybody, &ctx(NOW + 8)));
    assert!(db.knows_draft(&draft(id)).unwrap());
    let waiting = WaitingRemovals {
        count: 2,
        oldest: Some(NOW + 7),
    };
    assert_eq!(db.waiting_removals().unwrap(), waiting);
    let first = db.site_removals(0, 1).unwrap()[0].id;
    assert!(db.removal_done(first).unwrap());
    assert!(!db.knows_draft(&draft(id)).unwrap());
}

#[test]
fn the_database_knows_its_store_and_what_should_be_in_it() {
    let scene = Scene::new(3);
    let db = &scene.db;
    assert_eq!(db.store_id().unwrap(), None);
    for id in [draft(1), draft(2)] {
        db.set_store_id(&id).unwrap();
        assert_eq!(db.store_id().unwrap(), Some(id));
    }
    // One on its way changes nothing yet, the last one counts, and it is gone as soon as there is an id.
    assert_eq!(db.next_store_id().unwrap(), None);
    for id in [draft(3), draft(4)] {
        db.begin_store_id(&id).unwrap();
        assert_eq!(db.next_store_id().unwrap(), Some(id));
        assert_eq!(db.store_id().unwrap(), Some(draft(2)));
    }
    db.set_store_id(&draft(4)).unwrap();
    assert_eq!(db.store_id().unwrap(), Some(draft(4)));
    assert_eq!(db.next_store_id().unwrap(), None);
    let _name = scene.site("name", &scene.alice, NOW);
    let (filling, publishing) = (
        scene.uploading("filling", &scene.alice),
        scene.uploading("online", &scene.bob),
    );
    let expected = || {
        let mut expected = db.expected_files().unwrap();
        expected.versions.sort_unstable();
        expected
    };
    let mut nothing_online = ExpectedFiles {
        sites: Vec::new(),
        versions: vec![(draft(filling), None), (draft(publishing), None)],
        leaving_sites: Vec::new(),
        leaving_drafts: Vec::new(),
    };
    assert_eq!(expected(), nothing_online);

    let week = Some(stuffcloud_core::lifetime::Lifetime::Preset(
        stuffcloud_core::lifetime::Preset::Week,
    ));
    let (ctx, version) = (ctx(NOW), draft(publishing));
    let place = ("example.org".to_owned(), "online".to_owned());
    done(db.begin_publish(publishing, &version, week, &scene.bob, &ctx));
    nothing_online.versions[1].1 = Some(place.clone());
    assert_eq!(expected(), nothing_online);
    let usage = SiteUsage {
        bytes: 0,
        files: 1,
        folders: 0,
    };
    done(db.finish_publish(publishing, &version, &usage, &ctx));
    done(db.delete_site(filling, Whose::Everybody, &ctx));
    let mut left = ExpectedFiles {
        sites: vec![place.clone()],
        versions: Vec::new(),
        leaving_sites: Vec::new(),
        leaving_drafts: vec![draft(filling)],
    };
    assert_eq!(expected(), left);
    done(db.delete_site(publishing, Whose::Everybody, &ctx));
    left.sites.clear();
    left.leaving_sites.push(place);
    assert_eq!(expected(), left);
}

/// #503: a pass that began before an entry was written does not see it.
#[test]
fn entries_after_the_last_one_are_for_the_next_pass() {
    let scene = Scene::new(3);
    let db = &scene.db;
    assert_eq!(db.last_site_removal().unwrap(), 0);
    for name in ["one", "two", "three"] {
        let id = scene.uploading(name, &scene.alice);
        done(db.delete_site(id, Whose::Everybody, &ctx(NOW)));
    }
    let all: Vec<i64> = db
        .site_removals(0, 9)
        .unwrap()
        .iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(all.len(), 3);
    assert_eq!(db.last_site_removal().unwrap(), all[2]);
    let up_to = |after, last| -> Vec<i64> {
        let entries = db.site_removals_up_to(after, last, 9).unwrap();
        entries.iter().map(|entry| entry.id).collect()
    };
    assert_eq!(up_to(0, all[1]), all[..2]);
    assert_eq!(up_to(all[0], all[1]), all[1..2]);
    assert_eq!(up_to(all[1], all[1]), [0; 0]);
}

/// #503: an admin sees such a site in the list, and has to be able to remove it.
#[test]
fn a_site_that_cannot_be_read_can_be_deleted() {
    for (column, files) in [("visibility", false), ("state", true)] {
        let scene = Scene::new(3);
        let db = &scene.db;
        let id = scene.uploading("one", &scene.alice);
        let good = scene.site("two", &scene.alice, NOW);
        {
            let conn = db.lock().unwrap();
            conn.pragma_update(None, "ignore_check_constraints", true)
                .unwrap();
            let changed = match column {
                "state" => conn.execute("UPDATE sites SET state = 'x' WHERE id = ?1", [id]),
                _ => conn.execute("UPDATE sites SET visibility = 'x' WHERE id = ?1", [id]),
            };
            assert_eq!(changed.unwrap(), 1, "{column}");
        }
        assert!(db.delete_site(id, Whose::Everybody, &ctx(NOW)).is_err());
        let target = SiteTarget::from;
        for readable in [good, good + 1] {
            let step = db
                .delete_unreadable_site(target(readable), &ctx(NOW))
                .unwrap();
            assert_eq!(step, SiteStep::NotFound);
        }
        let condition = Preconditions {
            if_match: Some(stuffcloud_core::etag::Condition::Any),
            ..Preconditions::default()
        };
        let refused = SiteTarget {
            id,
            preconditions: Some(&condition),
        };
        let step = db.delete_unreadable_site(refused, &ctx(NOW)).unwrap();
        assert_eq!(step, SiteStep::PreconditionFailed);
        let dry = WriteContext {
            dry_run: true,
            ..ctx(NOW)
        };
        done(db.delete_unreadable_site(target(id), &dry));
        assert_eq!(db.site_removals(0, 9).unwrap(), []);
        done(db.delete_unreadable_site(target(id), &ctx(NOW)));
        let step = db.delete_unreadable_site(target(id), &ctx(NOW)).unwrap();
        assert_eq!(step, SiteStep::NotFound);
        // What it may have left is written down to be removed, under its name only when it can be there.
        let removals = db.site_removals(0, 9).unwrap();
        assert_eq!(removals.len(), 1);
        assert_eq!(removals[0].draft, Some(draft(id)));
        let place = files.then(|| ("example.org".to_owned(), "one".to_owned()));
        assert_eq!(removals[0].site, place);
    }
}

#[test]
fn while_an_archive_is_unpacked_only_it_gets_room() {
    let scene = Scene::new(3);
    let id = scene.site("one", &scene.alice, NOW);
    done(
        scene
            .db
            .start_filling(id, &draft(id), &scene.alice, &ctx(NOW)),
    );
    let room = |filling| {
        let request = UploadRequest {
            site: id,
            draft: &draft(id),
            filling,
            needs: content(10),
            now: NOW,
        };
        scene.db.reserve_upload(&request, &scene.alice).unwrap()
    };
    assert_eq!(room(false), UploadRoom::Refused(Refusal::Filling));
    assert!(matches!(room(true), UploadRoom::Reserved(_)));
    assert_eq!(scene.uses(&scene.alice).bytes, 10);
    done(scene.db.finish_filling(id, &draft(id), &ctx(NOW)));
    assert_eq!(room(true), UploadRoom::Refused(Refusal::NoVersion));
    assert!(matches!(room(false), UploadRoom::Reserved(_)));
    let end = Some(stuffcloud_core::lifetime::Lifetime::Preset(
        stuffcloud_core::lifetime::Preset::Hour,
    ));
    done(
        scene
            .db
            .begin_publish(id, &draft(id), end, &scene.alice, &ctx(NOW)),
    );
    assert_eq!(room(true), UploadRoom::Refused(Refusal::Publishing));
}
