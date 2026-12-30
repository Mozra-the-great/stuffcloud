//! Tests of [`crate::hosting_periods`].

use proptest::prelude::*;
use stuffcloud_core::account::Login;
use stuffcloud_core::admin_account::{AccountState, AdminAccountSpec};
use stuffcloud_core::hosting_period::CLOCK_SLACK_MS;
use stuffcloud_core::lifetime::{End, Lifetime, Preset};
use stuffcloud_core::session::UserKind;
use stuffcloud_core::site_request::{HostingFilter, SiteQuery};
use stuffcloud_core::site_state::SiteState;
use stuffcloud_core::zone::Domain;

use super::*;
use crate::routes::served;
use crate::store::Preconditions;
use crate::{
    Change, PersonWrite, ServiceWrite, Site, SiteOwner, SiteStep, SiteUsage, Whose, ZoneWrite,
};

const NOW: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// Written out a second time.
const PERIOD_MS: i64 = 7 * DAY;

const NONE: HostingMoves = HostingMoves {
    lost_sites: 0,
    lost_accounts: 0,
    until: None,
    returned_sites: 0,
    returned_accounts: 0,
};

const fn lost(sites: u64, accounts: u64, until: (i64, i64)) -> HostingMoves {
    HostingMoves {
        lost_sites: sites,
        lost_accounts: accounts,
        until: Some(until),
        ..NONE
    }
}

const fn returned(sites: u64, accounts: u64) -> HostingMoves {
    HostingMoves {
        returned_sites: sites,
        returned_accounts: accounts,
        ..NONE
    }
}

fn ctx(now: i64, dry_run: bool) -> WriteContext {
    WriteContext {
        now,
        actor: Some("user:1/session".to_owned()),
        dry_run,
    }
}

fn login(name: &str) -> Login {
    Login::parse(name).unwrap()
}

/// Two zones where users host: 1 `example.org` and 2 `example.net`.
struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
    alice: i64,
    bob: i64,
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::tests::migrated(&dir.path().join("hosting.sqlite3"));
        let user = |name| {
            db.create_user(name, UserKind::Person, Role::User, None, 1)
                .unwrap()
                .id
        };
        let (alice, bob) = (user("alice"), user("bob"));
        let scene = Self {
            _dir: dir,
            db,
            alice,
            bob,
        };
        for domain in ["example.org", "example.net"] {
            assert_eq!(scene.users(domain, true, NOW), NONE);
        }
        scene
    }

    fn put(&self, domain: &str, zone: &Zone, now: i64, dry_run: bool) -> HostingMoves {
        let none = Preconditions::default();
        let domain = Domain::parse(domain).unwrap();
        match self
            .db
            .put_zone(&domain, zone, None, &none, &ctx(now, dry_run))
            .unwrap()
        {
            ZoneWrite::Written(written) => *written.hosting.unwrap(),
            _ => panic!("the write was refused"),
        }
    }

    /// Lets users host in the zone, or only admins.
    fn users(&self, domain: &str, may: bool, now: i64) -> HostingMoves {
        self.put(domain, &zone(may), now, false)
    }

    /// Gives a person another role.
    fn role(&self, name: &str, role: Role, now: i64, dry_run: bool) -> HostingMoves {
        self.person(name, role, AccountState::Active, now, dry_run)
            .0
    }

    /// The same, with the sites that go offline and come back at once.
    fn person(
        &self,
        name: &str,
        role: Role,
        state: AccountState,
        now: i64,
        dry_run: bool,
    ) -> (HostingMoves, (u64, u64)) {
        let spec = AdminAccountSpec { role, state };
        let none = Preconditions::default();
        match self
            .db
            .put_person(&login(name), spec, None, &none, &ctx(now, dry_run))
            .unwrap()
        {
            PersonWrite::Written { hosting, sites, .. } => (hosting, (sites.offline, sites.online)),
            _ => panic!("the write was refused"),
        }
    }

    /// A site in the zone with this number.
    fn site_in(&self, zone: i64, name: &str, owner: i64, state: &str) -> i64 {
        let conn = self.db.lock().unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at,
                                    first_published_at, state, expires_at, grace_from)
                 VALUES (?1, ?2, 1, ?3, 'internal', 1, 1, iif(?4 = 'draft', NULL, 1), ?4,
                         iif(?4 = 'expired', 1, NULL), iif(?4 = 'expired', 1, NULL))",
                params![zone, name, owner, state],
            )
            .unwrap();
        conn.last_insert_rowid()
    }

    /// A published site in `example.org`.
    fn site(&self, name: &str, owner: i64) -> i64 {
        self.site_in(1, name, owner, "published")
    }

    fn read(&self, id: i64) -> Site {
        self.db.site_by_id(id, Whose::Everybody).unwrap().unwrap()
    }

    /// `(since, until, over)` as the site says it.
    fn loss(&self, id: i64) -> Option<(i64, i64, bool)> {
        let loss = self.read(id).hosting_lost?;
        Some((loss.since, loss.until, loss.over))
    }

    /// The sites that are served, by name.
    fn served(&self) -> Vec<String> {
        let routes = self.db.serving().unwrap().routes;
        let files = routes.into_values().flatten();
        let mut names: Vec<String> = files
            .map(|file| file.split('.').next().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }

    fn pass(&self, now: i64) -> HostingPass {
        self.db.settle_hosting(now, true).unwrap()
    }

    fn quiet(&self, now: i64) {
        assert_eq!(self.pass(now), HostingPass::default(), "{now}");
    }

    fn sql(&self, sql: &str) {
        self.db.lock().unwrap().execute_batch(sql).unwrap();
    }

    fn number(&self, sql: &str) -> i64 {
        let conn = self.db.lock().unwrap();
        conn.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    /// The audit rows about sites: which, what, and by whom.
    fn audit(&self) -> Vec<(i64, String, Option<String>)> {
        let rows = self.db.audit_log().unwrap().into_iter();
        rows.filter(|row| row.kind == SITE_KIND)
            .map(|row| (row.key.parse().unwrap(), row.action, row.actor))
            .collect()
    }

    fn due(&self, round: Round, now: i64) -> Vec<i64> {
        self.db.due_hosting_notices(round, 10, now).unwrap()
    }
}

/// A zone where users host, or only admins do.
fn zone(users: bool) -> Zone {
    let roles = if users {
        vec![Role::User, Role::Moderator, Role::Admin]
    } else {
        vec![Role::Admin]
    };
    Zone {
        enabled: true,
        hosting_roles: roles,
        ..Zone::default()
    }
}

const ENDED: HostingPass = HostingPass {
    found: NONE,
    ended: 1,
    resumed: 0,
};

/// The number of the core is written out in the migration.
#[test]
fn the_table_and_the_core_agree_on_the_time() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let _moves = scene.users("example.org", false, NOW);
    assert_eq!(
        scene.loss(garden),
        Some((NOW, NOW + STAYS_ONLINE_MS, false))
    );
    scene.sql(&format!(
        "UPDATE hosting_periods SET used_ms = {STAYS_ONLINE_MS}"
    ));
    assert_eq!(scene.loss(garden), Some((NOW, NOW, false)));
    let conn = scene.db.lock().unwrap();
    assert!(
        conn.execute("UPDATE hosting_periods SET used_ms = used_ms + 1", [])
            .is_err()
    );
}

