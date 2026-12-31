//! What moderators do about sites (H-11, #55, ADR 0084): the blocklist at every way to publish, the block of a site and what its owner reads, the ban of
//! an owner, and the name of a site that is deleted while it is reported.

use std::time::Duration;

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::Role;
use stuffcloud_core::site_report::Reason;

use crate::anonymous_sites::{Visitor, zone_for_all};
use crate::common::{EPOCH, Reply, bearer};
use crate::crafted::{self, Entry};
use crate::edit_links::linked;
use crate::hosted::{Fault, GARDEN, HOUR, MEADOW, When, eventually, put_zone};
use crate::reports::{BLOCKS, REPORTS, Scene, scene};
use crate::site_archive;
use crate::site_texts::notes;

const LIST: &str = "/api/v1/admin/blocklist";
/// The hash of `hello`, which is what the garden shows.
const HELLO: &str = "sha256:2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

fn blocked(reply: &Reply) {
    let problem = reply.problem(409, "content-blocked");
    let detail = problem["detail"].as_str().unwrap();
    // Not a word about which file it is.
    assert!(
        !detail.contains("index") && !detail.contains("sha256"),
        "{detail}"
    );
}

impl Scene {
    async fn put_entry(&self, entry: &str) -> Reply {
        let path = format!("{LIST}/{}", entry.replace('/', "%2F"));
        let body = json!({"reason": "a kit", "site": null});
        self.ask(Method::PUT, &path, Some(body)).await
    }

