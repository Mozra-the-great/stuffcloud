//! Tests of [`crate::site_reports`].

use proptest::prelude::*;
use stuffcloud_core::Subdomain;
use stuffcloud_core::etag::Condition;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::site_state::SiteState;
use stuffcloud_core::zone::{Domain, Zone};

use super::*;
use crate::routes::served;
use crate::site_life::SiteStep;
use crate::tests::{delete_site, files_gone, publish};
use crate::{
    NameRelease, NewSite, PersonDeletion, SiteCreation, SiteFiles, SiteHost, SiteName, SiteOwner,
};

const NOW: i64 = 1_800_000_000_000;
const GARDEN: &str = "garden.example.org";
/// How long the name of a deleted site is held.
const HOLD: i64 = 90 * DAY_MS;
/// A name that is drawn.
const DRAWN: [u8; stuffcloud_core::subdomain::RANDOM_LEN] =
    [0; stuffcloud_core::subdomain::RANDOM_LEN];

struct Scene {
    _dir: tempfile::TempDir,
    db: Database,
    alice: i64,
}

fn ctx(now: i64, dry_run: bool) -> WriteContext {
    WriteContext {
        now,
        actor: Some("user:9/session".to_owned()),
        dry_run,
    }
}

fn org() -> Domain {
    Domain::parse("example.org").unwrap()
}

fn id(number: i64) -> ReportId {
    ReportId::from_bytes(i128::from(number).to_be_bytes())
}

fn about(host: &str, note: &str, at: i64) -> Report {
    Report {
        host: host.to_owned(),
        reason: Reason::Phishing,
        note: note.to_owned(),
        at,
    }
}

fn open(after: Option<i64>, limit: u16) -> CaseQuery {
    CaseQuery {
        state: CaseState::Open,
        after,
        limit,
    }
}

impl Scene {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::tests::migrated(&dir.path().join("reports.sqlite3"));
        let alice = db
            .create_user("alice", UserKind::Person, Role::User, None, 1)
            .unwrap()
            .id;
        let zone = Zone {
            public_sites: true,
            ..Zone::default()
        };
        let _zone = db
            .put_zone(
                &org(),
                &zone,
                None,
                &Preconditions::default(),
                &ctx(1, false),
            )
            .unwrap();
        let scene = Self {
            _dir: dir,
            db,
            alice,
        };
        let _garden = scene.site("garden");
        scene
    }

    /// A site of alice that is online.
    fn site(&self, name: &str) -> i64 {
        let label = Subdomain::parse(name).unwrap();
        let site = NewSite {
            zone: &org(),
            name: SiteName::Chosen(&label),
            visibility: Visibility::Internal,
            app_host: "app.example.net",
        };
        let host = SiteHost::Session {
            user_id: self.alice,
        };
        let SiteCreation::Created { site, .. } =
            self.db.create_site(&site, &host, &ctx(1, false)).unwrap()
        else {
            panic!("refused");
        };
        publish(&self.db, &org(), &label, 1);
        site.id
    }

    /// `user_id` asks for a chosen name.
    fn ask(&self, name: &str, user_id: i64, now: i64) -> SiteCreation {
        let label = Subdomain::parse(name).unwrap();
        let site = NewSite {
            zone: &org(),
            name: SiteName::Chosen(&label),
            visibility: Visibility::Internal,
            app_host: "app.example.net",
        };
        let host = SiteHost::Session { user_id };
        self.db.create_site(&site, &host, &ctx(now, false)).unwrap()
    }

    fn user(&self, login: &str) -> i64 {
        let user = self
            .db
            .create_user(login, UserKind::Person, Role::User, None, 1);
        user.unwrap().id
    }

    /// The account of alice goes with its sites. How many names it says are held then.
    fn leave(&self, dry_run: bool) -> usize {
        let login = stuffcloud_core::account::Login::parse("alice").unwrap();
        let none = Preconditions::default();
        let gone = self
            .db
            .delete_person(&login, None, &none, SiteFiles::Go, &ctx(NOW, dry_run))
            .unwrap();
        match gone {
            PersonDeletion::Deleted(gone) => gone.held_names,
            _ => panic!("the account stayed"),
        }
    }

    fn take(&self, number: i64, host: &str) -> Taken {
        let report = about(host, "a note", NOW.saturating_add(number));
        self.db
            .take_report(id(number), &report, NOW + 1_000_000)
            .unwrap()
    }

    fn cases(&self) -> Vec<ReportCase> {
        self.db.cases_page(&open(None, 200)).unwrap().cases
    }

    fn handle(&self, case: i64, take_down: bool, now: i64) -> CaseStep {
        self.db
            .handle_case(
                case,
                &Preconditions::default(),
                &request(take_down, "seen"),
                &ctx(now, false),
            )
            .unwrap()
    }

    fn is_served(&self, name: &str) -> bool {
        let routes = self.db.serving().unwrap().routes;
        routes
            .get("example.org")
            .is_some_and(|files| files.iter().any(|file| file.starts_with(name)))
    }

    fn number(&self, sql: &str) -> i64 {
        let conn = self.db.lock().unwrap();
        conn.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    fn sql(&self, sql: &str) {
        self.db.lock().unwrap().execute_batch(sql).unwrap();
    }

    fn log(&self) -> Vec<(String, String, String)> {
        let log = self.db.audit_log().unwrap().into_iter();
        log.filter(|row| row.actor.as_deref() == Some("user:9/session"))
            .filter(|row| row.kind == REPORT_KIND || row.action.starts_with("site."))
            .map(|row| (row.action, row.kind, row.key))
            .collect()
    }
}

/// The answer to a report; its site may be published again under another name.
fn request(take_down: bool, note: &str) -> HandleReportRequest {
    HandleReportRequest {
        take_down,
        note: note.to_owned(),
        block_content: false,
        owner_message: String::new(),
        delete_site: false,
    }
}

fn blocked_at(site: &Site) -> Option<i64> {
    site.blocked.as_ref().map(|blocked| blocked.at)
}

fn done(step: CaseStep) -> ReportCase {
    match step {
        CaseStep::Done(case) => *case,
        other => panic!("{other:?}"),
    }
}

/// How many reports of a case were only counted.
fn counted(case: &ReportCase) -> u64 {
    case.reports.iter().map(|report| report.not_kept).sum()
}

#[test]
fn reports_about_one_site_are_one_case() {
    let scene = Scene::new();
    let shed = scene.site("shed");
    assert_eq!(scene.take(5, GARDEN), Taken::Kept);
    assert_eq!(scene.take(2, GARDEN), Taken::Kept);
    assert_eq!(scene.take(3, "shed.example.org"), Taken::Kept);
    assert_eq!(scene.db.open_cases().unwrap(), 2);
    let cases = scene.cases();
    let [garden, other] = cases.as_slice() else {
        panic!("{cases:?}");
    };
    assert_eq!(garden.address, GARDEN);
    assert_eq!((garden.opened_at, garden.last_at), (NOW + 5, NOW + 5));
    let report = |at| KeptReport {
        reason: Reason::Phishing,
        note: "a note".to_owned(),
        reported_at: at,
        not_kept: 0,
    };
    assert_eq!(garden.reports, [report(NOW + 5), report(NOW + 2)]);
    assert_eq!((counted(garden), &garden.handling), (0, &None));
    let (site, owner) = other.site.as_ref().unwrap();
    assert_eq!((site.id, owner.as_deref()), (shed, Some("alice")));
    assert_eq!(
        scene.db.report_case(other.id).unwrap().as_ref(),
        Some(other)
    );
    assert_eq!(scene.db.report_case(99).unwrap(), None);
    // A report tells nobody but the queue.
    assert_eq!(scene.log(), []);
}

