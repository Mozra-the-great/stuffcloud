//! Reports about sites (H-11, #55, ADR 0082): from the file that `edge` leaves to the site that is offline, through the API.

use std::sync::Arc;
use std::time::Duration;

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::maintenance::purge_once;
use stuffcloud_app::report_files::{Pass, ReportFiles, spawn_report_keeper, take_over_once};
use stuffcloud_app::resource::rfc3339;
use stuffcloud_app::server::router;
use stuffcloud_core::session::Role;
use stuffcloud_core::site_report::{Reason, Report, ReportId};

use crate::anonymous_sites::{Visitor, zone_for_all};
use crate::common::{Browser, EPOCH, Reply, TestApp};
use crate::hosted::{DAY, GARDEN, Hosted, MEADOW, eventually, put_zone};

const REPORTS: &str = "/api/v1/admin/reports";
const BLOCKS: &str = "/api/v1/admin/site-blocks";
const NOTE: &str = "It is <script>alert(1)</script> & asks\nfor my card.";

struct Scene {
    hosted: Hosted,
    mia: Browser,
}

fn directory(app: &TestApp) -> std::path::PathBuf {
    app.dir.path().join("reports")
}

/// The site `garden` is online, reports arrive, and `mia` is a moderator.
async fn scene() -> Scene {
    let mut hosted = Hosted::new().await;
    std::fs::create_dir(directory(&hosted.app)).unwrap();
    let files = ReportFiles::new(Some(directory(&hosted.app)));
    let state = hosted.app.state.clone().with_report_files(Arc::new(files));
    hosted.app.router = router(state.clone());
    hosted.app.state = state;
    hosted.publish(GARDEN, b"hello").await;
    let mia = hosted.app.login("mia", Role::Moderator);
    Scene { hosted, mia }
}

impl Scene {
    /// `edge` leaves a report about the garden.
    fn leave(&self, number: u128, reason: Reason, note: &str) {
        self.leave_about("garden.example.org", number, reason, note);
    }

    fn leave_about(&self, host: &str, number: u128, reason: Reason, note: &str) {
        let report = Report {
            host: host.to_owned(),
            reason,
            note: note.to_owned(),
            at: EPOCH,
        };
        let name = ReportId::from_bytes(number.to_be_bytes()).file_name();
        std::fs::write(directory(&self.hosted.app).join(name), report.to_file()).unwrap();
    }

    async fn report(&self, number: u128, reason: Reason, note: &str) {
        self.leave(number, reason, note);
        let pass = take_over_once(&self.hosted.app.state).await.unwrap();
        assert_eq!(
            pass,
            Ok(Pass {
                taken: 1,
                ..Pass::default()
            })
        );
    }

    async fn ask(&self, method: Method, path: &str, body: Option<Value>) -> Reply {
        self.hosted.ask(&self.mia, method, path, body).await
    }

    async fn read(&self, path: &str) -> Value {
        let reply = self.ask(Method::GET, path, None).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        reply.json()
    }

    async fn handle(&self, id: i64, body: Value) -> Reply {
        let path = format!("{REPORTS}/{id}/handle");
        self.ask(Method::POST, &path, Some(body)).await
    }

    fn is_online(&self) -> bool {
        self.hosted
            .routes()
            .iter()
            .any(|route| route.contains("garden"))
    }
}