#[test]
fn a_site_stays_for_seven_days_goes_offline_and_comes_back() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let other = scene.site("other", scene.bob);
    scene.quiet(NOW);
    let before = scene.read(garden);
    assert_eq!(before.hosting_lost, None);

    let until = NOW + PERIOD_MS;
    let all = lost(2, 2, (until, until));
    assert_eq!(scene.put("example.org", &zone(false), NOW, true), all);
    assert_eq!(scene.read(garden), before, "a dry run changes nothing");
    assert_eq!(scene.users("example.org", false, NOW), all);
    let after = scene.read(garden);
    assert_eq!(
        after.hosting_lost,
        Some(HostingLoss {
            cause: LossCause::Zone,
            since: NOW,
            until,
            over: false,
        })
    );
    assert_ne!(after.etag(), before.etag());
    assert_eq!((after.state, after.updated_at), (before.state, 1));
    // The same request again, and another change of the zone.
    assert_eq!(scene.users("example.org", false, NOW + 1), NONE);

    scene.quiet(until - 1);
    assert_eq!(scene.served(), ["garden", "other"]);
    let counted = served().writes;
    let both = HostingPass { ended: 2, ..ENDED };
    assert_eq!(scene.pass(until), both);
    assert_eq!(
        served().writes.wrapping_sub(counted),
        1,
        "the routes follow"
    );
    assert_eq!(scene.served(), Vec::<String>::new());
    assert_eq!(scene.loss(garden), Some((NOW, until, true)));
    assert_eq!(scene.read(garden).state, SiteState::Published);
    assert_ne!(scene.read(garden).etag(), after.etag());
    scene.quiet(until + 1);
    // Nothing is deleted, however long it takes.
    scene.quiet(until + 1000 * DAY);
    assert_eq!(scene.number("SELECT count(*) FROM sites"), 2);

    assert_eq!(
        scene.users("example.org", true, until + 2000 * DAY),
        returned(2, 2)
    );
    assert_eq!(scene.served(), ["garden", "other"]);
    assert_eq!(scene.read(garden).etag(), before.etag());
    let admin = || Some("user:1/session".to_owned());
    let row = |id: i64, action: &str, actor| (id, action.to_owned(), actor);
    assert_eq!(
        scene.audit(),
        [
            row(garden, "site.hosting_lost", admin()),
            row(other, "site.hosting_lost", admin()),
            row(garden, "site.hosting_ended", None),
            row(other, "site.hosting_ended", None),
            row(garden, "site.hosting_returned", admin()),
            row(other, "site.hosting_returned", admin()),
        ]
    );
}

#[test]
fn only_the_zone_that_changes_is_looked_at() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let elsewhere = scene.site_in(2, "elsewhere", scene.alice, "published");
    let until = NOW + PERIOD_MS;
    assert_eq!(
        scene.users("example.org", false, NOW),
        lost(1, 1, (until, until))
    );
    assert_eq!(scene.loss(elsewhere), None);
    // Both sites of one account, with days of their own.
    let later = NOW + DAY;
    assert_eq!(
        scene.users("example.net", false, later),
        lost(1, 1, (until + DAY, until + DAY))
    );
    assert_eq!(scene.loss(garden), Some((NOW, until, false)));
    assert_eq!(scene.pass(until), ENDED);
    assert_eq!(scene.served(), ["elsewhere"]);
}