#[test]
fn a_file_is_taken_over_once_and_only_for_a_site() {
    let scene = Scene::new();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    assert_eq!(scene.take(1, GARDEN), Taken::Known);
    assert_eq!(scene.take(1, "shed.example.org"), Taken::Known);
    for host in [
        "shed.example.org",
        "garden.example.net",
        "garden.a.example.org",
        "example.org",
        "garden",
    ] {
        assert_eq!(scene.take(2, host), Taken::NoSite, "{host}");
    }
    assert_eq!(scene.cases().len(), 1);
    assert_eq!(scene.number("SELECT count(*) FROM site_reports"), 1);
    // Also when its case was handled meanwhile.
    let case = scene.cases()[0].id;
    let _handled = done(scene.handle(case, false, NOW));
    assert_eq!(scene.take(1, GARDEN), Taken::Known);
    assert_eq!(scene.db.open_cases().unwrap(), 0);
}

#[test]
fn a_clock_that_is_ahead_makes_no_report_of_tomorrow() {
    let scene = Scene::new();
    for (number, at, noted) in [(1, NOW + 5, NOW), (2, NOW - 5, NOW - 5), (3, i64::MAX, NOW)] {
        let report = about(GARDEN, "", at);
        assert_eq!(
            scene.db.take_report(id(number), &report, NOW).unwrap(),
            Taken::Kept
        );
        let case = scene.cases().remove(0);
        assert_eq!(case.reports.last().unwrap().reported_at, noted);
        assert_eq!((case.opened_at, case.last_at), (NOW, NOW));
    }
}

#[test]
fn what_is_kept_has_an_end_and_the_first_report_of_a_site_gets_in() {
    let scene = Scene::new();
    let _shed = scene.site("shed");
    for number in 1..=20 {
        assert_eq!(scene.take(number, GARDEN), Taken::Kept, "{number}");
    }
    assert_eq!(scene.take(21, GARDEN), Taken::Counted);
    assert_eq!(scene.take(22, GARDEN), Taken::Counted);
    let garden = scene.cases().remove(0);
    assert_eq!((garden.reports.len(), counted(&garden)), (20, 2));
    assert_eq!(garden.last_at, NOW + 22);
    // Others fill the rest.
    scene.sql(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 4979)
         INSERT INTO site_reports (case_id, file_id, reason, note, reported_at)
         SELECT 1, CAST(printf('%016d', i) AS BLOB), 'other', '', 1 FROM n",
    );
    assert_eq!(scene.number("SELECT count(*) FROM site_reports"), 4_999);
    assert_eq!(scene.take(31, "shed.example.org"), Taken::Kept);
    assert_eq!(scene.take(32, "shed.example.org"), Taken::Counted);
    let _roof = scene.site("roof");
    assert_eq!(scene.take(33, "roof.example.org"), Taken::Kept);
    assert_eq!(scene.take(34, "roof.example.org"), Taken::Counted);
    scene.sql("DELETE FROM site_reports WHERE id IN (SELECT id FROM site_reports ORDER BY id DESC LIMIT 1 OFFSET 5)");
    assert_eq!(scene.number("SELECT count(*) FROM site_reports"), 5_000);
    assert_eq!(scene.take(35, "roof.example.org"), Taken::Counted);
}

#[test]
fn the_queue_comes_in_pages() {
    let scene = Scene::new();
    for (number, name) in (1..).zip(["shed", "roof", "attic"]) {
        let _site = scene.site(name);
        assert_eq!(
            scene.take(number, &format!("{name}.example.org")),
            Taken::Kept
        );
    }
    let page = |query: &CaseQuery| {
        let page = scene.db.cases_page(query).unwrap();
        let ids: Vec<i64> = page.cases.iter().map(|case| case.id).collect();
        (ids, page.next)
    };
    assert_eq!(page(&open(None, 3)), (vec![1, 2, 3], None));
    assert_eq!(page(&open(None, 2)), (vec![1, 2], Some(2)));
    assert_eq!(page(&open(Some(2), 2)), (vec![3], None));
    let handled = |after, limit| CaseQuery {
        state: CaseState::Handled,
        after,
        limit,
    };
    assert_eq!(page(&handled(None, 5)), (vec![], None));
    for case in 1..=3 {
        let _done = done(scene.handle(case, false, NOW));
    }
    assert_eq!(page(&open(None, 5)), (vec![], None));
    assert_eq!(page(&handled(None, 3)), (vec![3, 2, 1], None));
    assert_eq!(page(&handled(None, 1)), (vec![3], Some(3)));
    assert_eq!(page(&handled(Some(3), 1)), (vec![2], Some(2)));
}

#[test]
fn a_handled_case_says_what_came_of_it_and_the_next_report_begins_another() {
    let scene = Scene::new();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    assert_eq!(scene.handle(9, false, NOW), CaseStep::NotFound);
    let case = done(scene.handle(1, false, NOW + 7));
    let expected = Handling {
        at: NOW + 7,
        taken_down: false,
        note: "seen".to_owned(),
    };
    assert_eq!(case.handling, Some(expected));
    assert_eq!(scene.db.report_case(1).unwrap(), Some(case));
    assert_eq!(scene.handle(1, true, NOW + 8), CaseStep::AlreadyHandled);
    assert!(scene.is_served("garden"));
    let row =
        |action: &str, kind: &str, key: &str| (action.to_owned(), kind.to_owned(), key.to_owned());
    assert_eq!(scene.log(), [row("report.handled", "report", "1")]);
    assert_eq!(scene.take(2, GARDEN), Taken::Kept);
    assert_eq!(scene.cases()[0].id, 2);
}