    async fn entries(&self) -> Vec<String> {
        let page = self.read(LIST).await;
        let entries = page["entries"].as_array().unwrap().iter();
        entries
            .map(|entry| entry["entry"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Reports the garden and takes it down: the two clicks of #55.
    async fn take_down(&self, more: &Value) {
        self.report(1, Reason::Phishing, "").await;
        let mut form = json!({"take_down": true});
        form.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let done = self.handle(1, form).await;
        assert_eq!(done.status, 200, "{}", done.text());
    }

    /// `alice` sends `content` to a new site and publishes it.
    async fn try_to_publish(&self, site: &str, file: &str, content: &'static [u8]) -> Reply {
        let hosted = &self.hosted;
        if hosted.get(site).await.status == 404 {
            hosted.create(site).await;
        }
        // What was refused before is still there.
        let before = hosted.get(site).await.json()["meta"]["version"]["id"].clone();
        if let Some(id) = before.as_str() {
            let path = format!("{site}/versions/{id}");
            let dropped = hosted.ask(&hosted.alice, Method::DELETE, &path, None).await;
            assert_eq!(dropped.status, 200, "{}", dropped.text());
        }
        let version = hosted.start(site).await;
        assert_eq!(
            hosted.upload(&version, "index.html", b"front").await.status,
            201
        );
        let sent = hosted.upload(&version, file, content).await;
        assert!(sent.status.is_success(), "{}", sent.text());
        hosted
            .post(&format!("{version}/publish"), Some(json!({})))
            .await
    }
}

/// The acceptance of #55: taken down in two clicks, and it stays blocked when it is uploaded again.
#[tokio::test]
async fn a_site_that_was_taken_down_does_not_come_back() {
    let scene = scene().await;
    scene.take_down(&json!({})).await;
    assert!(!scene.is_online());
    // Under another name, by the same person and at once: nobody is faster than the store keeper.
    blocked(&scene.try_to_publish(MEADOW, "index.html", b"hello").await);
    assert_eq!(scene.entries().await, [HELLO]);
    // Also under another name of the file.
    blocked(
        &scene
            .try_to_publish(MEADOW, "deep/other.html", b"hello")
            .await,
    );
    // By somebody without an account.
    let app = &scene.hosted.app;
    put_zone(app, "example.org", &zone_for_all());
    let (holder, name) = Visitor::at("192.168.1.20").made(app).await;
    blocked(&holder.publish(app, "hello").await);
    // In an archive, for which the version before has to go.
    let id = scene.hosted.get(MEADOW).await.json()["meta"]["version"]["id"].clone();
    let path = format!("{MEADOW}/versions/{}", id.as_str().unwrap());
    let dropped = scene
        .hosted
        .ask(&scene.hosted.alice, Method::DELETE, &path, None)
        .await;
    assert_eq!(dropped.status, 200, "{}", dropped.text());
    let zip = crafted::site([Entry::stored("a.html", b"hello")]);
    let path = format!("{MEADOW}/archive");
    let request = site_archive::request(&scene.hosted.alice, &path, &zip);
    let reply = app.send(request).await;
    assert_eq!(reply.status, 201, "{}", reply.text());
    let version = reply.json()["resource"]["meta"]["version"]["id"].clone();
    let path = format!("{MEADOW}/versions/{}/publish", version.as_str().unwrap());
    blocked(&scene.hosted.post(&path, Some(json!({}))).await);
    let routes = scene.hosted.routes();
    assert!(
        !routes
            .iter()
            .any(|route| route.contains("meadow") || route.contains(&name))
    );
    // Something else is no problem.
    let fine = scene.try_to_publish(MEADOW, "index.html", b"hello!").await;
    assert_eq!(fine.status, 200, "{}", fine.text());
    assert_eq!(scene.hosted.actors("site.content_refused").len(), 4);
    // The end of the block gives the content free as well.
    let ended = scene
        .ask(Method::DELETE, &format!("{BLOCKS}/1"), None)
        .await;
    assert_eq!(ended.status, 200, "{}", ended.text());
    assert_eq!(scene.entries().await, Vec::<String>::new());
    let fine = scene.try_to_publish(MEADOW, "index.html", b"hello").await;
    assert_eq!(fine.status, 200, "{}", fine.text());
}

/// A new version is refused, and what was online before stays.
#[tokio::test]
async fn a_new_version_with_something_blocked_changes_nothing() {
    let scene = scene().await;
    assert_eq!(scene.put_entry("text:evil.example").await.status, 201);
    assert_eq!(scene.put_entry("path:*/wp-login.html").await.status, 201);
    for (file, content) in [
        ("a.js", &b"send('https://EVIL.example/')"[..]),
        ("bank/WP-Login.html", b"nothing"),
    ] {
        blocked(&scene.try_to_publish(GARDEN, file, content).await);
        assert!(scene.is_online());
        let site = scene.hosted.get(GARDEN).await.json();
        // The version is still there, so the file can be taken out of it.
        assert_eq!(site["meta"]["state"], "published");
        assert!(site["meta"]["version"]["id"].is_string(), "{site}");
    }
    let served = scene.hosted.served();
    assert_eq!(served, ["example.org/garden/index.html"]);
    // Nobody can publish while the list cannot be read.
    let id = scene.hosted.get(GARDEN).await.json()["meta"]["version"]["id"].clone();
    let version = format!("{GARDEN}/versions/{}", id.as_str().unwrap());
    scene.hosted.tamper("ALTER TABLE resources RENAME TO gone");
    let reply = scene
        .hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await;
    assert_eq!(reply.status, 500, "{}", reply.text());
    scene.hosted.tamper("ALTER TABLE gone RENAME TO resources");
    scene.hosted.keep_store().await;
    assert_eq!(
        scene
            .hosted
            .number("SELECT count(*) FROM site_drafts WHERE state = 'publishing'"),
        0
    );
}

#[tokio::test]
async fn a_disk_that_fails_lets_nothing_through() {
    let scene = scene().await;
    assert_eq!(scene.put_entry("text:evil.example").await.status, 201);
    scene.hosted.store.fail("list", Fault::Broken(When::Before));
    let reply = scene.try_to_publish(MEADOW, "a.js", b"evil.example").await;
    assert!(reply.status.is_server_error(), "{}", reply.text());
    // The keeper goes on with it, and it is still refused.
    scene.hosted.keep_store().await;
    assert!(
        !scene
            .hosted
            .routes()
            .iter()
            .any(|route| route.contains("meadow"))
    );
    assert_eq!(scene.hosted.actors("site.content_refused").len(), 1);
}

#[tokio::test]
async fn texts_are_checked_whoever_writes_them() {
    let scene = scene().await;
    let hosted = &scene.hosted;
    hosted.text(MEADOW, "one").await;
    let link = hosted.link(MEADOW).await;
    assert_eq!(scene.put_entry("text:evil.example").await.status, 201);
    blocked(&hosted.put_text(MEADOW, &notes("see Evil.Example")).await);
    blocked(&hosted.change_with(&link, &linked("see evil.example")).await);
    assert_eq!(hosted.first_file(MEADOW).await, "one");
    let fine = hosted.change_with(&link, &linked("two")).await;
    assert_eq!(fine.status, 200, "{}", fine.text());

    // A text that was taken down: what its author wrote is on the list, not the page of the app.
    let id = hosted.get(MEADOW).await.json()["meta"]["id"]
        .as_i64()
        .unwrap();
    let form = json!({"note": "no", "message": "", "appeal_note": "", "block_content": true});
    let block = scene
        .ask(Method::PUT, &format!("{BLOCKS}/{id}"), Some(form))
        .await;
    assert_eq!(block.status, 201, "{}", block.text());
    let lawn = "/api/v1/sites/example.org/lawn";
    hosted.create(lawn).await;
    blocked(&hosted.put_text(lawn, &notes("two")).await);
    assert_eq!(hosted.put_text(lawn, &notes("three")).await.status, 201);
}

/// What was offline when it was forbidden does not come back.
#[tokio::test]
async fn a_site_that_is_offline_is_checked_before_it_comes_back() {
    let scene = scene().await;
    let hosted = &scene.hosted;
    let put_up = format!("{GARDEN}/put-up");
    let down = hosted.post(&format!("{GARDEN}/take-down"), None).await;
    assert_eq!(down.status, 200, "{}", down.text());
    assert_eq!(scene.put_entry(HELLO).await.status, 201);
    blocked(&hosted.post(&put_up, None).await);
    let longer = json!({"lifetime": "7d"});
    let lifetime = format!("{GARDEN}/lifetime");
    let ask = |body: &Value| hosted.ask(&hosted.alice, Method::PUT, &lifetime, Some(body.clone()));
    blocked(&ask(&longer).await);
    assert!(!scene.is_online());
    let gone = scene
        .ask(Method::DELETE, &format!("{LIST}/{HELLO}"), None)
        .await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    let up = hosted.post(&put_up, None).await;
    assert_eq!(up.status, 200, "{}", up.text());
    assert!(scene.is_online());
    // One that is online stays, and its time can go on.
    assert_eq!(scene.put_entry(HELLO).await.status, 201);
    assert_eq!(ask(&longer).await.status, 200);

    // The same for a site without an account.
    let app = &hosted.app;
    put_zone(app, "example.org", &zone_for_all());
    let (holder, _name) = Visitor::at("192.168.1.20").made(app).await;
    assert_eq!(holder.publish(app, "bad").await.status, 200);
    assert_eq!(holder.act(app, "take-down").await.status, 200);
    assert_eq!(scene.put_entry("path:index.html").await.status, 201);
    blocked(&holder.act(app, "put-up").await);
    let path = "/api/v1/anonymous-site/lifetime";
    blocked(&holder.ask(app, Method::PUT, path, Some(longer)).await);
    // A disk that fails lets nothing through.
    hosted.store.fail("list", Fault::Broken(When::Before));
    let reply = holder.act(app, "put-up").await;
    reply.assert_problem(503, "storage-unavailable");
}

/// The files are read before they go, however fast somebody deletes the site.
#[tokio::test]
async fn a_site_that_is_deleted_at_once_stays_blocked() {
    let scene = scene().await;
    scene.report(1, Reason::Phishing, "").await;
    let hosted = &scene.hosted;
    let gone = hosted
        .ask(&hosted.alice, Method::DELETE, GARDEN, None)
        .await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    // The answer says the same whether there is a report or not.
    assert!(!gone.text().contains("report"));
    hosted.keep_store().await;
    assert_eq!(hosted.served(), Vec::<String>::new());
    // The moderator comes a while later. The case has no site any more, but it can still be decided.
    let case = scene.read(&format!("{REPORTS}/1")).await;
    assert_eq!(
        (&case["address"], case.get("site")),
        (&json!("garden.example.org"), None)
    );
    assert_eq!(scene.entries().await, Vec::<String>::new());
    let done = scene.handle(1, json!({"take_down": true})).await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(done.json()["case"]["handling"]["taken_down"], true);
    assert_eq!(scene.entries().await, [HELLO]);
    blocked(&scene.try_to_publish(MEADOW, "index.html", b"hello").await);
    // Its name stays held for nobody.
    let held = "SELECT count(*) FROM site_name_holds WHERE name = 'garden' AND owner_id IS NULL";
    assert_eq!(hosted.number(held), 1);
    // What came from it goes although it is deleted.
    let path = format!("{LIST}/sites/1");
    let trial = scene
        .ask(Method::DELETE, &format!("{path}?dry_run=true"), None)
        .await;
    assert_eq!(trial.json(), json!({"dry_run": true, "removed": 1}));
    let gone = scene.ask(Method::DELETE, &path, None).await;
    assert_eq!(gone.json(), json!({"dry_run": false, "removed": 1}));
    assert_eq!(scene.entries().await, Vec::<String>::new());
}

/// The first open point of #55: nothing was wrong, so the owner gets the name back.
#[tokio::test]
async fn a_case_that_is_closed_gives_the_name_back() {
    for (after, is_held) in [(0, false), (25 * HOUR, true)] {
        let mut scene = scene().await;
        scene.hosted.app.clock.advance(after);
        scene.hosted.logins_again();
        scene.mia = scene.hosted.app.session_for(scene.mia.session.user.id);
        scene.report(1, Reason::Other, "").await;
        let hosted = &scene.hosted;
        let gone = hosted
            .ask(&hosted.alice, Method::DELETE, GARDEN, None)
            .await;
        assert_eq!(gone.status, 200, "{}", gone.text());
        let holds = |owner: &str| {
            hosted.number(&format!(
                "SELECT count(*) FROM site_name_holds WHERE owner_id IS {owner} NULL"
            ))
        };
        assert_eq!((holds(""), holds("NOT")), (1, 0));
        assert_eq!(
            scene.handle(1, json!({"take_down": false})).await.status,
            200
        );
        assert_eq!((holds(""), holds("NOT")), (0, i64::from(is_held)));
        // Its owner can have it again in both cases, once the files are gone.
        hosted.keep_store().await;
        hosted.create(GARDEN).await;
    }
}

#[tokio::test]
async fn a_moderator_deletes_a_reported_site() {
    let scene = scene().await;
    scene
        .take_down(&json!({"delete_site": true, "note": "a copy of a bank"}))
        .await;
    let hosted = &scene.hosted;
    hosted.get(GARDEN).await.assert_problem(404, "not-found");
    assert!(!scene.is_online());
    hosted.keep_store().await;
    assert_eq!(hosted.served(), Vec::<String>::new());
    assert_eq!(scene.entries().await, [HELLO]);
    // Nobody gets its name.
    let body = json!({"visibility": "internal"});
    let again = hosted
        .ask(&hosted.alice, Method::PUT, GARDEN, Some(body))
        .await;
    assert_eq!(again.status, 409, "{}", again.text());
    scene.report(2, Reason::Other, "").await;
    let refused = scene
        .handle(2, json!({"take_down": false, "delete_site": true}))
        .await;
    assert!(
        matches!(refused.status.as_u16(), 404 | 422),
        "{}",
        refused.text()
    );
}

/// SF88: the owner reads that the site is blocked and the sentence of the moderator, and nothing else.
#[tokio::test]
async fn the_owner_reads_the_sentence_and_nothing_else() {
    let scene = scene().await;
    let path = format!("{BLOCKS}/1");
    let missing = scene.ask(Method::GET, &path, None).await;
    missing.assert_problem(404, "not-found");
    let form = json!({"note": "secret-note", "message": "Please write to us.", "appeal_note": "secret-appeal", "block_content": false});
    let trial = scene
        .ask(
            Method::PUT,
            &format!("{path}?dry_run=true"),
            Some(form.clone()),
        )
        .await;
    assert_eq!(
        (trial.status.as_u16(), &trial.json()["result"]),
        (200, &json!("created"))
    );
    assert!(scene.is_online());
    let made = scene.ask(Method::PUT, &path, Some(form.clone())).await;
    assert_eq!(made.status, 201, "{}", made.text());
    assert!(!scene.is_online());
    let read = scene.ask(Method::GET, &path, None).await;
    assert_eq!(read.json(), made.json()["resource"]);
    assert_eq!(read.header("etag"), made.header("etag"));
    let list = scene.read(BLOCKS).await;
    assert_eq!(list["sites"][0]["block_etag"].as_str(), read.header("etag"));
    // Nothing goes on the list, because the moderator did not want that.
    scene.hosted.keep_store().await;
    assert_eq!(scene.entries().await, Vec::<String>::new());

    let site = scene.hosted.get(GARDEN).await;
    assert_eq!(
        site.json()["meta"]["blocked_message"],
        "Please write to us."
    );
    let copy = scene.hosted.post("/api/v1/account/export", None).await;
    assert!(
        copy.text().contains("Please write to us."),
        "{}",
        copy.text()
    );
    for reply in [&site, &copy] {
        assert!(!reply.text().contains("secret-"), "{}", reply.text());
    }

    // Without a message there is none.
    let quiet =
        json!({"note": "secret-note", "message": "", "appeal_note": "", "block_content": false});
    let mut headers = scene.mia.write_headers();
    headers.push(("if-match".to_owned(), "\"another\"".to_owned()));
    let app = &scene.hosted.app;
    let stale = app.call(Method::PUT, &path, &headers, Some(&quiet)).await;
    stale.assert_problem(412, "precondition-failed");
    let changed = scene.ask(Method::PUT, &path, Some(quiet)).await;
    assert_eq!(
        (changed.status.as_u16(), &changed.json()["result"]),
        (200, &json!("updated"))
    );
    let diff: Vec<Value> = changed.json()["diff"].as_array().unwrap().clone();
    let pointers: Vec<&Value> = diff.iter().map(|one| &one["pointer"]).collect();
    assert_eq!(pointers, ["/message", "/appeal_note"]);
    let site = scene.hosted.get(GARDEN).await.json();
    assert_eq!(site["meta"].get("blocked_message"), None);
    assert!(site["meta"]["blocked_since"].is_string());
    let empty = json!({"note": " ", "message": "", "appeal_note": "", "block_content": false});
    let refused = scene.ask(Method::PUT, &path, Some(empty)).await;
    refused.assert_problem(422, "validation-failed");
    // Its owner cannot read the block itself.
    scene
        .hosted
        .get(&path)
        .await
        .assert_problem(403, "forbidden");
}

#[tokio::test]
async fn a_ban_needs_a_new_proof_and_the_right_role() {
    let mut scene = scene().await;
    scene.report(1, Reason::Malware, "").await;
    let app = &scene.hosted.app;
    let path = format!("{REPORTS}/1/ban-owner");
    let form = json!({"reason": "the third one"});
    // No token, and no session that proved long ago who it is.
    let id = scene.mia.session.user.id;
    let old = app.session_created_at(id, EPOCH - 9 * HOUR / 60);
    let reply = app
        .call(Method::POST, &path, &old.write_headers(), Some(&form))
        .await;
    reply.assert_problem(403, "step-up-required");
    let token = app.token_for(id, "all", &["moderation:write"], None);
    let reply = app
        .call(Method::POST, &path, &[bearer(&token)], Some(&form))
        .await;
    reply.assert_problem(403, "forbidden");
    scene.mia = scene.hosted.app.session_for(id);
    let app = &scene.hosted.app;
    let reply = scene
        .ask(Method::POST, &path, Some(json!({"reason": ""})))
        .await;
    reply.assert_problem(422, "validation-failed");
    let trial = scene
        .ask(
            Method::POST,
            &format!("{path}?dry_run=true"),
            Some(form.clone()),
        )
        .await;
    assert_eq!(
        (trial.status.as_u16(), &trial.json()["dry_run"]),
        (200, &json!(true))
    );
    assert_eq!(scene.hosted.get(GARDEN).await.status, 200);

    let done = scene.ask(Method::POST, &path, Some(form.clone())).await;
    assert_eq!(done.status, 200, "{}", done.text());
    let document = done.json();
    assert_eq!(
        (&document["result"], &document["sites_offline"]),
        (&json!("updated"), &json!(1))
    );
    assert_eq!(document["ended"]["sessions"], 1);
    assert_eq!(document["case"]["ban"]["reason"], "the third one");
    assert_eq!(done.header("etag"), document["case"]["etag"].as_str());
    // The case waits for its decision, and `alice` is out.
    assert_eq!(document["case"].get("handling"), None);
    assert!(!scene.is_online());
    scene
        .hosted
        .get(GARDEN)
        .await
        .assert_problem(401, "unauthenticated");
    assert_eq!(scene.hosted.actors("report.owner_banned").len(), 1);

    // Moderators and admins are the business of an admin.
    for (number, login, role, status, slug) in [
        (2, "other-mod", Role::Moderator, 403, "forbidden"),
        (3, "other-admin", Role::Admin, 403, "forbidden"),
        (4, "mia", Role::Moderator, 409, "own-account"),
    ] {
        let owner = if login == "mia" {
            scene.mia.session.user.id
        } else {
            app.login(login, role).session.user.id
        };
        scene.hosted.tamper(&format!(
            "INSERT INTO report_cases (id, site_id, owner_id, address, opened_at, last_at)
             VALUES ({number}, 100 + {number}, {owner}, 'other.example.org', 0, 0)"
        ));
        let path = format!("{REPORTS}/{number}/ban-owner");
        let reply = scene.ask(Method::POST, &path, Some(form.clone())).await;
        reply.assert_problem(status, slug);
    }
    // An admin may.
    let path = format!("{REPORTS}/2/ban-owner");
    let reply = scene
        .hosted
        .ask(&scene.hosted.root, Method::POST, &path, Some(form.clone()))
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    for (path, status) in [
        (format!("{REPORTS}/x/ban-owner"), 404),
        (format!("{REPORTS}/9/ban-owner"), 404),
    ] {
        let reply = scene.ask(Method::POST, &path, Some(form.clone())).await;
        assert_eq!(reply.status, status);
    }
    scene.hosted.tamper(
        "INSERT INTO report_cases (id, site_id, owner_id, address, opened_at, last_at)
         VALUES (9, 109, NULL, 'nobody.example.org', 0, 0)",
    );
    let path = format!("{REPORTS}/9/ban-owner");
    let reply = scene.ask(Method::POST, &path, Some(form)).await;
    assert!(
        reply.problem(409, "conflict")["detail"]
            .as_str()
            .unwrap()
            .contains("no account")
    );
}

#[tokio::test]
async fn the_blocklist_is_a_resource() {
    let scene = scene().await;
    let entry = "path:*/wp-login.html";
    let path = format!("{LIST}/path:*%2Fwp-login.html");
    let missing = scene.ask(Method::GET, &path, None).await;
    missing.assert_problem(404, "not-found");
    let form = json!({"reason": "a kit", "site": null});
    let trial = scene
        .ask(
            Method::PUT,
            &format!("{path}?dry_run=true"),
            Some(form.clone()),
        )
        .await;
    assert_eq!(
        (trial.status.as_u16(), &trial.json()["dry_run"]),
        (200, &json!(true))
    );
    assert_eq!(scene.entries().await, Vec::<String>::new());
    let made = scene
        .ask(
            Method::PUT,
            &format!("{path}?managed=true"),
            Some(form.clone()),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.text());
    let read = scene.ask(Method::GET, &path, None).await;
    let document = read.json();
    assert_eq!(
        (&document["entry"], &document["kind"]),
        (&json!(entry), &json!("path"))
    );
    assert_eq!(document["meta"]["managed"], true);
    assert_eq!(read.header("etag"), document["meta"]["etag"].as_str());
    // What was read can be sent back.
    let same = scene
        .ask(
            Method::PUT,
            &path,
            Some(json!({"reason": "a kit", "site": null, "meta": document["meta"]})),
        )
        .await;
    assert_eq!(
        (same.status.as_u16(), &same.json()["result"]),
        (200, &json!("unchanged"))
    );
    let mut headers = scene.mia.write_headers();
    headers.push(("if-none-match".to_owned(), "*".to_owned()));
    let app = &scene.hosted.app;
    let again = app.call(Method::PUT, &path, &headers, Some(&form)).await;
    again.assert_problem(412, "precondition-failed");
    let page = scene.read(&format!("{LIST}?kind=path&limit=1")).await;
    assert_eq!(page["entries"], json!([document]));
    assert_eq!(
        page["counts"][1],
        json!({"kind": "path", "count": 1, "most": 100})
    );

    for (path, method, status, slug) in [
        (format!("{LIST}?kind=md5"), Method::GET, 400, "bad-request"),
        (format!("{LIST}/regex:.*"), Method::PUT, 400, "bad-request"),
        (format!("{LIST}/path:*"), Method::PUT, 400, "bad-request"),
        (format!("{LIST}/sites/x"), Method::DELETE, 404, "not-found"),
        (
            format!("{LIST}/text:nothing-there"),
            Method::DELETE,
            404,
            "not-found",
        ),
    ] {
        let body = (method == Method::PUT).then(|| form.clone());
        scene
            .ask(method, &path, body)
            .await
            .assert_problem(status, slug);
    }
    let long = json!({"reason": "a".repeat(1_001), "site": null});
    let refused = scene.ask(Method::PUT, &path, Some(long)).await;
    refused.assert_problem(422, "validation-failed");
    for reply in [scene.hosted.get(LIST).await, scene.hosted.get(&path).await] {
        reply.assert_problem(403, "forbidden");
    }
    // Only so many of each kind.
    for number in 0..50 {
        let made = scene.put_entry(&format!("text:number-{number}")).await;
        assert_eq!(made.status, 201, "{}", made.text());
    }
    let full = scene.put_entry("text:one-too-many").await;
    full.assert_problem(409, "limit-reached");
    let gone = scene.ask(Method::DELETE, &path, None).await;
    assert_eq!(
        (gone.status.as_u16(), &gone.json()["result"]),
        (200, &json!("deleted"))
    );
}

/// SF102: the owner says something against the block, once, and the moderators read it as it was written.
#[tokio::test]
async fn the_owner_of_a_blocked_site_sends_an_appeal() {
    let scene = scene().await;
    let hosted = &scene.hosted;
    let appeal = format!("{GARDEN}/appeal");
    let text = "It is <b>my</b> own page.\nPlease look again.";
    let form = json!({"text": text});
    let early = hosted.post(&appeal, Some(form.clone())).await;
    let problem = early.problem(409, "conflict");
    assert_eq!(problem["detail"], "no moderator has blocked the site");
    scene.take_down(&json!({"note": "a bank"})).await;
    let block = format!("{BLOCKS}/1");
    let before = scene.read(&block).await;
    assert_eq!(before["meta"].get("appeal"), None);
    assert_eq!(
        scene.read(&format!("{BLOCKS}?appealed=true")).await["sites"],
        json!([])
    );

    for wrong in [
        json!({"text": " "}),
        json!({"text": "a".repeat(1_001)}),
        json!({"text": "a\u{202e}b"}),
        json!({}),
    ] {
        let reply = hosted.post(&appeal, Some(wrong)).await;
        assert!(
            [400, 422].contains(&reply.status.as_u16()),
            "{}",
            reply.text()
        );
    }
    // Nobody else can: neither another person nor a moderator who has no such site.
    for who in [&hosted.bob, &scene.mia] {
        let reply = hosted
            .ask(who, Method::POST, &appeal, Some(form.clone()))
            .await;
        reply.assert_problem(404, "not-found");
    }
    let trial = hosted
        .post(&format!("{appeal}?dry_run=true"), Some(form.clone()))
        .await;
    assert_eq!(
        (trial.status.as_u16(), &trial.json()["dry_run"]),
        (200, &json!(true))
    );
    assert_eq!(
        hosted.get(GARDEN).await.json()["meta"].get("appealed_at"),
        None
    );
    assert_eq!(hosted.actors("site.block_appealed").len(), 0);

    let sent = hosted.post(&appeal, Some(form.clone())).await;
    assert_eq!(sent.status, 200, "{}", sent.text());
    let site = hosted.get(GARDEN).await;
    assert!(site.json()["meta"]["appealed_at"].is_string());
    assert_eq!(sent.header("etag"), site.header("etag"));
    let again = hosted.post(&appeal, Some(form.clone())).await;
    again.assert_problem(409, "conflict");

    // It is in the block, in its case, and in the list of those that wait for an answer.
    let after = scene.read(&block).await;
    assert_eq!(after["meta"]["appeal"]["text"], text);
    assert_ne!(after["meta"]["etag"], before["meta"]["etag"]);
    assert_eq!(
        scene.read(&format!("{REPORTS}/1")).await["appeal"]["text"],
        text
    );
    let list = scene.read(&format!("{BLOCKS}?appealed=true")).await;
    assert_eq!(
        list["sites"][0]["appealed_at"],
        after["meta"]["appeal"]["sent_at"]
    );
    assert_eq!(
        scene.read(&format!("{BLOCKS}?appealed=false")).await["sites"],
        json!([])
    );
    // Whoever decided without having read it is told.
    let mut headers = scene.mia.write_headers();
    headers.push((
        "if-match".to_owned(),
        before["meta"]["etag"].as_str().unwrap().to_owned(),
    ));
    let stale = hosted
        .app
        .call(Method::DELETE, &block, &headers, None)
        .await;
    stale.assert_problem(412, "precondition-failed");
    // Neither the log nor the audit log has a word of it, and the owner has it in the copy of the data.
    assert_eq!(hosted.logged("look again"), 0);
    let actors = hosted.actors("site.block_appealed");
    assert_eq!(actors.len(), 1);
    assert!(actors[0].starts_with(&format!("user:{}/", hosted.alice.session.user.id)));
    let copy = hosted.post("/api/v1/account/export", None).await;
    assert!(copy.text().contains("look again"));

    // What a moderator changes leaves it there; it ends with the block, and a new block allows a new one.
    let form_of_block = json!({"note": "a bank", "message": "It stays.", "appeal_note": "looked again", "block_content": true});
    let changed = scene.ask(Method::PUT, &block, Some(form_of_block)).await;
    assert_eq!(changed.json()["resource"]["meta"]["appeal"]["text"], text);
    assert!(!hosted.get(GARDEN).await.text().contains("looked again"));
    let ended = scene.ask(Method::DELETE, &block, None).await;
    assert_eq!(ended.status, 200, "{}", ended.text());
    let put = json!({"note": "again", "message": "", "appeal_note": "", "block_content": false});
    assert_eq!(scene.ask(Method::PUT, &block, Some(put)).await.status, 201);
    assert_eq!(scene.read(&block).await["meta"].get("appeal"), None);
    assert_eq!(hosted.post(&appeal, Some(form)).await.status, 200);
}

/// SF104: an admin sets how many entries there can be. Fewer than there are takes none away.
#[tokio::test]
async fn an_admin_sets_how_long_the_list_can_get() {
    let scene = scene().await;
    let root = &scene.hosted.root;
    let settings = "/api/v1/settings/blocklist";
    let set = async |hashes: u32, texts: u32| {
        let form = json!({"hashes": hashes, "paths": 100, "texts": texts});
        let reply = scene
            .hosted
            .ask(root, Method::PUT, settings, Some(form))
            .await;
        assert!(reply.status.is_success(), "{}", reply.text());
    };
    set(1, 2).await;
    for text in ["text:number-1", "text:number-2"] {
        assert_eq!(scene.put_entry(text).await.status, 201);
    }
    let full = scene.put_entry("text:number-3").await;
    assert!(
        full.problem(409, "limit-reached")["detail"]
            .as_str()
            .unwrap()
            .contains("can have 2 entries")
    );
    set(1, 1).await;
    assert_eq!(scene.entries().await.len(), 2);
    assert_eq!(scene.put_entry("text:number-3").await.status, 409);
    let counts = scene.read(LIST).await["counts"].clone();
    assert_eq!(counts[2], json!({"kind": "text", "count": 2, "most": 1}));
    blocked(&scene.try_to_publish(MEADOW, "a.js", b"number-2").await);
    // One that is there can still be changed.
    assert_eq!(scene.put_entry("text:number-1").await.status, 200);
    set(1, 3).await;
    assert_eq!(scene.put_entry("text:number-3").await.status, 201);
    // Moderators use the list, and an admin decides how long it is.
    let reply = scene.ask(Method::GET, settings, None).await;
    reply.assert_problem(403, "forbidden");
}

/// The store keeper comes once an hour here, unless somebody wakes it.
#[tokio::test]
async fn a_block_wakes_the_store_keeper_and_a_dry_run_does_not() {
    let scene = scene().await;
    let hosted = &scene.hosted;
    hosted.publish(MEADOW, b"meadow").await;
    let meadow = hosted.number("SELECT id FROM sites WHERE name = 'meadow'");
    let keeper = stuffcloud_app::site_work::spawn_store_keeper(
        hosted.app.state.clone(),
        Duration::from_hours(1),
    )
    .unwrap();
    eventually(|| hosted.store.calls().contains(&"sweep")).await;
    scene.report(1, Reason::Phishing, "").await;
    let listed = || hosted.number("SELECT count(*) FROM resources WHERE kind = 'blocklist-entry'");
    let handle = format!("{REPORTS}/1/handle");
    let block = format!("{BLOCKS}/{meadow}");
    let said = json!({"note": "a", "message": "", "appeal_note": "", "block_content": true});
    for (count, method, path, form) in [
        (1, Method::POST, handle, json!({"take_down": true})),
        (2, Method::PUT, block, said),
    ] {
        let trial = format!("{path}?dry_run=true");
        let _before = hosted.store.calls();
        let reply = scene.ask(method.clone(), &trial, Some(form.clone())).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(hosted.store.calls(), Vec::<&str>::new(), "{path}");
        let reply = scene.ask(method, &path, Some(form)).await;
        assert!(reply.status.is_success(), "{}", reply.text());
        eventually(|| listed() == count).await;
    }
    keeper.abort();
}

#[tokio::test]
async fn the_log_says_what_the_blocklist_does_not_do() {
    let scene = scene().await;
    let hosted = &scene.hosted;
    let form = json!({"hashes": 1, "paths": 100, "texts": 50});
    let reply = hosted
        .ask(
            &hosted.root,
            Method::PUT,
            "/api/v1/settings/blocklist",
            Some(form),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.text());
    let full = "the blocklist is full";
    let unreadable = "entries of the blocklist cannot be read";

    // The only file of the garden has the only place.
    scene.take_down(&json!({})).await;
    let other = "/api/v1/sites/example.org/other";
    let fine = scene.try_to_publish(other, "index.html", b"other").await;
    assert_eq!(fine.status, 200, "{}", fine.text());
    assert_eq!(scene.entries().await, [HELLO]);
    assert_eq!((hosted.logged(full), hosted.logged(unreadable)), (0, 0));
    // The next site finds none.
    let id = hosted.number("SELECT id FROM sites WHERE name = 'other'");
    let said = json!({"note": "a", "message": "", "appeal_note": "", "block_content": true});
    let reply = scene
        .ask(Method::PUT, &format!("{BLOCKS}/{id}"), Some(said))
        .await;
    assert_eq!(reply.status, 201, "{}", reply.text());
    let fine = scene.try_to_publish(MEADOW, "index.html", b"meadow").await;
    assert_eq!(fine.status, 200, "{}", fine.text());
    assert_eq!((hosted.logged(full), hosted.logged(unreadable)), (1, 0));
    // An entry that somebody wrote past the app blocks nothing, and that is no secret.
    hosted.tamper("UPDATE resources SET key = 'other:x' WHERE kind = 'blocklist-entry'");
    let fine = scene.try_to_publish(MEADOW, "index.html", b"hello").await;
    assert_eq!(fine.status, 200, "{}", fine.text());
    assert!(hosted.logged(unreadable) > 0);
}