#[test]
fn an_allow_list_counts_too() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    let other = scene.site("other", scene.bob);
    let only = |names: &[&str]| Zone {
        hosting_accounts: Some(names.iter().map(|&name| name.to_owned()).collect()),
        ..zone(true)
    };
    let until = NOW + PERIOD_MS;
    let to_alice = scene.put("example.org", &only(&["alice"]), NOW, false);
    assert_eq!(to_alice, lost(1, 1, (until, until)));
    assert_eq!(scene.loss(other), Some((NOW, until, false)));
    // Another role helps nobody who is not on the list.
    assert_eq!(scene.role("bob", Role::Admin, NOW, false), NONE);
    let swapped = scene.put("example.org", &only(&["bob"]), NOW, false);
    assert_eq!(
        swapped,
        HostingMoves {
            returned_sites: 1,
            returned_accounts: 1,
            ..lost(1, 1, (until, until))
        }
    );
}

#[test]
fn a_change_of_the_role_counts_for_all_sites_of_the_account() {
    let scene = Scene::new();
    let moderators = Zone {
        hosting_roles: vec![Role::Moderator, Role::Admin],
        ..zone(true)
    };
    for domain in ["example.org", "example.net"] {
        assert_eq!(scene.put(domain, &moderators, NOW, false), NONE);
    }
    assert_eq!(scene.role("alice", Role::Moderator, NOW, false), NONE);
    let garden = scene.site("garden", scene.alice);
    let _second = scene.site_in(2, "second", scene.alice, "published");
    let until = NOW + PERIOD_MS;
    let all = lost(2, 1, (until, until));
    assert_eq!(scene.role("alice", Role::User, NOW, true), all);
    assert_eq!(scene.loss(garden), None);
    assert_eq!(scene.role("alice", Role::User, NOW, false), all);
    assert_eq!(
        scene.read(garden).hosting_lost.unwrap().cause,
        LossCause::Role
    );
    let again = scene.role("alice", Role::Admin, NOW + DAY, false);
    assert_eq!(again, returned(2, 1));
    assert_eq!(scene.loss(garden), None);
    // The other way to set a role.
    let _change = scene
        .db
        .set_role(scene.alice, Role::User, Some("operator"), NOW + 2 * DAY)
        .unwrap();
    assert_eq!(
        scene.loss(garden),
        Some((NOW + 2 * DAY, until + DAY, false))
    );
    let last = scene.audit().pop().unwrap();
    assert_eq!(last.2.as_deref(), Some("operator"));
}

#[test]
fn a_service_account_has_the_same_days() {
    let scene = Scene::new();
    let put = |role, now, dry_run| {
        let none = Preconditions::default();
        let robot = login("robot");
        match scene
            .db
            .put_service_account(&robot, role, &none, &ctx(now, dry_run))
            .unwrap()
        {
            ServiceWrite::Written {
                change,
                current,
                hosting,
                ..
            } => (change, current.id, *hosting),
            _ => panic!("the write was refused"),
        }
    };
    let (_created, robot, moves) = put(Role::Moderator, NOW, false);
    assert_eq!(moves, NONE);
    let before = served().answers;
    assert_eq!(put(Role::Moderator, NOW, false).0, Change::Unchanged);
    assert_eq!(served().answers, before, "it has no sites");
    let garden = scene.site("garden", robot);
    let moderators = Zone {
        hosting_roles: vec![Role::Moderator],
        ..zone(true)
    };
    assert_eq!(scene.put("example.org", &moderators, NOW, false), NONE);

    let until = NOW + PERIOD_MS;
    let before = served().answers;
    let all = lost(1, 1, (until, until));
    assert_eq!(put(Role::User, NOW, true).2, all);
    assert_eq!(scene.loss(garden), None);
    assert_eq!(put(Role::User, NOW, false).2, all);
    assert_eq!(served().answers, before, "nothing goes offline now");
    // Whoever asks again hears "done" only when the routes say the same.
    assert_eq!(put(Role::User, NOW, false).0, Change::Unchanged);
    assert_eq!(served().answers.wrapping_sub(before), 1);

    assert_eq!(scene.pass(until), ENDED);
    let before = served().answers;
    assert_eq!(
        put(Role::Moderator, until, false),
        (Change::Updated, robot, returned(1, 1))
    );
    assert_eq!(served().answers.wrapping_sub(before), 1, "it comes back");
    // All days were used up.
    let gone = put(Role::User, until + DAY, false).2;
    assert_eq!(gone, lost(1, 1, (until + DAY, until + DAY)));
    assert_eq!(served().answers.wrapping_sub(before), 2);
    assert_eq!(scene.served(), Vec::<String>::new());
}