#[tokio::test]
async fn a_report_reaches_the_moderators_as_it_was_written() {
    let scene = scene().await;
    let empty = scene.read(REPORTS).await;
    assert_eq!(empty, json!({"intake": "on", "cases": []}));
    scene.report(1, Reason::Phishing, NOTE).await;
    scene.report(2, Reason::Other, "").await;
    let list = scene.read(REPORTS).await;
    let time = rfc3339(EPOCH).unwrap();
    let case = &list["cases"][0];
    let expected = json!({
        "id": 1,
        "address": "garden.example.org",
        "count": 2,
        "reasons": [{"reason": "phishing", "count": 1}, {"reason": "other", "count": 1}],
        "first_reported_at": time,
        "last_reported_at": time,
        "site": {
            "id": 1,
            "address": "garden.example.org",
            "owner": "alice",
            "visibility": "internal",
            "has_password": false,
            "state": "published",
            "etag": case["site"]["etag"],
        },
        "etag": case["etag"],
    });
    assert_eq!(*case, expected);
    let reply = scene.ask(Method::GET, &format!("{REPORTS}/1"), None).await;
    assert_eq!(reply.header("etag"), case["etag"].as_str());
    let whole = reply.json();
    assert_eq!(
        whole["reports"],
        json!([
            {"reason": "phishing", "note": NOTE, "reported_at": time},
            {"reason": "other", "note": "", "reported_at": time},
        ])
    );
    assert_eq!((&whole["not_kept"], &whole["id"]), (&json!(0), &json!(1)));
    // Not a word of it in the log or in the audit log.
    assert_eq!(scene.hosted.logged("my card"), 0);
    let audit = scene.hosted.app.db.audit_log().unwrap();
    assert!(!audit.iter().any(|row| row.action.contains("report")));
    // Its owner is not told.
    let site = scene.hosted.get(GARDEN).await;
    assert!(!site.text().contains("report") && !site.text().contains("blocked"));
}

/// A flood of one reason hides no other, and a moderator sees how often each was given.
#[tokio::test]
async fn the_reasons_are_counted() {
    let scene = scene().await;
    for number in 0..22 {
        scene.report(number, Reason::Other, "").await;
    }
    let before = scene.read(&format!("{REPORTS}/1")).await;
    scene.report(30, Reason::Phishing, NOTE).await;
    scene.report(31, Reason::Phishing, "").await;
    let case = scene.read(&format!("{REPORTS}/1")).await;
    assert_ne!(case["etag"], before["etag"]);
    assert_eq!(
        case["reasons"],
        json!([{"reason": "phishing", "count": 2}, {"reason": "other", "count": 22}])
    );
    assert_eq!((&case["count"], &case["not_kept"]), (&json!(24), &json!(3)));
    assert_eq!(case["reports"].as_array().unwrap().len(), 21);
    assert_eq!(case["reports"][20]["note"], NOTE);
}

/// Without a place in the database a report waits in its file.
#[tokio::test]
async fn a_report_without_a_place_is_not_lost() {
    let scene = scene().await;
    scene.report(1, Reason::Other, "").await;
    scene.hosted.tamper(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 19999)
         INSERT INTO site_reports (case_id, file_id, reason, note, reported_at)
         SELECT 1, CAST(printf('%016d', i) AS BLOB), 'other', '', 1 FROM n",
    );
    scene.leave(2, Reason::Phishing, NOTE);
    let pass = take_over_once(&scene.hosted.app.state).await.unwrap();
    let waits = Pass {
        stuck: 1,
        ..Pass::default()
    };
    assert_eq!(pass, Ok(waits));
    assert_eq!(
        std::fs::read_dir(directory(&scene.hosted.app))
            .unwrap()
            .count(),
        1
    );
    assert_eq!(
        scene.handle(1, json!({"take_down": false})).await.status,
        200
    );
    scene.report(2, Reason::Phishing, NOTE).await;
    assert_eq!(scene.read(REPORTS).await["cases"][0]["count"], 1);
}

/// The way around a block that the security review of #573 found.
#[tokio::test]
async fn a_blocked_site_does_not_come_back_under_its_name() {
    let scene = scene().await;
    scene.report(1, Reason::Phishing, "").await;
    let done = scene.handle(1, json!({"take_down": true})).await;
    assert_eq!(done.status, 200, "{}", done.text());
    let alice = &scene.hosted.alice;
    let gone = scene.hosted.ask(alice, Method::DELETE, GARDEN, None).await;
    let until = rfc3339(EPOCH + 90 * DAY).unwrap();
    assert_eq!(gone.json()["name_held_until"], json!(until));
    let held = "SELECT count(*) FROM site_name_holds WHERE name = 'garden' AND owner_id IS NULL";
    assert_eq!(scene.hosted.number(held), 1);
}

