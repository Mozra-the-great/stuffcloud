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
use crate::tests::{delete_site, publish};
use crate::{NewSite, SiteCreation, SiteHost, SiteName, SiteOwner};

const NOW: i64 = 1_800_000_000_000;
const GARDEN: &str = "garden.example.org";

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
                (take_down, "seen"),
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

fn done(step: CaseStep) -> ReportCase {
    match step {
        CaseStep::Done(case) => *case,
        other => panic!("{other:?}"),
    }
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
    };
    assert_eq!(garden.reports, [report(NOW + 5), report(NOW + 2)]);
    assert_eq!((garden.not_kept, &garden.handling), (0, &None));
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
    assert_eq!((garden.reports.len(), garden.not_kept), (20, 2));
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
    assert_eq!(before.blocked_at, None);
    let case = done(scene.handle(1, true, NOW));
    assert!(case.handling.unwrap().taken_down);
    let site = case.site.unwrap().0;
    assert_eq!(
        (site.blocked_at, site.state),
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
    assert!(matches!(up, SiteStep::Done(crate::Change::Updated, _)));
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
            .blocked_sites(&BlockQuery { after, limit })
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
            .release_site(id.into(), &ctx(NOW + 4, dry_run))
            .unwrap()
    };
    let released = |step| match step {
        SiteStep::Done(crate::Change::Updated, site) => site.blocked_at,
        other => panic!("{other:?}"),
    };
    assert_eq!(released(release(site.id, true)), None);
    assert!(!scene.is_served("garden"));
    assert_eq!(released(release(site.id, false)), None);
    assert!(scene.is_served("garden") && !scene.is_served("shed"));
    assert_eq!(release(site.id, false), SiteStep::NotFound);
    assert_eq!(release(999, false), SiteStep::NotFound);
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
    assert_eq!(case.site.unwrap().0.blocked_at, Some(NOW));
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
        .handle_case(1, &none, (true, ""), &ctx(NOW, true))
        .unwrap();
    let dry = done(dry);
    assert_eq!(dry.site.unwrap().0.blocked_at, Some(NOW));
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
            .handle_case(1, preconditions, (false, ""), &ctx(NOW, false))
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
                (take_down, ""),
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
            .release_site(site.into(), &ctx(NOW, dry_run))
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
    assert_eq!(scene.handle(1, true, NOW), CaseStep::SiteGone);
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
    let _done = done(scene.handle(1, true, NOW));
    assert_eq!(scene.number("SELECT count(*) FROM site_blocks"), 1);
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

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Whatever comes in which order, and also twice: every report about a site is kept or counted, once if it is kept, and no case holds more than
    /// its share.
    #[test]
    fn no_report_is_lost_or_kept_twice(
        reports in prop::collection::vec((0_i64..40, any::<bool>(), 0_i64..100), 1..80),
        handle_at in 0_usize..80,
    ) {
        let scene = Scene::new();
        let _shed = scene.site("shed");
        let mut kept = std::collections::BTreeSet::new();
        let mut counted = Vec::new();
        for (index, (number, in_garden, at)) in reports.into_iter().enumerate() {
            if index == handle_at {
                for case in scene.cases() {
                    let _done = scene.handle(case.id, false, NOW);
                }
            }
            let host = if in_garden { GARDEN } else { "shed.example.org" };
            match scene.db.take_report(id(number), &about(host, "", at), NOW).unwrap() {
                Taken::Kept => prop_assert!(kept.insert(number)),
                Taken::Known => prop_assert!(kept.contains(&number)),
                Taken::Counted => counted.push(number),
                Taken::NoSite => prop_assert!(false),
            }
        }
        let number = |sql| usize::try_from(scene.number(sql)).unwrap();
        prop_assert_eq!(number("SELECT count(*) FROM site_reports"), kept.len());
        prop_assert_eq!(number("SELECT sum(not_kept) FROM report_cases"), counted.len());
        prop_assert!(number("SELECT max(n) FROM (SELECT count(*) AS n FROM site_reports GROUP BY case_id)") <= 20);
        for case in scene.cases() {
            prop_assert!(!case.reports.is_empty());
            prop_assert!(case.last_at >= case.reports.iter().map(|one| one.reported_at).max().unwrap());
        }
    }
}