/// Whoever takes the right away and gives it back again and again does not keep the site online.
#[test]
fn a_right_that_comes_and_goes_does_not_add_days() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let mut now = NOW;
    for round in 1..7 {
        let _lost = scene.users("example.org", false, now);
        scene.quiet(now + DAY - 1);
        now += DAY;
        assert_eq!(scene.users("example.org", true, now), returned(1, 1));
        assert_eq!(
            scene.number("SELECT used_ms FROM hosting_periods"),
            round * DAY
        );
        now += HOUR;
    }
    let end = now + DAY;
    assert_eq!(
        scene.users("example.org", false, now),
        lost(1, 1, (end, end))
    );
    scene.quiet(end - 1);
    assert_eq!(scene.pass(end), ENDED);
    let _back = scene.users("example.org", true, end);
    assert_eq!(scene.served(), ["garden"]);
    // Nothing is left, so it is offline at once, and a dry run says so.
    let gone = lost(1, 1, (end + 1, end + 1));
    assert_eq!(scene.put("example.org", &zone(false), end + 1, true), gone);
    assert_eq!(scene.served(), ["garden"]);
    assert_eq!(scene.users("example.org", false, end + 1), gone);
    assert_eq!(scene.served(), Vec::<String>::new());
    assert_eq!(scene.loss(garden), Some((end + 1, end + 1, true)));
    let rows = scene.audit();
    let last: Vec<&str> = rows
        .iter()
        .rev()
        .take(2)
        .map(|row| row.1.as_str())
        .collect();
    assert_eq!(last, [SITE_HOSTING_ENDED, SITE_HOSTING_LOST]);

    // After seven days with the right all of it is there again, whether a pass has cleaned up or not.
    let back = end + DAY;
    let _back = scene.users("example.org", true, back);
    scene.quiet(back + PERIOD_MS - 1);
    assert_eq!(scene.number("SELECT count(*) FROM hosting_periods"), 1);
    let dry = |now| scene.put("example.org", &zone(false), now, true);
    let short = back + PERIOD_MS - 1;
    assert_eq!(dry(short), lost(1, 1, (short, short)));
    let long = back + PERIOD_MS;
    let whole = lost(1, 1, (long + PERIOD_MS, long + PERIOD_MS));
    assert_eq!(dry(long), whole);
    scene.quiet(long);
    assert_eq!(scene.number("SELECT count(*) FROM hosting_periods"), 0);
    assert_eq!(dry(long), whole);
}

#[test]
fn sites_that_end_at_different_times_are_counted_together() {
    let scene = Scene::new();
    let old = scene.site("old", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    let _back = scene.users("example.org", true, NOW + DAY);
    let _new = scene.site("new", scene.alice);
    let _other = scene.site("other", scene.bob);
    let now = NOW + 2 * DAY;
    assert_eq!(
        scene.users("example.org", false, now),
        lost(3, 2, (now + 6 * DAY, now + PERIOD_MS))
    );
    assert_eq!(scene.loss(old), Some((now, now + 6 * DAY, false)));
}

/// The pass finds what no write has said: an update from a version without this, or a change outside of the app.
#[test]
fn a_right_that_is_missing_without_a_word_is_found() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    scene.sql("UPDATE sites SET grace_from = 5, expires_at = 1");
    scene.sql("INSERT INTO instance_state (name, value) VALUES ('grace_clock_shows', '77')");
    let roles = |roles: &str| {
        scene.sql(&format!(
            "UPDATE zones SET hosting_roles = '{roles}' WHERE dns_name = 'example.org'"
        ));
    };
    roles("admin");
    let until = NOW + PERIOD_MS;
    let found = HostingPass {
        found: lost(1, 1, (until, until)),
        ..HostingPass::default()
    };
    assert_eq!(scene.pass(NOW), found);
    assert_eq!(
        scene.read(garden).hosting_lost.unwrap().cause,
        LossCause::Unknown
    );
    assert_eq!(scene.pass(until), ENDED);
    assert_eq!(scene.read(garden).grace_from, Some(5));
    roles("admin user");
    let found = HostingPass {
        found: returned(1, 1),
        ..HostingPass::default()
    };
    assert_eq!(scene.pass(until + 1), found);
    assert_eq!(scene.served(), ["garden"]);
    // Nobody could extend it, so how long it is kept counts anew.
    assert_eq!(scene.read(garden).grace_from, Some(77));
    assert_eq!(scene.audit().pop().unwrap().2, None);
}

/// What this build cannot read says nothing about a right: nothing goes offline for it.
#[test]
fn a_zone_or_a_role_that_cannot_be_read_changes_nothing() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    let _other = scene.site_in(2, "other", scene.bob, "published");
    scene.sql(
        "PRAGMA ignore_check_constraints = ON;
         UPDATE zones SET hosting_roles = 'wizard' WHERE id = 1;
         UPDATE users SET role = 'wizard' WHERE login = 'bob';
         PRAGMA ignore_check_constraints = OFF;",
    );
    scene.quiet(NOW);
    assert_eq!(scene.number("SELECT count(*) FROM hosting_periods"), 0);
}

/// A site in any state has its days, but the answers count only those that visitors see. It stays offline for its own reason.
#[test]
fn a_site_that_is_offline_anyway_stays_so() {
    let scene = Scene::new();
    for state in ["draft", "unpublished", "expired"] {
        let _id = scene.site_in(1, state, scene.alice, state);
    }
    assert_eq!(scene.users("example.org", false, NOW), NONE);
    assert_eq!(scene.number("SELECT count(*) FROM hosting_periods"), 3);
    let all = HostingPass { ended: 3, ..ENDED };
    assert_eq!(scene.pass(NOW + PERIOD_MS), all);
    assert_eq!(scene.users("example.org", true, NOW + PERIOD_MS), NONE);
    assert_eq!(scene.served(), Vec::<String>::new());
    let offline = "SELECT count(*) FROM sites WHERE state <> 'published'";
    assert_eq!(scene.number(offline), 3);
}