#[test]
fn a_block_keeps_a_site_offline_whatever_its_owner_does() {
    let scene = Scene::new();
    let shed = scene.site("shed");
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    let before = scene.cases().remove(0).site.unwrap().0;
    assert_eq!(blocked_at(&before), None);
    let case = done(scene.handle(1, true, NOW));
    assert!(case.handling.unwrap().taken_down);
    let site = case.site.unwrap().0;
    assert_eq!(
        (blocked_at(&site), site.state),
        (Some(NOW), SiteState::Published)
    );
    assert_ne!(site.etag(), before.etag());
    assert!(!scene.is_served("garden") && scene.is_served("shed"));
    let owner = SiteOwner::Session {
        user_id: scene.alice,
    };
    let at = ctx(NOW + 1, false);
    let _down = scene
        .db
        .take_site_down(site.id, Whose::Account(scene.alice), &at)
        .unwrap();
    let up = scene.db.put_site_up(site.id, &owner, &at).unwrap();
    assert!(matches!(up, SiteStep::Done(Change::Updated, _)));
    publish(
        &scene.db,
        &org(),
        &Subdomain::parse("garden").unwrap(),
        NOW + 2,
    );
    assert!(!scene.is_served("garden"));

    let blocked = |after, limit| {
        let page = scene
            .db
            .blocked_sites(&BlockQuery {
                appealed: None,
                after,
                limit,
            })
            .unwrap();
        let ids: Vec<i64> = page.sites.iter().map(|(site, _owner)| site.id).collect();
        (ids, page.next)
    };
    assert_eq!(blocked(0, 5), (vec![site.id], None));
    assert_eq!(scene.take(2, "shed.example.org"), Taken::Kept);
    let _blocked = done(scene.handle(2, true, NOW + 3));
    assert_eq!(blocked(0, 1), (vec![site.id], Some(site.id)));
    assert_eq!(blocked(site.id, 1), (vec![shed], None));

    let release = |id: i64, dry_run| {
        scene
            .db
            .remove_site_block(id, &Preconditions::default(), &ctx(NOW + 4, dry_run))
            .unwrap()
    };
    let released = |step| match step {
        BlockEnd::Ended(site) => blocked_at(&site),
        other => panic!("{other:?}"),
    };
    assert_eq!(released(release(site.id, true)), None);
    assert!(!scene.is_served("garden"));
    assert_eq!(released(release(site.id, false)), None);
    assert!(scene.is_served("garden") && !scene.is_served("shed"));
    assert_eq!(release(site.id, false), BlockEnd::NotFound);
    assert_eq!(release(999, false), BlockEnd::NotFound);
    let actions: Vec<String> = scene.log().into_iter().map(|row| row.0).collect();
    let only = |wanted: &str| actions.iter().filter(|action| *action == wanted).count();
    assert_eq!((only("site.blocked"), only("site.released")), (2, 1));
    let keys: Vec<_> = scene
        .log()
        .into_iter()
        .filter(|row| row.0 == "site.released")
        .collect();
    assert_eq!(
        keys,
        [(
            "site.released".to_owned(),
            "site".to_owned(),
            site.id.to_string()
        )]
    );
}

#[test]
fn a_block_lasts_when_the_site_is_reported_again() {
    let scene = Scene::new();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    let _blocked = done(scene.handle(1, true, NOW));
    // A report that was on its way.
    assert_eq!(scene.take(2, GARDEN), Taken::Kept);
    let case = done(scene.handle(2, true, NOW + 9));
    assert_eq!(blocked_at(&case.site.unwrap().0), Some(NOW));
    let blocks = scene
        .log()
        .into_iter()
        .filter(|row| row.0 == "site.blocked");
    assert_eq!(blocks.count(), 1);
}

#[test]
fn a_dry_run_and_a_failed_precondition_change_nothing() {
    let scene = Scene::new();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    let none = Preconditions::default();
    let dry = scene
        .db
        .handle_case(1, &none, &request(true, ""), &ctx(NOW, true))
        .unwrap();
    let dry = done(dry);
    assert_eq!(blocked_at(&dry.site.unwrap().0), Some(NOW));
    assert!(dry.handling.unwrap().taken_down);
    assert!(scene.is_served("garden"));
    assert_eq!(scene.log(), []);

    let tag = |case: &ReportCase| Preconditions {
        if_match: Some(Condition::parse(&format!("\"{}\"", case.etag())).unwrap()),
        if_none_match: None,
    };
    let seen = scene.cases().remove(0);
    assert_eq!(scene.take(2, GARDEN), Taken::Kept);
    let handle = |preconditions: &Preconditions| {
        scene
            .db
            .handle_case(1, preconditions, &request(false, ""), &ctx(NOW, false))
            .unwrap()
    };
    assert_eq!(handle(&tag(&seen)), CaseStep::PreconditionFailed);
    let now = scene.cases().remove(0);
    let handled = done(handle(&tag(&now)));
    assert_ne!(handled.etag(), now.etag());
}

/// One handle of a case that takes a site offline has to wait for the web server, the other one not.
#[test]
fn a_block_is_an_answer_about_a_site() {
    let scene = Scene::new();
    for number in 1..=2 {
        assert_eq!(scene.take(number, GARDEN), Taken::Kept);
    }
    let told = |work: &dyn Fn()| {
        let before = served();
        work();
        let after = served();
        (after.writes - before.writes, after.answers - before.answers)
    };
    let handle = |case: i64, take_down, dry_run| {
        let _step = scene
            .db
            .handle_case(
                case,
                &Preconditions::default(),
                &request(take_down, ""),
                &ctx(NOW, dry_run),
            )
            .unwrap();
    };
    assert_eq!(told(&|| handle(1, true, true)), (0, 0));
    assert_eq!(told(&|| handle(1, false, false)), (0, 0));
    assert_eq!(
        told(&|| assert_eq!(scene.take(3, GARDEN), Taken::Kept)),
        (0, 0)
    );
    assert_eq!(told(&|| handle(2, true, false)), (1, 1));
    let site = scene
        .db
        .blocked_sites(&BlockQuery::default())
        .unwrap()
        .sites[0]
        .0
        .id;
    let release = |dry_run| {
        let _step = scene
            .db
            .remove_site_block(site, &Preconditions::default(), &ctx(NOW, dry_run))
            .unwrap();
    };
    assert_eq!(told(&|| release(true)), (0, 0));
    assert_eq!(told(&|| release(false)), (1, 1));
}

#[test]
fn a_case_outlasts_its_site_and_goes_with_the_account() {
    let scene = Scene::new();
    let garden = Subdomain::parse("garden").unwrap();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    assert_eq!(scene.take(2, GARDEN), Taken::Kept);
    let gone = delete_site(&scene.db, &org(), &garden, &ctx(NOW, false));
    assert!(gone.is_some());
    let case = scene.cases().remove(0);
    assert_eq!((case.address.as_str(), &case.site), (GARDEN, &None));
    assert_eq!(scene.db.open_cases().unwrap(), 1);
    assert_eq!(scene.take(3, GARDEN), Taken::NoSite);
    scene.sql(&format!("DELETE FROM users WHERE id = {}", scene.alice));
    assert_eq!(scene.db.report_case(1).unwrap(), None);
    assert_eq!(scene.number("SELECT count(*) FROM site_reports"), 0);
}