#[tokio::test]
async fn a_blocked_site_stays_offline_until_a_moderator_ends_it() {
    let scene = scene().await;
    scene.report(1, Reason::Malware, NOTE).await;
    assert!(scene.is_online());
    let form = json!({"take_down": true, "note": "seen"});
    let path = format!("{REPORTS}/1/handle?dry_run=true");
    let trial = scene.ask(Method::POST, &path, Some(form.clone())).await;
    assert_eq!(trial.status, 200, "{}", trial.text());
    assert_eq!(trial.json()["dry_run"], true);
    assert!(scene.is_online());

    let done = scene.handle(1, form.clone()).await;
    assert_eq!(done.status, 200, "{}", done.text());
    let (document, now) = (done.json(), rfc3339(EPOCH).unwrap());
    assert_eq!(done.header("etag"), document["case"]["etag"].as_str());
    assert_eq!(
        document["case"]["handling"],
        json!({"handled_at": now, "taken_down": true, "note": "seen"})
    );
    assert_eq!(document["case"]["site"]["blocked_since"], json!(now));
    assert!(!scene.is_online());
    scene.handle(1, form).await.assert_problem(409, "conflict");

    // Its owner sees that it is blocked and nothing more, and gets it online with nothing.
    let site = scene.hosted.get(GARDEN).await.json();
    assert_eq!(site["meta"]["blocked_since"], json!(now));
    assert_eq!(site["meta"]["state"], "published");
    for step in ["take-down", "put-up"] {
        let reply = scene.hosted.post(&format!("{GARDEN}/{step}"), None).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert!(!scene.is_online(), "{step}");
    }
    let version = scene.hosted.version(GARDEN, b"another").await;
    let path = format!("{version}/publish");
    let reply = scene.hosted.post(&path, Some(json!({}))).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(!scene.is_online());

    let blocked = scene.read(BLOCKS).await;
    assert_eq!(blocked["sites"][0]["address"], "garden.example.org");
    assert_eq!(blocked["sites"].as_array().unwrap().len(), 1);
    let path = format!("{BLOCKS}/1");
    let trial = scene
        .ask(Method::DELETE, &format!("{path}?dry_run=true"), None)
        .await;
    assert_eq!(trial.json()["dry_run"], true);
    assert!(!scene.is_online());
    let ended = scene.ask(Method::DELETE, &path, None).await;
    assert_eq!(ended.status, 200, "{}", ended.text());
    assert_eq!(ended.json()["site"]["owner"], "alice");
    assert_eq!(ended.json()["site"].get("blocked_since"), None);
    assert!(scene.is_online());
    scene
        .ask(Method::DELETE, &path, None)
        .await
        .assert_problem(404, "not-found");
    for action in ["report.handled", "site.blocked", "site.released"] {
        let actors = scene.hosted.actors(action);
        assert_eq!(actors.len(), 1, "{action}");
        assert!(
            actors[0].starts_with(&format!("user:{}/", scene.mia.session.user.id)),
            "{action}"
        );
    }
}

#[tokio::test]
async fn reports_that_nobody_read_are_not_closed_by_accident() {
    let scene = scene().await;
    scene.report(1, Reason::Rights, "").await;
    let seen = scene.read(&format!("{REPORTS}/1")).await["etag"].clone();
    scene.report(2, Reason::Malware, NOTE).await;
    let path = format!("{REPORTS}/1/handle");
    let close = json!({"take_down": false, "note": ""});
    let with = |etag: &Value| {
        let mut headers = scene.mia.write_headers();
        headers.push(("if-match".to_owned(), etag.as_str().unwrap().to_owned()));
        headers
    };
    let call = async |etag: &Value| {
        let app = &scene.hosted.app;
        app.call(Method::POST, &path, &with(etag), Some(&close))
            .await
    };
    call(&seen).await.assert_problem(412, "precondition-failed");
    let now = scene.read(&format!("{REPORTS}/1")).await["etag"].clone();
    assert_eq!(call(&now).await.status, 200);
    assert!(scene.is_online());
    // One that comes later is a new case.
    scene.report(3, Reason::Malware, "").await;
    let open = scene.read(REPORTS).await;
    assert_eq!(open["cases"][0]["id"], 2);
    let handled = scene.read(&format!("{REPORTS}?state=handled")).await;
    assert_eq!(handled["cases"][0]["id"], 1);
    assert_eq!(handled["cases"].as_array().unwrap().len(), 1);
    let page = scene.read(&format!("{REPORTS}?after=2")).await;
    assert_eq!(page["cases"], json!([]));

    let blocks = format!("{BLOCKS}/1");
    assert_eq!(
        scene.handle(2, json!({"take_down": true})).await.status,
        200
    );
    let headers = with(&json!("\"another\""));
    let app = &scene.hosted.app;
    let reply = app.call(Method::DELETE, &blocks, &headers, None).await;
    reply.assert_problem(412, "precondition-failed");
}