/// A version that was being published when the right went is served for the days that are left, and no new one is begun.
#[test]
fn a_publish_on_its_way_is_finished_and_no_other_begins() {
    let scene = Scene::new();
    let garden = scene.site_in(1, "garden", scene.alice, "draft");
    let owner = SiteOwner::Session {
        user_id: scene.alice,
    };
    let draft = "0".repeat(32);
    let step = |step: Result<SiteStep, DbError>| match step.unwrap() {
        SiteStep::Done(_, site) => Ok(site),
        SiteStep::Denied(denial) => Err(denial),
        _ => panic!("the step was refused"),
    };
    let at = ctx(NOW, false);
    let week = Some(Lifetime::Preset(Preset::Month));
    let _started = step(scene.db.start_version(garden, &draft, &owner, &at)).unwrap();
    let _begun = step(scene.db.begin_publish(garden, &draft, week, &owner, &at)).unwrap();
    assert_eq!(scene.users("example.org", false, NOW), NONE);
    assert_eq!(scene.due(Round::First, NOW), Vec::<i64>::new());
    let usage = SiteUsage {
        bytes: 1,
        files: 1,
        folders: 0,
    };
    let _done = step(scene.db.finish_publish(garden, &draft, &usage, &at)).unwrap();
    assert_eq!(scene.served(), ["garden"]);
    assert_eq!(scene.loss(garden), Some((NOW, NOW + PERIOD_MS, false)));
    assert_eq!(scene.due(Round::First, NOW), [scene.alice]);
    let next = "1".repeat(32);
    let refused = step(scene.db.start_version(garden, &next, &owner, &at));
    assert_eq!(
        refused.unwrap_err(),
        stuffcloud_core::hosting::HostingDenial::NotAllowedHere
    );
    // Nor does a new end keep it online.
    let longer = scene
        .db
        .set_lifetime(garden, Lifetime::Preset(Preset::Month), &owner, &at);
    assert!(step(longer).is_err());
    assert_eq!(scene.pass(NOW + PERIOD_MS), ENDED);
    assert_eq!(scene.served(), Vec::<String>::new());
}

/// A disabled account and a zone that is switched off are reasons of their own. The days go on meanwhile.
#[test]
fn the_other_reasons_do_not_stop_the_days() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let set = |state, now| scene.person("alice", Role::User, state, now, false);
    assert_eq!(set(AccountState::Disabled, NOW), (NONE, (1, 0)));
    assert_eq!(scene.loss(garden), None, "it has the right");
    let off = Zone {
        enabled: false,
        ..zone(false)
    };
    let until = NOW + PERIOD_MS;
    assert_eq!(
        scene.put("example.org", &off, NOW, false),
        lost(1, 1, (until, until))
    );
    assert_eq!(scene.due(Round::First, NOW), Vec::<i64>::new());
    assert_eq!(scene.pass(until), ENDED);
    assert_eq!(set(AccountState::Active, until), (NONE, (0, 0)));
    let on = scene.users("example.org", false, until);
    assert_eq!(on, NONE);
    assert_eq!(scene.served(), Vec::<String>::new());
    let back = scene.role("alice", Role::Admin, until, false);
    assert_eq!(back, returned(1, 1));
    assert_eq!(scene.served(), ["garden"]);
}

/// A new role that takes sites offline or brings them back at once says so, and the answer waits for the routes.
#[test]
fn a_role_that_counts_at_once_says_so() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    let _admins = scene.users("example.org", false, NOW);
    let set = |role, now| {
        let before = served().answers;
        let (_moves, sites) = scene.person("alice", role, AccountState::Active, now, false);
        (sites, served().answers.wrapping_sub(before))
    };
    assert_eq!(set(Role::Moderator, NOW), ((0, 0), 0));
    let until = NOW + PERIOD_MS;
    assert_eq!(scene.pass(until), ENDED);
    assert_eq!(set(Role::Admin, until), ((0, 1), 1));
    assert_eq!(set(Role::User, until), ((1, 0), 1));
}

/// The clocks: nothing stays online for ever, and a wrong one is made good.
#[test]
fn a_clock_that_is_wrong_for_a_while_is_made_good() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    let now = NOW + DAY;
    for hour in 0..=24 {
        scene.quiet(NOW + hour * HOUR);
    }
    assert_eq!(scene.pass(NOW + 400 * DAY), ENDED);
    assert_eq!(scene.served(), Vec::<String>::new());
    // Far behind: nothing comes back for that.
    scene.quiet(0);
    scene.quiet(now - 1);
    let resumed = HostingPass {
        resumed: 1,
        ..HostingPass::default()
    };
    assert_eq!(scene.pass(now + MINUTE), resumed);
    assert_eq!(scene.served(), ["garden"]);
    assert_eq!(scene.loss(garden), Some((NOW, NOW + PERIOD_MS, false)));
    assert_eq!(
        scene.audit().pop().unwrap(),
        (garden, SITE_HOSTING_RESUMED.to_owned(), None)
    );
    assert_eq!(scene.pass(NOW + PERIOD_MS), ENDED);
}

/// Several wrong looks, with the end between them.
#[test]
fn an_end_under_a_clock_that_stays_ahead_is_made_good() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    for hour in 0..5 * 24 {
        scene.quiet(NOW + hour * HOUR);
    }
    let ahead = NOW + 7 * DAY - 2 * MINUTE;
    for minute in 0..2 {
        scene.quiet(ahead + minute * MINUTE);
    }
    assert_eq!(scene.pass(ahead + 2 * MINUTE), ENDED);
    assert_eq!(scene.served(), Vec::<String>::new());
    let resumed = HostingPass {
        resumed: 1,
        ..HostingPass::default()
    };
    assert_eq!(scene.pass(NOW + 5 * DAY + HOUR), resumed);
    assert_eq!(scene.served(), ["garden"]);
    assert_eq!(scene.loss(garden), Some((NOW, NOW + PERIOD_MS, false)));
}