#[test]
fn a_site_that_cannot_be_read_can_be_blocked() {
    let scene = Scene::new();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    scene.sql("PRAGMA ignore_check_constraints = 1; UPDATE sites SET visibility = 'x'");
    assert_eq!(scene.cases()[0].site, None);
    let wanted = HandleReportRequest {
        block_content: true,
        ..request(true, "seen")
    };
    let _done = done(scene.decide(1, &wanted, NOW));
    // Nobody finds its files, so nobody says that they are on the blocklist.
    let blocks = "SELECT count(*) FROM site_blocks WHERE block_content = 0";
    assert_eq!(scene.number(blocks), 1);
    let page = scene.db.blocked_sites(&BlockQuery::default()).unwrap();
    assert_eq!((page.sites.len(), page.unreadable.len()), (0, 1));
}

#[test]
fn handled_cases_go_after_half_a_year_and_open_ones_stay() {
    let scene = Scene::new();
    assert_eq!(CASES_KEPT_MS, 15_811_200_000);
    for (number, name) in (1..).zip(["shed", "roof", "attic"]) {
        let _site = scene.site(name);
        assert_eq!(
            scene.take(number, &format!("{name}.example.org")),
            Taken::Kept
        );
    }
    let _done = done(scene.handle(1, false, NOW));
    let _done = done(scene.handle(2, false, NOW + 1));
    assert_eq!(scene.db.purge_cases(NOW).unwrap(), 0);
    assert_eq!(scene.db.purge_cases(NOW + 1).unwrap(), 1);
    assert_eq!(scene.db.report_case(1).unwrap(), None);
    assert_eq!(scene.number("SELECT count(*) FROM site_reports"), 2);
    assert_eq!(scene.db.purge_cases(i64::MAX).unwrap(), 1);
    assert_eq!(scene.db.open_cases().unwrap(), 1);
    scene.sql(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 201)
         INSERT INTO report_cases (site_id, address, opened_at, last_at, handled_at, taken_down, note)
         SELECT 1, '', 1, 1, i, 0, '' FROM n",
    );
    assert_eq!(scene.db.purge_cases(NOW).unwrap(), CASE_PURGE_BATCH);
    assert_eq!(
        scene.number("SELECT handled_at FROM report_cases WHERE handled_at > 0"),
        201
    );
    assert_eq!(scene.db.purge_cases(NOW).unwrap(), 1);
}