#[tokio::test]
async fn a_site_that_is_gone_cannot_be_taken_down() {
    let scene = scene().await;
    scene.report(1, Reason::Illegal, "").await;
    let gone = scene
        .hosted
        .ask(&scene.hosted.alice, Method::DELETE, GARDEN, None)
        .await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    let case = scene.read(&format!("{REPORTS}/1")).await;
    assert_eq!(
        (&case["address"], case.get("site")),
        (&json!("garden.example.org"), None)
    );
    let refused = scene.handle(1, json!({"take_down": true})).await;
    let detail = refused.problem(409, "conflict")["detail"].clone();
    assert!(detail.as_str().unwrap().contains("the site is deleted"));
    assert_eq!(
        scene.handle(1, json!({"take_down": false})).await.status,
        200
    );
}

#[tokio::test]
async fn what_is_refused() {
    let scene = scene().await;
    scene.report(1, Reason::Illegal, "").await;
    for path in [
        format!("{REPORTS}?state=closed"),
        format!("{REPORTS}?limit=0"),
        format!("{BLOCKS}?state=open"),
    ] {
        let reply = scene.ask(Method::GET, &path, None).await;
        reply.assert_problem(400, "bad-request");
    }
    for path in [format!("{REPORTS}/7"), format!("{REPORTS}/x")] {
        let reply = scene.ask(Method::GET, &path, None).await;
        reply.assert_problem(404, "not-found");
        let path = format!("{path}/handle");
        let body = Some(json!({"take_down": true}));
        let reply = scene.ask(Method::POST, &path, body).await;
        reply.assert_problem(404, "not-found");
    }
    let site = format!("{BLOCKS}/x");
    let reply = scene.ask(Method::DELETE, &site, None).await;
    reply.assert_problem(404, "not-found");
    let long = json!({"take_down": true, "note": "a".repeat(1_001)});
    scene
        .handle(1, long)
        .await
        .assert_problem(422, "validation-failed");
    // Whoever owns the site does not decide about it.
    for path in [REPORTS, BLOCKS] {
        let reply = scene.hosted.get(path).await;
        reply.assert_problem(403, "forbidden");
    }
}

#[tokio::test]
async fn an_instance_says_whether_reports_arrive() {
    let scene = scene().await;
    std::fs::remove_dir(directory(&scene.hosted.app)).unwrap();
    assert_eq!(scene.read(REPORTS).await["intake"], "failing");
    let outcome = take_over_once(&scene.hosted.app.state).await.unwrap();
    assert!(outcome.is_err());
    assert_eq!(scene.hosted.logged("was taken over from edge"), 1);
    let metrics = |line: &str| {
        let text = scene.hosted.app.state.metrics().render().unwrap();
        text.contains(&format!("\nstuffcloud_{line}\n"))
    };
    assert!(metrics("site_reports_stuck 1") && metrics("site_report_cases_open 0"));
    std::fs::create_dir(directory(&scene.hosted.app)).unwrap();
    scene.report(1, Reason::Other, "").await;
    assert!(metrics("site_reports_stuck 0") && metrics("site_report_cases_open 1"));
    // A file that nobody can delete.
    let name = ReportId::from_bytes([9; 16]).file_name();
    std::fs::create_dir(directory(&scene.hosted.app).join(name)).unwrap();
    let _pass = take_over_once(&scene.hosted.app.state).await.unwrap();
    assert!(metrics("site_reports_stuck 1"));
    // Without a database there is nothing to say.
    scene
        .hosted
        .app
        .sql("DROP TABLE site_reports; DROP TABLE report_cases");
    assert_eq!(take_over_once(&scene.hosted.app.state).await, None);
    let off = Hosted::new().await;
    let reply = off.ask(&off.root, Method::GET, REPORTS, None).await;
    assert_eq!(reply.json()["intake"], "off");
}