/// The clock was a year ahead when the right came back.
#[test]
fn a_return_under_a_clock_that_is_ahead_costs_no_days_later() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    scene.quiet(NOW);
    let year = NOW + 365 * DAY;
    assert_eq!(scene.pass(year), ENDED);
    assert_eq!(scene.users("example.org", true, year), returned(1, 1));
    scene.quiet(NOW + HOUR);
    let dry = |now| scene.put("example.org", &zone(false), now, true);
    let end = NOW + HOUR + PERIOD_MS;
    assert_eq!(dry(NOW + 2 * HOUR), lost(1, 1, (end, end)));
    let later = NOW + 90 * DAY;
    scene.quiet(later);
    let end = later + PERIOD_MS;
    assert_eq!(
        scene.users("example.org", false, later),
        lost(1, 1, (end, end))
    );
    assert_eq!(scene.due(Round::First, later), [scene.alice]);
}

/// All days are used up, the right is back, and the device restarts with a clock at 1970, or far ahead. The start forgets nothing for that.
#[test]
fn a_start_with_a_wrong_clock_gives_no_days_back() {
    for wrong in [0, NOW + 400 * DAY] {
        let scene = Scene::new();
        let _garden = scene.site("garden", scene.alice);
        let _lost = scene.users("example.org", false, NOW);
        let back = NOW + PERIOD_MS;
        assert_eq!(scene.pass(back), ENDED);
        assert_eq!(scene.users("example.org", true, back), returned(1, 1));
        let start = |now| scene.db.settle_hosting(now, false).unwrap();
        assert_eq!(start(wrong), HostingPass::default());
        let now = back + DAY;
        assert_eq!(start(now), HostingPass::default());
        scene.quiet(now);
        let gone = lost(1, 1, (now, now));
        assert_eq!(scene.users("example.org", false, now), gone, "{wrong}");
        assert_eq!(scene.served(), Vec::<String>::new());
    }
}

/// A write that came while the pass waited for the database is a little later than the pass, and a clock goes back by a small step.
#[test]
fn a_return_a_moment_after_the_pass_is_no_wrong_clock() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    // The app did not run, so the running clock has seen nothing.
    let back = NOW + 6 * DAY;
    let _back = scene.users("example.org", true, back);
    let used = || scene.number("SELECT used_ms FROM hosting_periods");
    scene.quiet(back - MINUTE);
    assert_eq!(used(), 6 * DAY);
    scene.quiet(back - MINUTE - 1);
    assert_eq!(used(), 0);
}

/// A device without a battery clock starts after the update, and the time of day comes a moment later from the network.
#[test]
fn a_start_before_the_clock_is_set_begins_no_days() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let other = scene.site_in(2, "other", scene.alice, "published");
    let _lost = scene.users("example.net", false, NOW - 20 * DAY);
    let roles = |zone: &str, roles: &str| {
        scene.sql(&format!(
            "UPDATE zones SET hosting_roles = '{roles}' WHERE dns_name = '{zone}'"
        ));
    };
    roles("example.org", "admin");
    let start = |now| scene.db.settle_hosting(now, false).unwrap();
    assert_eq!(start(NOW - 19 * DAY), HostingPass::default());
    assert_eq!(scene.loss(garden), None);
    // What has begun ends, and what is right again comes back.
    assert_eq!(start(NOW), ENDED);
    assert_eq!(scene.served(), ["garden"]);
    roles("example.net", "admin user");
    let found = HostingPass {
        found: returned(1, 1),
        ..HostingPass::default()
    };
    assert_eq!(start(NOW), found);
    assert_eq!(scene.loss(other), None);
    let until = NOW + PERIOD_MS;
    assert_eq!(scene.pass(NOW).found, lost(1, 1, (until, until)));
    assert_eq!(scene.loss(garden), Some((NOW, until, false)));
}

/// When the end cannot be written, the site is offline all the same.
#[test]
fn an_end_that_cannot_be_written_takes_the_site_offline() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    let full = "CREATE TRIGGER full BEFORE UPDATE ON hosting_periods BEGIN SELECT RAISE(ABORT, 'full'); END";
    scene.sql(full);
    let until = NOW + PERIOD_MS;
    scene.quiet(until - 1);
    assert!(scene.db.settle_hosting(until, true).is_err());
    assert_eq!(scene.served(), Vec::<String>::new());
    scene.sql("DROP TRIGGER full");
    // A clock that was ahead at that moment does no harm once a pass succeeds.
    scene.quiet(until - 1);
    assert_eq!(scene.served(), ["garden"]);
}

#[test]
fn a_start_in_the_future_ends_after_a_day_more_of_running() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    // The clock counts from a reading of some time ago.
    scene.sql(&format!(
        "INSERT INTO instance_state (name, value)
         VALUES ('hosting_clock_shows', '1000'), ('hosting_clock_read_at', '{NOW}')"
    ));
    let _lost = scene.users("example.org", false, NOW + 1000 * DAY);
    assert_eq!(scene.number("SELECT lost_from FROM hosting_periods"), 1000);
    let end = NOW + PERIOD_MS + CLOCK_SLACK_MS;
    let mut now = NOW;
    while now < end {
        scene.quiet(now);
        now += HOUR;
    }
    assert_eq!(scene.pass(end), ENDED);
    assert!(scene.loss(garden).unwrap().2);
    // Also when the time of day says that it has not begun, or runs.
    for now in [end + 1, NOW + 1001 * DAY, end + 2] {
        scene.quiet(now);
    }
}