/// The ways in which a site goes, each with the site that it is about and when that one was published.
type End = (&'static str, Option<i64>, fn(&Scene, i64));

const ENDS: [End; 7] = [
    ("months online", Some(1), Scene::end),
    ("a moment online", Some(NOW - 1), Scene::end),
    ("a drawn name", Some(1), |scene, site| {
        scene.sql(&format!("UPDATE sites SET chosen = 0 WHERE id = {site}"));
        scene.end(site);
    }),
    ("unreadable", Some(1), |scene, site| {
        scene.sql("PRAGMA ignore_check_constraints = 1; UPDATE sites SET visibility = 'x' WHERE name = 'shed'");
        let gone = scene
            .db
            .delete_unreadable_site(site.into(), &ctx(NOW, false))
            .unwrap();
        assert!(matches!(gone, SiteStep::Done(Change::Deleted, _)));
    }),
    ("never published", None, |scene, _site| {
        let limit = std::num::NonZeroU32::MIN;
        let gone = scene.db.delete_empty_sites(NOW, 0, limit, NOW).unwrap();
        assert_eq!(gone.deleted, 1);
    }),
    ("over", Some(1), |scene, site| {
        scene.sql(&format!(
            "UPDATE sites SET state = 'expired', expires_at = 1, grace_from = 1 WHERE id = {site}"
        ));
        for hour in (0..=24 * 30).rev() {
            let now = NOW - hour * DAY_MS / 24;
            let limit = std::num::NonZeroU32::MIN;
            let _settled = scene.db.settle_sites(now, limit).unwrap();
        }
    }),
    ("with its account", Some(1), |scene, _site| {
        let _names = scene.leave(false);
    }),
];

impl Scene {
    fn end(&self, site: i64) {
        let whose = Whose::Account(self.alice);
        let gone = self.db.delete_site(site, whose, &ctx(NOW, false)).unwrap();
        assert!(matches!(gone, SiteStep::Done(Change::Deleted, _)));
    }
}

/// Whoever deletes a site and makes it again would get rid of its block, or of the decision that a moderator is about to make.
#[test]
fn a_site_that_was_judged_does_not_come_back_under_its_name() {
    for taken_down in [true, false] {
        for (what, published, end) in ENDS {
            let what = format!("{what}, taken down: {taken_down}");
            let scene = Scene::new();
            let SiteCreation::Created { site, .. } = scene.ask("shed", scene.alice, 1) else {
                panic!("{what}");
            };
            if let Some(at) = published {
                publish(&scene.db, &org(), &Subdomain::parse("shed").unwrap(), at);
            }
            assert_eq!(scene.take(1, "shed.example.org"), Taken::Kept);
            if taken_down {
                let _blocked = done(scene.handle(1, true, NOW - 1));
            }
            end(&scene, site.id);
            files_gone(&scene.db);
            let there = format!("SELECT count(*) FROM sites WHERE id = {}", site.id);
            assert_eq!(scene.number(&there), 0, "{what}");
            let bob = scene.user("bob");
            let is_alice_there = scene.number("SELECT count(*) FROM users WHERE login = 'alice'");
            let alice = if is_alice_there == 1 {
                scene.alice
            } else {
                scene.user("alice")
            };
            // An expired site went up to some days before.
            for user in [alice, bob] {
                let now =
                    scene.number("SELECT max(held_until) FROM site_name_holds WHERE name = 'shed'");
                assert!(
                    now > NOW + HOLD - 30 * DAY_MS && now <= NOW + HOLD,
                    "{what}"
                );
                assert_eq!(
                    scene.ask("shed", user, now - 1),
                    SiteCreation::NameTaken,
                    "{what}"
                );
            }
            assert!(
                matches!(
                    scene.ask("shed", alice, NOW + HOLD),
                    SiteCreation::Created { .. }
                ),
                "{what}"
            );
        }
    }
}

/// Neither a name that somebody draws.
#[test]
fn a_drawn_name_of_a_judged_site_is_not_drawn_again() {
    let scene = Scene::new();
    let draw = || {
        let site = NewSite {
            zone: &org(),
            name: SiteName::Random(&[DRAWN]),
            visibility: Visibility::Internal,
            app_host: "app.example.net",
        };
        let host = SiteHost::Session {
            user_id: scene.alice,
        };
        scene
            .db
            .create_site(&site, &host, &ctx(NOW, false))
            .unwrap()
    };
    let SiteCreation::Created { site, .. } = draw() else {
        panic!("refused");
    };
    assert_eq!(scene.take(1, &site.address), Taken::Kept);
    scene.end(site.id);
    files_gone(&scene.db);
    assert_eq!(draw(), SiteCreation::NoFreeDraw);
}

/// A site that nobody complains about any more is like every other one.
#[test]
fn a_released_site_and_a_closed_case_hold_nothing() {
    let scene = Scene::new();
    let SiteCreation::Created { site, .. } = scene.ask("shed", scene.alice, NOW) else {
        panic!("refused");
    };
    assert_eq!(scene.take(1, "shed.example.org"), Taken::Kept);
    let _closed = done(scene.handle(1, false, NOW));
    assert_eq!(scene.take(2, "shed.example.org"), Taken::Kept);
    let _blocked = done(scene.handle(2, true, NOW));
    let _free = scene
        .db
        .remove_site_block(site.id, &Preconditions::default(), &ctx(NOW, false))
        .unwrap();
    // A case about another site does not count.
    assert_eq!(scene.take(3, GARDEN), Taken::Kept);
    scene.end(site.id);
    files_gone(&scene.db);
    let bob = scene.user("bob");
    assert!(matches!(
        scene.ask("shed", bob, NOW),
        SiteCreation::Created { .. }
    ));
}

/// The clock was set back: the hold that the owner had taken over ends later than a new one.
#[test]
fn a_longer_hold_stays_and_an_admin_can_end_it() {
    let scene = Scene::new();
    let site = scene.number("SELECT id FROM sites WHERE name = 'garden'");
    scene.end(site);
    files_gone(&scene.db);
    let SiteCreation::Created { site, .. } = scene.ask("garden", scene.alice, NOW) else {
        panic!("refused");
    };
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    let whose = Whose::Everybody;
    let _gone = scene
        .db
        .delete_site(site.id, whose, &ctx(NOW - DAY_MS, false))
        .unwrap();
    files_gone(&scene.db);
    let until = "SELECT held_until FROM site_name_holds WHERE owner_id IS NULL";
    assert_eq!(scene.number(until), NOW + HOLD);
    let release = NameRelease {
        zone: &org(),
        name: "garden",
        app_host: "app.example.net",
        former_app: false,
    };
    let _released = scene.db.release_name(&release, &ctx(NOW, false)).unwrap();
    assert!(matches!(
        scene.ask("garden", scene.alice, NOW),
        SiteCreation::Created { .. }
    ));
}

/// The owner knows of a block, but nothing that the server says before a deletion tells that somebody reported the site.
#[test]
fn a_trial_does_not_tell_of_a_report() {
    let scene = Scene::new();
    let _brief = scene.ask("shed", scene.alice, NOW);
    let garden = scene.number("SELECT id FROM sites WHERE name = 'garden'");
    let hold = |name: &str| {
        let label = Subdomain::parse(name).unwrap();
        let site = scene.db.site(&org(), &label, Whose::Everybody).unwrap();
        site.unwrap().name_hold(NOW)
    };
    let before = (hold("garden"), hold("shed"), scene.leave(true));
    assert_eq!(before, (Some(NOW + HOLD), None, 1));
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    assert_eq!(scene.take(2, "shed.example.org"), Taken::Kept);
    let after = (hold("garden"), hold("shed"), scene.leave(true));
    assert_eq!(after, before);
    let _blocked = done(scene.handle(2, true, NOW));
    assert_eq!((hold("shed"), scene.leave(true)), (Some(NOW + HOLD), 2));
    assert!(garden > 0);
}

/// The work of the moderators makes room, and the largest size stays the same.
#[test]
fn handled_reports_take_no_place_of_open_ones() {
    let scene = Scene::new();
    let _shed = scene.site("shed");
    let fill = |case: i64, from: i64, to: i64| {
        scene.sql(&format!(
            "WITH RECURSIVE n (i) AS (SELECT {from} UNION ALL SELECT i + 1 FROM n WHERE i < {to})
             INSERT INTO site_reports (case_id, file_id, reason, note, reported_at)
             SELECT {case}, CAST(printf('%016d', i) AS BLOB), 'other', '', 1 FROM n"
        ));
    };
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    fill(1, 1, 4_998);
    let _done = done(scene.handle(1, false, NOW));
    // Nothing of a handled case counts here.
    assert_eq!(scene.take(2, GARDEN), Taken::Kept);
    assert_eq!(scene.take(3, GARDEN), Taken::Kept);
    fill(2, 4_999, 9_995);
    assert_eq!(scene.take(4, "shed.example.org"), Taken::Kept);
    assert_eq!(scene.take(5, "shed.example.org"), Taken::Counted);
    assert_eq!(scene.number("SELECT count(*) FROM site_reports"), 9_999);
    // There is a place for one more of the handled ones, and then the oldest case goes.
    let _done = done(scene.handle(3, false, NOW + 1));
    assert!(scene.db.report_case(1).unwrap().is_some());
    assert_eq!(scene.take(6, "shed.example.org"), Taken::Kept);
    let _dry = scene
        .db
        .handle_case(
            4,
            &Preconditions::default(),
            &request(false, ""),
            &ctx(NOW + 2, true),
        )
        .unwrap();
    assert!(scene.db.report_case(1).unwrap().is_some());
    let _done = done(scene.handle(4, false, NOW + 2));
    assert_eq!(scene.db.report_case(1).unwrap(), None);
    assert!(scene.db.report_case(3).unwrap().is_some());
    // Also when the clock was set back, the case that was closed just now stays.
    let _done = done(scene.handle(2, false, 5));
    for (case, stays) in [(2, true), (3, false), (4, true)] {
        let found = scene.db.report_case(case).unwrap();
        assert_eq!(found.is_some(), stays, "{case}");
    }
}

/// Then a report waits in its file, and `edge` turns people away once there are too many of those.
#[test]
fn the_first_reports_have_an_end_too() {
    let scene = Scene::new();
    let _shed = scene.site("shed");
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    let fill = |from: i64, to: i64| {
        scene.sql(&format!(
            "WITH RECURSIVE n (i) AS (SELECT {from} UNION ALL SELECT i + 1 FROM n WHERE i < {to})
             INSERT INTO site_reports (case_id, file_id, reason, note, reported_at)
             SELECT 1, CAST(printf('%016d', i) AS BLOB), 'other', '', 1 FROM n"
        ));
    };
    fill(1, 19_999);
    assert_eq!(scene.take(2, "shed.example.org"), Taken::Full);
    assert_eq!(scene.db.open_cases().unwrap(), 1);
    // What only counts needs no place.
    assert_eq!(scene.take(3, GARDEN), Taken::Counted);
    scene.sql("DELETE FROM site_reports WHERE id = 20000");
    assert_eq!(scene.take(2, "shed.example.org"), Taken::Kept);
    let _done = done(scene.handle(1, false, NOW));
    assert_eq!(scene.take(4, GARDEN), Taken::Kept);
}

/// A flood of harmless reports hides none that says something else.
#[test]
fn the_first_report_of_each_reason_is_kept_and_seen() {
    let scene = Scene::new();
    let take = |number: i64, reason: Reason| {
        let report = Report {
            reason,
            ..about(GARDEN, "a note", NOW)
        };
        scene.db.take_report(id(number), &report, NOW).unwrap()
    };
    for number in 1..=20 {
        assert_eq!(take(number, Reason::Other), Taken::Kept);
    }
    let mut tag = scene.cases()[0].etag();
    assert_eq!(take(21, Reason::Other), Taken::Counted);
    assert_eq!(scene.cases()[0].etag(), tag);
    let reasons = Reason::ALL
        .into_iter()
        .filter(|reason| *reason != Reason::Other);
    for (number, reason) in (30..).step_by(2).zip(reasons) {
        assert_eq!(take(number, reason), Taken::Kept, "{reason:?}");
        let now = scene.cases()[0].etag();
        assert_ne!(now, tag, "{reason:?}");
        tag = now;
        assert_eq!(take(number + 1, reason), Taken::Counted, "{reason:?}");
        assert_eq!(scene.cases()[0].etag(), tag);
    }
    let case = scene.cases().remove(0);
    assert_eq!((case.reports.len(), counted(&case)), (24, 5));
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// Whatever comes in which order, and also twice: every report about a site is kept or counted, once if it is kept, and no case holds more than
    /// its share or hides a reason.
    #[test]
    fn no_report_is_lost_or_kept_twice(
        reports in prop::collection::vec((0_i64..60, any::<bool>(), 0_i64..100, 0_usize..5), 1..120),
        handle_at in 0_usize..120,
    ) {
        let scene = Scene::new();
        let _shed = scene.site("shed");
        let mut kept = std::collections::BTreeSet::new();
        let mut counted = Vec::new();
        for (index, (number, in_garden, at, reason)) in reports.into_iter().enumerate() {
            if index == handle_at {
                for case in scene.cases() {
                    let _done = scene.handle(case.id, false, NOW);
                }
            }
            let host = if in_garden { GARDEN } else { "shed.example.org" };
            let report = Report {
                reason: Reason::ALL[reason],
                ..about(host, "", at)
            };
            match scene.db.take_report(id(number), &report, NOW).unwrap() {
                Taken::Kept => prop_assert!(kept.insert(number)),
                Taken::Known => prop_assert!(kept.contains(&number)),
                Taken::Counted => counted.push(number),
                Taken::NoSite | Taken::Full => prop_assert!(false),
            }
        }
        let number = |sql| usize::try_from(scene.number(sql)).unwrap();
        prop_assert_eq!(number("SELECT count(*) FROM site_reports"), kept.len());
        prop_assert_eq!(number("SELECT sum(not_kept) FROM site_reports"), counted.len());
        prop_assert!(number("SELECT max(n) FROM (SELECT count(*) AS n FROM site_reports GROUP BY case_id)") <= 24);
        for case in scene.cases() {
            prop_assert!(!case.reports.is_empty());
            let mut seen = std::collections::HashSet::new();
            for report in &case.reports {
                prop_assert!(seen.insert(report.reason) || report.not_kept == 0);
            }
            prop_assert!(case.last_at >= case.reports.iter().map(|one| one.reported_at).max().unwrap());
        }
    }
}

type Hold = (Option<i64>, i64, Option<i64>, Option<i64>);

impl Scene {
    /// For whom a name is held and until when, the case that it waits for, and until when it would be held without that.
    fn hold(&self, name: &str) -> Option<Hold> {
        let conn = self.db.lock().unwrap();
        conn.query_row(
            "SELECT owner_id, held_until, case_id, else_until FROM site_name_holds WHERE name = ?1",
            [name],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .unwrap()
    }

    fn decide(&self, case: i64, request: &HandleReportRequest, now: i64) -> CaseStep {
        self.db
            .handle_case(case, &Preconditions::default(), request, &ctx(now, false))
            .unwrap()
    }

    fn put_block(&self, site: i64, block: &SiteBlock, now: i64) -> BlockWrite {
        self.db
            .put_site_block(site, block, &Preconditions::default(), &ctx(now, false))
            .unwrap()
    }

    fn actions(&self) -> Vec<String> {
        self.log().into_iter().map(|row| row.0).collect()
    }
}

fn block(note: &str, message: &str, block_content: bool) -> SiteBlock {
    SiteBlock {
        note: note.to_owned(),
        message: message.to_owned(),
        appeal_note: String::new(),
        block_content,
    }
}

#[test]
fn a_site_is_found_by_its_address_and_the_message_with_it() {
    let scene = Scene::new();
    let garden = scene.number("SELECT id FROM sites WHERE name = 'garden'");
    let shed = scene.site("shed");
    let at = |host| scene.db.site_by_address(host).unwrap();
    assert_eq!(at(GARDEN), Some(garden));
    assert_eq!(at("shed.example.org"), Some(shed));
    assert_eq!(at("other.example.org"), None);
    let message = || {
        let (site, _owner) = scene.db.site_for_moderators(garden).unwrap().unwrap();
        site.blocked_message().map(str::to_owned)
    };
    assert_eq!(message(), None);
    let _blocked = scene.put_block(garden, &block("a note", "", false), NOW);
    assert_eq!(message(), None);
    let _blocked = scene.put_block(garden, &block("a note", "Write to us.", false), NOW);
    assert_eq!(message().as_deref(), Some("Write to us."));
}

/// `garden` was online long enough for its owner to keep the name, `shed` was not.
#[test]
fn a_name_that_only_a_report_held_goes_back_when_nothing_was_wrong() {
    let scene = Scene::new();
    let SiteCreation::Created { site: shed, .. } = scene.ask("shed", scene.alice, NOW) else {
        panic!("refused");
    };
    let garden = scene.number("SELECT id FROM sites WHERE name = 'garden'");
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    assert_eq!(scene.take(2, "shed.example.org"), Taken::Kept);
    scene.end(garden);
    scene.end(shed.id);
    files_gone(&scene.db);
    let until = NOW + HOLD;
    assert_eq!(
        scene.hold("garden"),
        Some((None, until, Some(1), Some(until)))
    );
    assert_eq!(scene.hold("shed"), Some((None, until, Some(2), None)));

    let _closed = done(scene.handle(1, false, NOW + 1));
    assert_eq!(
        scene.hold("garden"),
        Some((Some(scene.alice), until, None, None))
    );
    let bob = scene.user("bob");
    assert_eq!(scene.ask("garden", bob, NOW + 2), SiteCreation::NameTaken);
    assert!(matches!(
        scene.ask("garden", scene.alice, NOW + 2),
        SiteCreation::Created { .. }
    ));
    assert!(scene.hold("shed").is_some());
    let _closed = done(scene.handle(2, false, NOW + 1));
    assert_eq!(scene.hold("shed"), None);
    assert!(matches!(
        scene.ask("shed", bob, NOW + 2),
        SiteCreation::Created { .. }
    ));
}

/// A decision that comes when the hold of the owner would be over frees the name for everybody.
#[test]
fn a_late_decision_gives_nothing_back() {
    for (late, expected) in [(HOLD - 1, true), (HOLD, false)] {
        let scene = Scene::new();
        let garden = scene.number("SELECT id FROM sites WHERE name = 'garden'");
        assert_eq!(scene.take(1, GARDEN), Taken::Kept);
        scene.end(garden);
        let traces = || {
            scene.number(
                "SELECT coalesce(max(CAST(value AS INTEGER)), 0) FROM instance_state
                 WHERE name = 'deletions_written'",
            )
        };
        let before = traces();
        let _closed = done(scene.handle(1, false, NOW + late));
        assert_eq!(scene.hold("garden").is_some(), expected);
        // What is left of a name that nobody holds any more leaves the file with the next cleaning.
        assert_eq!(traces() - before, i64::from(!expected));
    }
}

#[test]
fn a_deleted_site_is_taken_down_and_its_name_stays_held() {
    let scene = Scene::new();
    let garden = scene.number("SELECT id FROM sites WHERE name = 'garden'");
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    scene.end(garden);
    let case = done(scene.handle(1, true, NOW + 5));
    assert!(case.site.is_none() && case.handling.unwrap().taken_down);
    let hold = scene.hold("garden");
    assert_eq!(hold, Some((None, NOW + 5 + HOLD, None, None)));
    files_gone(&scene.db);
    assert_eq!(
        scene.ask("garden", scene.alice, NOW + 4 + HOLD),
        SiteCreation::NameTaken
    );
}

/// The name of a site that is blocked is held whatever comes of later reports about it.
#[test]
fn a_blocked_name_does_not_wait_for_a_case() {
    let scene = Scene::new();
    let garden = scene.number("SELECT id FROM sites WHERE name = 'garden'");
    let _blocked = scene.put_block(garden, &block("a", "", false), NOW);
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    scene.end(garden);
    let held = Some((None, NOW + HOLD, None, None));
    assert_eq!(scene.hold("garden"), held);
    let _closed = done(scene.handle(1, false, NOW + 1));
    assert_eq!(scene.hold("garden"), held);
}

/// Nobody holds more names than they may have sites by reporting their own.
#[test]
fn names_that_wait_for_a_moderator_count() {
    let scene = Scene::new();
    let used = |user: i64| {
        let conn = scene.db.lock().unwrap();
        crate::sites::names_of(&conn, user, None, NOW + 1).unwrap()
    };
    let SiteCreation::Created { site, .. } = scene.ask("shed", scene.alice, NOW) else {
        panic!("refused");
    };
    assert_eq!(scene.take(1, "shed.example.org"), Taken::Kept);
    assert_eq!(used(scene.alice), 2);
    scene.end(site.id);
    assert_eq!(used(scene.alice), 2);
    assert_eq!(used(scene.user("bob")), 0);
    let _down = done(scene.handle(1, true, NOW));
    assert_eq!(used(scene.alice), 1);
}

#[test]
fn a_reported_site_is_deleted_in_one_step() {
    let scene = Scene::new();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    let delete = HandleReportRequest {
        delete_site: true,
        ..request(true, "a phishing page")
    };
    let case = done(scene.decide(1, &delete, NOW));
    assert!(case.site.is_none());
    assert_eq!(case.handling.unwrap().note, "a phishing page");
    assert_eq!(scene.number("SELECT count(*) FROM sites"), 0);
    assert_eq!(scene.number("SELECT count(*) FROM site_removals"), 1);
    assert_eq!(scene.hold("garden"), Some((None, NOW + HOLD, None, None)));
    assert_eq!(
        scene.actions(),
        ["site.blocked", "report.handled"],
        "the deletion itself is `deleted`"
    );
    assert!(!scene.is_served("garden"));
}

#[test]
fn a_block_by_hand_says_why_and_can_be_changed() {
    let scene = Scene::new();
    let garden = scene.number("SELECT id FROM sites WHERE name = 'garden'");
    let first = block("a bank", "", false);
    assert_eq!(scene.put_block(999, &first, NOW), BlockWrite::NotFound);
    let BlockWrite::Written {
        change,
        previous,
        site,
    } = scene.put_block(garden, &first, NOW)
    else {
        panic!("not written");
    };
    assert_eq!((change, previous), (Change::Created, None));
    assert_eq!(
        site.blocked,
        Some(Box::new(crate::SiteBlocked {
            at: NOW,
            block: first.clone(),
            appeal: None,
        }))
    );
    assert!(!scene.is_served("garden"));
    let same = scene.put_block(garden, &first, NOW + 1);
    assert!(matches!(
        same,
        BlockWrite::Written {
            change: Change::Unchanged,
            ..
        }
    ));

    let second = SiteBlock {
        message: "It asks for passwords.".to_owned(),
        appeal_note: "Asked again by mail; it stays.".to_owned(),
        ..first.clone()
    };
    let tag = |site: &Site| Preconditions {
        if_match: Some(Condition::parse(&format!("\"{}\"", block_etag(site).unwrap())).unwrap()),
        if_none_match: None,
    };
    let write = |preconditions: &Preconditions, dry_run| {
        scene
            .db
            .put_site_block(garden, &second, preconditions, &ctx(NOW + 2, dry_run))
            .unwrap()
    };
    assert!(matches!(
        write(&tag(&site), true),
        BlockWrite::Written {
            change: Change::Updated,
            ..
        }
    ));
    let BlockWrite::Written {
        previous,
        site: changed,
        ..
    } = write(&tag(&site), false)
    else {
        panic!("not written");
    };
    assert_eq!(previous, Some(first));
    let blocked = changed.blocked.clone().unwrap();
    assert_eq!((blocked.at, blocked.block), (NOW, second.clone()));
    assert_ne!(block_etag(&changed), block_etag(&site));
    // The owner sees the message, so the site is another one.
    assert_ne!(changed.etag(), site.etag());
    assert_eq!(write(&tag(&site), false), BlockWrite::PreconditionFailed);
    assert_eq!(
        scene
            .db
            .remove_site_block(garden, &tag(&site), &ctx(NOW, false))
            .unwrap(),
        BlockEnd::PreconditionFailed
    );
    assert_eq!(scene.actions(), ["site.blocked", "site.block_changed"]);
    let (read, owner) = scene.db.site_for_moderators(garden).unwrap().unwrap();
    assert_eq!(
        (read.etag(), owner.as_deref()),
        (changed.etag(), Some("alice"))
    );
    assert_eq!(scene.db.site_for_moderators(999).unwrap(), None);
    assert!(matches!(
        scene
            .db
            .remove_site_block(garden, &tag(&changed), &ctx(NOW, false))
            .unwrap(),
        BlockEnd::Ended(_)
    ));
    assert_eq!(
        block_etag(&scene.db.site_for_moderators(garden).unwrap().unwrap().0),
        None
    );
}

/// What only moderators read changes nothing for the owner.
#[test]
fn an_owner_sees_no_change_of_a_note() {
    let scene = Scene::new();
    let garden = scene.number("SELECT id FROM sites WHERE name = 'garden'");
    let tag = |block: &SiteBlock| {
        let _written = scene.put_block(garden, block, NOW);
        scene
            .db
            .site_for_moderators(garden)
            .unwrap()
            .unwrap()
            .0
            .etag()
    };
    assert_eq!(tag(&block("a", "m", false)), tag(&block("b", "m", false)));
    assert_ne!(tag(&block("b", "m", false)), tag(&block("b", "n", false)));
}

/// Another case about a site that is blocked adds to what was said, and takes nothing away.
#[test]
fn a_second_case_keeps_the_first_reason() {
    let scene = Scene::new();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    let two_clicks = HandleReportRequest {
        block_content: true,
        ..request(true, " ")
    };
    let case = done(scene.decide(1, &two_clicks, NOW));
    let said = |case: ReportCase| case.site.unwrap().0.blocked.unwrap().block;
    assert_eq!(said(case), block("report 1", "", true));
    assert_eq!(scene.take(2, GARDEN), Taken::Kept);
    assert_eq!(
        said(done(scene.handle(2, true, NOW))),
        block("report 1", "", true)
    );
    assert_eq!(
        scene.actions(),
        ["site.blocked", "report.handled", "report.handled"]
    );
    assert_eq!(scene.take(3, GARDEN), Taken::Kept);
    let with_message = HandleReportRequest {
        owner_message: "Please write to us.".to_owned(),
        ..request(true, "again")
    };
    assert_eq!(
        said(done(scene.decide(3, &with_message, NOW))),
        block("report 1", "Please write to us.", true)
    );
    assert_eq!(scene.take(4, GARDEN), Taken::Kept);
    assert_eq!(
        said(done(scene.handle(4, true, NOW))),
        block("report 1", "Please write to us.", true)
    );
}

#[test]
fn a_ban_disables_the_account_and_keeps_its_reason() {
    let scene = Scene::new();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    let ban = |id: i64, actor, own: Option<i64>, preconditions: &Preconditions, dry_run| {
        scene
            .db
            .ban_owner(
                id,
                (actor, own),
                "the third one",
                preconditions,
                &ctx(NOW, dry_run),
            )
            .unwrap()
    };
    let none = Preconditions::default();
    let before = scene.cases().remove(0);
    assert_eq!(
        ban(9, Role::Moderator, None, &none, false),
        BanStep::NotFound
    );
    assert_eq!(
        ban(1, Role::User, None, &none, false),
        BanStep::NotAllowed(Role::User)
    );
    assert!(matches!(
        ban(1, Role::Moderator, Some(scene.alice), &none, false),
        BanStep::Refused(why) if *why == PersonWrite::OwnAccount
    ));
    assert!(matches!(
        ban(1, Role::Moderator, None, &none, true),
        BanStep::Done(..)
    ));
    assert!(scene.is_served("garden") && scene.actions().is_empty());

    let at = served();
    let BanStep::Done(case, written) = ban(1, Role::Moderator, None, &none, false) else {
        panic!("refused");
    };
    assert_eq!(served().answers - at.answers, 1);
    assert_eq!(case.ban, Some((NOW, "the third one".to_owned())));
    assert_eq!(scene.db.report_case(1).unwrap(), Some(*case.clone()));
    assert_ne!(case.etag(), before.etag());
    assert!(case.handling.is_none());
    assert!(
        matches!(*written, PersonWrite::Written { change: Change::Updated, sites, .. } if sites.offline == 1)
    );
    assert!(!scene.is_served("garden"));
    assert_eq!(scene.actions(), ["report.owner_banned"]);
    let old = Preconditions {
        if_match: Some(Condition::parse(&format!("\"{}\"", before.etag())).unwrap()),
        if_none_match: None,
    };
    assert_eq!(
        ban(1, Role::Admin, None, &old, false),
        BanStep::PreconditionFailed
    );
}

#[test]
fn whom_a_moderator_cannot_ban() {
    let scene = Scene::new();
    assert_eq!(scene.take(1, GARDEN), Taken::Kept);
    let ban = |actor| {
        scene
            .db
            .ban_owner(
                1,
                (actor, None),
                "a",
                &Preconditions::default(),
                &ctx(NOW, true),
            )
            .unwrap()
    };
    for role in ["moderator", "admin"] {
        scene.sql(&format!(
            "UPDATE users SET role = '{role}' WHERE id = {}",
            scene.alice
        ));
        assert_eq!(
            ban(Role::Moderator),
            BanStep::NotAllowed(Role::parse(role).unwrap())
        );
        assert!(matches!(ban(Role::Admin), BanStep::Done(..)));
    }
    scene.sql("UPDATE users SET kind = 'service', role = 'user' WHERE login = 'alice'");
    assert!(matches!(
        ban(Role::Admin),
        BanStep::Refused(why) if *why == PersonWrite::ServiceAccount
    ));
    scene.sql("UPDATE report_cases SET owner_id = NULL");
    assert_eq!(ban(Role::Admin), BanStep::NoOwner);
}

/// SF102: the owner says something against the block, once.
#[test]
fn an_appeal_is_there_once_for_each_block() {
    let scene = Scene::new();
    let garden = scene.number("SELECT id FROM sites WHERE name = 'garden'");
    let alice = scene.number("SELECT owner_id FROM sites WHERE name = 'garden'");
    let appeal = |whose, now, dry_run| {
        scene
            .db
            .appeal_block(garden, whose, "It is mine.", &ctx(now, dry_run))
            .unwrap()
    };
    let owner = Whose::Account(alice);
    assert_eq!(
        appeal(owner, NOW, false),
        SiteStep::Refused(Refusal::NotBlocked)
    );
    let _blocked = scene.put_block(garden, &block("a", "", false), NOW);
    let site = || scene.db.site_for_moderators(garden).unwrap().unwrap().0;
    let before = site();
    assert_eq!(
        appeal(Whose::Account(alice + 1), NOW, false),
        SiteStep::NotFound
    );
    assert!(matches!(
        appeal(owner, NOW + 1, true),
        SiteStep::Done(Change::Updated, _)
    ));
    assert_eq!(site(), before);
    let SiteStep::Done(Change::Updated, after) = appeal(owner, NOW + 1, false) else {
        panic!("not written");
    };
    assert_eq!(*after, site());
    let said = Appeal {
        at: NOW + 1,
        text: "It is mine.".to_owned(),
    };
    assert_eq!(after.appeal(), Some(&said));
    assert_ne!(after.etag(), before.etag());
    assert_ne!(block_etag(&after), block_etag(&before));
    assert_eq!(
        appeal(Whose::Everybody, NOW + 2, false),
        SiteStep::Refused(Refusal::Appealed)
    );
    let _changed = scene.put_block(garden, &block("b", "It stays.", false), NOW);
    assert_eq!(site().appeal(), Some(&said));
    assert_eq!(
        scene.actions(),
        ["site.blocked", "site.block_appealed", "site.block_changed"]
    );
    let listed = |appealed| {
        let query = BlockQuery {
            appealed,
            ..BlockQuery::default()
        };
        scene.db.blocked_sites(&query).unwrap().sites.len()
    };
    assert_eq!([None, Some(true), Some(false)].map(listed), [1, 1, 0]);
    let none = Preconditions::default();
    let _ended = scene
        .db
        .remove_site_block(garden, &none, &ctx(NOW, false))
        .unwrap();
    let _again = scene.put_block(garden, &block("a", "", false), NOW);
    assert_eq!(site().appeal(), None);
    assert_eq!([None, Some(true), Some(false)].map(listed), [1, 0, 1]);
}