#[tokio::test]
async fn the_keeper_takes_them_over_by_itself() {
    let scene = scene().await;
    let keeper = spawn_report_keeper(scene.hosted.app.state.clone(), Duration::from_millis(5));
    for number in 1..=2 {
        scene.leave(number, Reason::Other, "");
        let kept = i64::try_from(number).unwrap();
        eventually(|| scene.hosted.number("SELECT count(*) FROM site_reports") == kept).await;
    }
    keeper.abort();
}

#[tokio::test]
async fn a_handled_report_goes_after_half_a_year() {
    let mut scene = scene().await;
    scene.hosted.publish(MEADOW, b"hello").await;
    scene.report(1, Reason::Other, NOTE).await;
    let done = scene.handle(1, json!({"take_down": false})).await;
    assert_eq!(done.status, 200, "{}", done.text());
    scene.report(2, Reason::Other, "").await;
    let count = |scene: &Scene| scene.hosted.number("SELECT count(*) FROM report_cases");
    scene.hosted.app.clock.advance(183 * DAY);
    let _purged = purge_once(&scene.hosted.app.state).await;
    assert_eq!(count(&scene), 2);
    scene.hosted.app.clock.advance(1);
    let purged = purge_once(&scene.hosted.app.state).await;
    assert_eq!((purged, count(&scene)), (1, 1));
    // An open one waits as long as it takes.
    scene.mia = scene.hosted.app.session_for(scene.mia.session.user.id);
    let open = scene.read(REPORTS).await;
    assert_eq!(open["cases"][0]["id"], 2);
}

/// A site without an account is reported, taken down and given back like any other. Nobody is named as its owner, and its key opens nothing that
/// a moderator closed (#54).
#[tokio::test]
async fn a_site_of_nobody_is_reported_and_blocked() {
    let scene = scene().await;
    let app = &scene.hosted.app;
    put_zone(app, "example.org", &zone_for_all());
    let (holder, name) = Visitor::at("192.168.1.20").made(app).await;
    assert_eq!(holder.publish(app, "hello").await.status, 200);
    let online = || {
        let routes = scene.hosted.routes();
        routes.iter().any(|route| route.contains(&name))
    };
    assert!(online());
    let host = format!("{name}.example.org");
    scene.leave_about(&host, 1, Reason::Phishing, "");
    let _pass = take_over_once(&app.state).await.unwrap().unwrap();
    let case = scene.read(REPORTS).await["cases"][0].clone();
    assert_eq!(case["address"], host);
    assert_eq!(case["site"]["state"], "published");
    assert!(case["site"].get("owner").is_none());
    let id = case["id"].as_i64().unwrap();
    let handled = scene
        .handle(id, json!({"take_down": true, "note": ""}))
        .await;
    assert_eq!(handled.status, 200, "{}", handled.text());
    assert!(!online());

    let site = "/api/v1/anonymous-site";
    let read = holder.ask(app, Method::GET, site, None).await.json();
    assert!(read["meta"]["blocked_since"].is_string());
    // As for a site of an account: its state can go on, and nothing brings it online.
    for step in ["take-down", "put-up"] {
        let reply = holder.act(app, step).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert!(!online(), "{step}");
    }
    let longer = Some(json!({"lifetime": "7d"}));
    let path = format!("{site}/lifetime");
    let longer = holder.ask(app, Method::PUT, &path, longer).await;
    assert_eq!(longer.status, 200, "{}", longer.text());
    assert_eq!(holder.publish(app, "another").await.status, 200);
    assert!(!online());
    // Its holder can still delete it. Then nobody has the name for a while.
    let gone = holder.ask(app, Method::DELETE, site, None).await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    assert!(gone.json()["name_held_until"].is_string());
}