/// The clock stands still while there is nothing to count.
#[test]
fn a_pass_without_work_writes_nothing() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    scene.quiet(NOW);
    let clock = "SELECT count(*) FROM instance_state WHERE name LIKE 'hosting_clock%'";
    assert_eq!(scene.number(clock), 0);
    let _lost = scene.users("example.org", false, NOW);
    scene.quiet(NOW);
    assert_eq!(scene.number(clock), 2);
}

/// It is over at the start too, before anything is served.
#[test]
fn a_period_that_ended_while_nothing_ran_is_over_at_the_next_look() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("restart.sqlite3");
    let db = crate::tests::migrated(&path);
    let scene = Scene {
        alice: db
            .create_user("alice", UserKind::Person, Role::User, None, 1)
            .unwrap()
            .id,
        _dir: dir,
        db,
        bob: 0,
    };
    let _new = scene.users("example.org", true, NOW);
    let _garden = scene.site("garden", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    let again = Database::open(&path).unwrap();
    assert_eq!(again.settle_hosting(NOW + PERIOD_MS, true).unwrap(), ENDED);
    assert_eq!(scene.served(), Vec::<String>::new());
}

#[test]
fn the_list_can_show_only_them() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let other = scene.site_in(2, "other", scene.alice, "published");
    let back = scene.site_in(2, "back", scene.bob, "published");
    let _lost = scene.users("example.org", false, NOW);
    let _lost = scene.users("example.net", false, NOW);
    let _back = scene.users("example.net", true, NOW);
    let list = |whose, hosting| {
        let query = SiteQuery {
            hosting,
            ..SiteQuery::default()
        };
        let page = scene.db.sites_page(whose, &query).unwrap();
        page.sites
            .iter()
            .map(|(site, _)| site.id)
            .collect::<Vec<_>>()
    };
    let everybody = Whose::Everybody;
    assert_eq!(list(everybody, None), [garden, other, back]);
    assert_eq!(list(everybody, Some(HostingFilter::Lost)), [garden]);
    assert_eq!(list(everybody, Some(HostingFilter::Allowed)), [other, back]);
    let bob = Whose::Account(scene.bob);
    assert_eq!(list(bob, Some(HostingFilter::Lost)), Vec::<i64>::new());
}

#[test]
fn a_site_that_is_deleted_takes_its_row_along() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    let _step = scene
        .db
        .delete_site(garden, Whose::Everybody, &ctx(NOW, false))
        .unwrap();
    assert_eq!(scene.number("SELECT count(*) FROM hosting_periods"), 0);
}

#[test]
fn the_owner_is_told_once_about_all_sites() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    let _second = scene.site_in(2, "second", scene.alice, "published");
    let _hidden = scene.site_in(1, "hidden", scene.alice, "unpublished");
    let _other = scene.site("other", scene.bob);
    assert_eq!(scene.due(Round::First, NOW), Vec::<i64>::new());
    let _lost = scene.users("example.org", false, NOW);
    let _lost = scene.users("example.net", false, NOW + 5);
    let now = NOW + 6;
    let (alice, bob) = (scene.alice, scene.bob);
    assert_eq!(scene.due(Round::First, now), [alice, bob]);
    assert_eq!(
        scene.db.due_hosting_notices(Round::First, 1, now).unwrap(),
        [alice]
    );
    assert_eq!(scene.due(Round::Again, now), Vec::<i64>::new());

    let begin = |user_id, now| scene.db.begin_hosting_notice(user_id, now).unwrap();
    let notice = begin(alice, now).unwrap();
    assert_eq!(
        (notice.user_id, notice.sites, notice.until, notice.failures),
        (alice, 2, NOW + PERIOD_MS, 0)
    );
    // Nobody makes the same attempt until its time is over.
    assert_eq!(begin(alice, now), None);
    assert_eq!(scene.due(Round::First, now), [bob]);
    let again = now + NOTICE_ATTEMPT_MS;
    assert_eq!(scene.due(Round::First, again - 1), [bob]);
    assert_eq!(scene.due(Round::First, again), [alice, bob]);

    let finish = |notice: &HostingNotice, retry_at| {
        scene.db.finish_hosting_notice(notice, retry_at).unwrap();
    };
    finish(&notice, Some(now + 10));
    assert_eq!(scene.due(Round::Again, now + 9), Vec::<i64>::new());
    assert_eq!(scene.due(Round::Again, now + 10), [alice]);
    assert_eq!(scene.due(Round::First, now + 10), [bob]);
    let second = begin(alice, now + 10).unwrap();
    assert_eq!((second.sites, second.failures), (2, 1));
    // An attempt that is over by now says nothing about the next one.
    finish(&notice, None);
    let mail = "SELECT group_concat(mail || ':' || mail_failures) FROM
                (SELECT * FROM hosting_periods ORDER BY site_id)";
    let states = || {
        let conn = scene.db.lock().unwrap();
        conn.query_row(mail, [], |row| row.get::<_, String>(0))
            .unwrap()
    };
    // The one that is offline has none to wait for, and that of bob is not touched.
    assert_eq!(states(), "1:1,1:1,1:0,1:0");
    finish(&second, None);
    assert_eq!(states(), "2:1,2:1,1:0,1:0");
    assert_eq!(scene.due(Round::Again, again), Vec::<i64>::new());
    assert_eq!(scene.due(Round::First, again), [bob]);

    // The right comes back and goes again: the owner knows.
    let _back = scene.users("example.org", true, again);
    assert_eq!(scene.due(Round::First, again), Vec::<i64>::new());
    let _lost = scene.users("example.org", false, again + 1);
    assert_eq!(scene.due(Round::First, again + 1), [bob]);
    // A new period is news.
    let _back = scene.users("example.org", true, again + 2);
    let later = again + 2 + PERIOD_MS;
    let _lost = scene.users("example.org", false, later);
    assert_eq!(scene.due(Round::First, later), [alice, bob]);
    let notice = begin(alice, later).unwrap();
    assert_eq!((notice.sites, notice.failures), (1, 0));
}

#[test]
fn nobody_is_told_of_what_is_over() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    let end = NOW + PERIOD_MS;
    let alice = [scene.alice];
    assert_eq!(scene.due(Round::First, end - 1), alice);
    assert_eq!(scene.due(Round::First, end), Vec::<i64>::new());
    let begin = |now| scene.db.begin_hosting_notice(scene.alice, now).unwrap();
    assert_eq!(begin(end), None);
    assert_eq!(scene.pass(end), ENDED);
    // Whatever the clock says then.
    assert_eq!(scene.due(Round::First, NOW), Vec::<i64>::new());
    assert_eq!(begin(NOW), None);
}

/// The wait for the next attempt is a time of day. One from a clock that was far ahead is not waited for (#570).
#[test]
fn a_clock_that_was_ahead_does_not_swallow_the_mail() {
    let scene = Scene::new();
    let _garden = scene.site("garden", scene.alice);
    let _lost = scene.users("example.org", false, NOW);
    for (wait, due) in [
        (0, true),
        (1, false),
        (2 * NOTICE_ATTEMPT_MS, false),
        (2 * NOTICE_ATTEMPT_MS + 1, true),
        (4_000 * DAY, true),
    ] {
        scene.sql(&format!(
            "UPDATE hosting_periods SET mail_next_at = {}",
            NOW + wait
        ));
        let found = scene.due(Round::First, NOW);
        assert_eq!(found == [scene.alice], due, "{wait}");
    }
    let begun = |now: i64| {
        let notice = scene.db.begin_hosting_notice(scene.alice, now).unwrap();
        notice.is_some()
    };
    // The last wait of the loop is the one that is ignored.
    assert!(begun(NOW));
    // Set back during the attempt: by a little it is still under way, by more than an attempt takes it is not waited for.
    assert!(!begun(NOW - 1));
    assert!(!begun(NOW - NOTICE_ATTEMPT_MS));
    assert!(begun(NOW - NOTICE_ATTEMPT_MS - 1));
}

#[test]
fn a_site_whose_own_end_comes_first_has_it() {
    let scene = Scene::new();
    let garden = scene.site("garden", scene.alice);
    scene.sql(&format!("UPDATE sites SET expires_at = {}", NOW + DAY));
    let _lost = scene.users("example.org", false, NOW);
    let all = std::num::NonZeroU32::new(10).unwrap();
    let settled = scene.db.settle_sites(NOW + DAY, all).unwrap();
    assert_eq!(settled.ended, 1);
    let _back = scene.users("example.org", true, NOW + DAY);
    let site = scene.read(garden);
    assert_eq!(site.state, SiteState::Expired);
    assert_eq!(site.expires_at.map(End::At), Some(End::At(NOW + DAY)));
}

/// What an admin does next, and how many hours later.
#[derive(Debug, Clone, Copy)]
enum Act {
    Zone(bool),
    Alice(bool),
    Pass,
}

crate::tests::database_proptest! {
    #![cases(48)]

    /// Whatever admins do, and whether a pass comes in between or not: after a pass a site is served exactly while its owner has
    /// the right, or was without it for less than seven days since they last had it for seven.
    #[test]
    fn what_is_served_follows_the_time_without_the_right(
        acts in prop::collection::vec(
            (prop_oneof![
                any::<bool>().prop_map(Act::Zone),
                any::<bool>().prop_map(Act::Alice),
                Just(Act::Pass),
            ], 0..72_i64),
            1..25,
        ),
    ) {
        let scene = Scene::new();
        let _garden = scene.site("garden", scene.alice);
        let (mut zone_open, mut admin) = (true, false);
        let (mut now, mut without, mut with) = (NOW, 0_i64, PERIOD_MS);
        for (act, hours) in acts {
            let had = zone_open || admin;
            let passed = HOUR.saturating_mul(hours);
            now = now.saturating_add(passed);
            if had {
                with = with.saturating_add(passed);
            } else {
                without = without.saturating_add(passed).min(PERIOD_MS);
            }
            match act {
                Act::Zone(open) => {
                    zone_open = open;
                    let _moves = scene.users("example.org", open, now);
                }
                Act::Alice(is_admin) => {
                    admin = is_admin;
                    let role = if is_admin { Role::Admin } else { Role::User };
                    let _change = scene.db.set_role(scene.alice, role, None, now).unwrap();
                }
                Act::Pass => {}
            }
            let has = zone_open || admin;
            if had && !has {
                if with >= PERIOD_MS {
                    without = 0;
                }
                with = 0;
            }
            if !had && has {
                with = 0;
            }
            let _pass = scene.pass(now);
            prop_assert_eq!(!scene.served().is_empty(), has || without < PERIOD_MS);
        }
    }
}
