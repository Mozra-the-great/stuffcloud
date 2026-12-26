//! Texts as sites through the API (H-07, #51, ADR 0067): the whole way of a text to the disk and back, what stops it, what is left when
//! something breaks in the middle, and the pages that are written again after an update.

use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::hosting::{Patience, UploadLimits};
use stuffcloud_app::text_answers::AnswerLimits;
use stuffcloud_core::text_settings::MOST_FILES;
use stuffcloud_core::throttle::Pace;
use stuffcloud_core::zone::Zone;
use stuffcloud_storage::StorageError;

use crate::common::{Browser, EPOCH, Policy, Reply, TestApp, bearer};
use crate::crafted::{Entry, site};
use crate::edit_links::linked;
use crate::hosted::{
    DAY, Fault, GARDEN, Gate, HOUR, Hosted, MEADOW, Piece, Script, When, eventually, killed,
    open_zone, put_zone, runtime, send,
};

pub(crate) fn path(site: &str) -> String {
    format!("{site}/text")
}

/// A text with one Markdown file.
pub(crate) fn notes(content: &str) -> Value {
    json!({
        "title": "Notes",
        "files": [{"name": "notes.md", "language": null, "content": content}],
        "pictures": false,
        "once": false,
    })
}

fn sent(who: &Browser, path: &str, body: impl Into<Body>) -> Request<Body> {
    let mut request = Request::put(path).header("content-type", "application/json");
    for (name, value) in who.write_headers() {
        if name != "content-type" {
            request = request.header(name, value);
        }
    }
    request.body(body.into()).unwrap()
}

impl Hosted {
    pub(crate) async fn put_text(&self, site: &str, text: &Value) -> Reply {
        self.ask(&self.alice, Method::PUT, &path(site), Some(text.clone()))
            .await
    }

    /// [`Hosted::put_text`] with a condition.
    pub(crate) async fn put_text_if(
        &self,
        site: &str,
        (name, value): (&str, &str),
        text: &Value,
    ) -> Reply {
        let mut headers = self.alice.write_headers();
        headers.push((name.to_owned(), value.to_owned()));
        self.app
            .call(Method::PUT, &path(site), &headers, Some(text))
            .await
    }

    /// Creates the site and gives it a text.
    pub(crate) async fn text(&self, site: &str, content: &str) {
        self.create(site).await;
        let reply = self.put_text(site, &notes(content)).await;
        assert_eq!(reply.status, 201, "{}", reply.text());
    }

    /// The content of the first file, as the API has it.
    pub(crate) async fn first_file(&self, site: &str) -> Value {
        let reply = self.get(&path(site)).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        reply.json()["files"][0]["content"].clone()
    }

    pub(crate) async fn meta(&self, site: &str) -> Value {
        self.get(site).await.json()["meta"].clone()
    }

    pub(crate) fn on_disk(&self, path: &str) -> String {
        std::fs::read_to_string(self.app.sites_dir().join("example.org").join(path)).unwrap()
    }

    fn put_on_disk(&self, path: &str, content: &str) {
        std::fs::write(self.app.sites_dir().join("example.org").join(path), content).unwrap();
    }

    /// The page of the garden is one that another renderer wrote.
    fn make_old(&self) {
        self.put_on_disk("garden/index.html", "an old page");
        self.tamper("UPDATE site_texts SET renderer = 0");
    }
}

#[tokio::test]
async fn a_text_is_stored_read_and_replaced() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    hosted
        .get(&path(GARDEN))
        .await
        .assert_problem(404, "not-found");
    let text = json!({
        "title": " Tomatoes ",
        "files": [
            {"name": "notes.md", "content": "# In May\r\n\u{e4}"},
            {"name": "main.rs", "language": "text", "content": "fn main() {}"},
        ],
        "pictures": false,
        "once": false,
    });

    let tried = hosted.put_text(GARDEN, &text).await;
    assert_eq!(tried.status, 201, "{}", tried.text());
    let (answer, etag) = (tried.json(), tried.header("etag").unwrap().to_owned());
    assert_eq!(
        (&answer["result"], &answer["dry_run"]),
        (&json!("created"), &json!(false))
    );
    let meta = &answer["resource"]["meta"];
    assert_eq!(meta["state"], "published");
    assert_eq!(meta["text"]["title"], "Tomatoes");
    assert_eq!(meta["text"]["files"], 2);
    assert_eq!(meta["text"]["etag"], etag);
    assert_ne!(meta["etag"], etag, "the site has one of its own");
    assert_eq!(
        hosted.served(),
        [
            "example.org/garden/index.html",
            "example.org/garden/raw/main.rs.txt",
            "example.org/garden/raw/notes.md.txt"
        ]
    );
    assert_eq!(hosted.routes(), ["example.org/garden.internal-text"]);
    assert_eq!(
        hosted.on_disk("garden/raw/notes.md.txt"),
        "# In May\r\n\u{e4}"
    );
    assert!(hosted.on_disk("garden/index.html").contains("In May</h"));

    let read = hosted.get(&path(GARDEN)).await;
    assert_eq!(read.header("etag"), Some(etag.as_str()));
    let document = read.json();
    assert_eq!(
        document,
        json!({
            "title": "Tomatoes",
            "files": [
                {"name": "notes.md", "language": null, "content": "# In May\r\n\u{e4}"},
                {"name": "main.rs", "language": "text", "content": "fn main() {}"},
            ],
            "pictures": false, "once": false,
            "meta": {
                "address": "garden.example.org",
                "raw": ["raw/notes.md.txt", "raw/main.rs.txt"],
                "etag": etag,
                "pictures_shown": false,
            },
        })
    );

    // What was read can be sent back.
    let calls = hosted.store.calls().len();
    let again = hosted
        .put_text_if(GARDEN, ("if-match", &etag), &document)
        .await;
    assert_eq!(
        (again.status.as_u16(), again.header("etag")),
        (200, Some(etag.as_str()))
    );
    assert_eq!(again.json()["result"], "unchanged");
    assert!(calls > 0 && hosted.store.calls().is_empty());

    let changed = hosted.put_text(GARDEN, &notes("two")).await;
    assert_eq!(
        (changed.status.as_u16(), &changed.json()["result"]),
        (200, &json!("updated"))
    );
    assert_ne!(changed.header("etag"), Some(etag.as_str()));
    assert_eq!(hosted.first_file(GARDEN).await, "two");
    assert_eq!(
        hosted.served(),
        [
            "example.org/garden/index.html",
            "example.org/garden/raw/notes.md.txt"
        ]
    );
    // One row for each, and it says who.
    let actors = hosted.actors("site.published");
    assert_eq!(actors.len(), 2);
    assert!(actors.iter().all(|actor| actor.ends_with("/session")));
    // What somebody wrote is not in the log.
    assert!(!hosted.log.text().contains("Tomatoes"));
}

#[tokio::test]
async fn a_dry_run_leaves_nothing() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let before = hosted.meta(GARDEN).await;
    let _calls = hosted.store.calls();
    let tried = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            &format!("{}?dry_run=true&lifetime=1h", path(GARDEN)),
            Some(notes("one")),
        )
        .await;
    assert_eq!(tried.status, 200, "{}", tried.text());
    let answer = tried.json();
    assert_eq!(
        (&answer["result"], &answer["dry_run"]),
        (&json!("created"), &json!(true))
    );
    assert_eq!(answer["resource"]["meta"]["text"]["title"], "Notes");
    let diff = answer["diff"].to_string();
    assert!(diff.contains("/meta/text"), "{diff}");
    assert_eq!(hosted.store.calls(), Vec::<&str>::new());
    assert_eq!(hosted.meta(GARDEN).await, before);
}

#[tokio::test]
async fn a_text_has_an_end_as_other_sites() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let put = |query: &'static str, text: Value| {
        let path = format!("{}?{query}", path(GARDEN));
        let hosted = &hosted;
        async move {
            hosted
                .ask(&hosted.alice, Method::PUT, &path, Some(text))
                .await
        }
    };
    put("lifetime=2d", notes("one"))
        .await
        .assert_problem(400, "bad-request");
    put("lifetime=2000-01-01T00:00:00Z", notes("one"))
        .await
        .assert_problem(422, "validation-failed");
    assert_eq!(hosted.unserved(), [""; 0]);
    let end = |reply: &Reply| reply.json()["resource"]["meta"]["expires_at"].clone();
    let hour = stuffcloud_app::resource::rfc3339(EPOCH + HOUR).unwrap();
    assert_eq!(end(&put("lifetime=1h", notes("one")).await), hour);
    assert_eq!(end(&put("", notes("two")).await), hour);
    assert_eq!(
        end(&put("lifetime=permanent", notes("two")).await),
        Value::Null
    );
}

#[tokio::test]
async fn what_is_no_text_is_refused_and_leaves_nothing() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let garden = path(GARDEN);
    let send = |body: String| hosted.app.send(sent(&hosted.alice, &garden, body));
    send("{".to_owned())
        .await
        .assert_problem(400, "malformed-body");
    for (text, pointer) in [
        (
            json!({"pictures": false, "once": false, "title": "x"}),
            "/files",
        ),
        (
            json!({"pictures": false, "once": false, "title": "x", "files": []}),
            "/files",
        ),
        (
            json!({"once": false, "title": "x", "files": [{"name": "x", "content": ""}]}),
            "/pictures",
        ),
        // Whoever does not know it must not make a text for everybody of one that can be read once.
        (
            json!({"pictures": false, "title": "x", "files": [{"name": "x", "content": ""}]}),
            "/once",
        ),
        (
            json!({"pictures": "yes", "once": false, "title": "x", "files": [{"name": "x", "content": ""}]}),
            "/pictures",
        ),
        (
            json!({"pictures": false, "once": false, "title": "x", "files": [{"name": "../x", "content": ""}]}),
            "/files/0/name",
        ),
        (
            json!({"pictures": false, "once": false, "title": "x", "files": [{"name": "x", "content": "", "language": "klingon"}]}),
            "/files/0/language",
        ),
        (
            json!({"pictures": false, "once": false, "title": "x".repeat(201), "files": [{"name": "x", "content": ""}]}),
            "/title",
        ),
        (
            json!({"pictures": false, "once": false, "title": "x", "files": [{"name": "x", "content": "x".repeat(1_000_001)}]}),
            "/files/0/content",
        ),
    ] {
        let reply = hosted.put_text(GARDEN, &text).await;
        assert_eq!(reply.status, 422, "{pointer}: {}", reply.text());
        assert_eq!(reply.json()["errors"][0]["pointer"], pointer);
    }
    // Never more errors than an answer has room for.
    let files = vec![json!({"name": "", "content": ""}); 50];
    let reply = hosted
        .put_text(
            GARDEN,
            &json!({"pictures": false, "once": false, "title": "", "files": files}),
        )
        .await;
    assert!(reply.json()["errors"].as_array().unwrap().len() <= 50);

    let mut request = sent(&hosted.alice, &garden, "{}");
    let _json = request
        .headers_mut()
        .insert("content-type", "text/plain".parse().unwrap());
    hosted
        .app
        .send(request)
        .await
        .assert_problem(415, "unsupported-media-type");
    let most = 6_000_000 + 256 * 1024;
    let text = notes("one").to_string();
    let padded = |length: usize| format!("{text}{}", " ".repeat(length - text.len()));
    send(padded(most + 1))
        .await
        .assert_problem(413, "payload-too-large");

    for condition in [("if-match", "*"), ("if-match", "\"x\"")] {
        hosted
            .put_text_if(GARDEN, condition, &notes("one"))
            .await
            .assert_problem(412, "precondition-failed");
    }
    assert_eq!(hosted.unserved(), [""; 0]);
    assert_eq!(hosted.meta(GARDEN).await["version"], Value::Null);
    assert_eq!(send(padded(most)).await.status, 201);
    hosted
        .put_text_if(GARDEN, ("if-none-match", "*"), &notes("two"))
        .await
        .assert_problem(412, "precondition-failed");
    assert_eq!(hosted.first_file(GARDEN).await, "one");
}

/// Some clients write every character that is not ASCII as an escape, which takes three times the room.
#[tokio::test]
async fn the_largest_text_arrives_however_it_is_escaped() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let half = "\\u00e4".repeat(500_000);
    let body = format!(
        r#"{{"pictures": false, "once": false, "title": "", "files": [{{"name": "a", "content": "{half}"}}, {{"name": "b", "content": "{half}"}}]}}"#
    );
    let reply = hosted
        .app
        .send(sent(&hosted.alice, &path(GARDEN), body))
        .await;
    assert_eq!(reply.status, 201, "{}", reply.text());
    assert_eq!(hosted.on_disk("garden/raw/b.txt").len(), 1_000_000);
    assert_eq!(hosted.first_file(GARDEN).await, "\u{e4}".repeat(500_000));
}

#[tokio::test]
async fn only_the_owner_reads_and_writes_a_text() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let garden = path(GARDEN);
    for who in [&hosted.bob, &hosted.root] {
        for (method, body) in [(Method::GET, None), (Method::PUT, Some(notes("two")))] {
            hosted
                .ask(who, method, &garden, body)
                .await
                .assert_problem(404, "not-found");
        }
    }
    let alice = hosted.alice.session.user.id;
    let reader = [bearer(&hosted.app.token_for(
        alice,
        "reader",
        &["sites:read"],
        None,
    ))];
    let read = hosted.app.call(Method::GET, &garden, &reader, None).await;
    assert_eq!(read.status, 200);
    hosted
        .app
        .call(Method::PUT, &garden, &reader, Some(&notes("two")))
        .await
        .assert_problem(403, "forbidden");
    // The zone takes nobody any more. What is there stays readable.
    let closed = Zone {
        enabled: false,
        ..open_zone()
    };
    put_zone(&hosted.app, "example.org", &closed);
    hosted
        .put_text(GARDEN, &notes("two"))
        .await
        .assert_problem(403, "forbidden");
    assert_eq!(hosted.first_file(GARDEN).await, "one");
    // There is no site without an account that made it.
    hosted
        .put_text(MEADOW, &notes("one"))
        .await
        .assert_problem(404, "not-found");
}

#[tokio::test]
async fn without_hosting_there_are_no_texts() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", stuffcloud_core::session::Role::User);
    for (method, headers, body) in [
        (Method::GET, alice.read_headers(), None),
        (Method::PUT, alice.write_headers(), Some(notes("one"))),
    ] {
        app.call(method, &path(GARDEN), &headers, body.as_ref())
            .await
            .assert_problem(409, "hosting-not-configured");
    }
}

#[tokio::test]
async fn a_site_is_a_text_or_has_files() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"files").await;
    let refused = hosted.put_text(GARDEN, &notes("one")).await;
    refused.assert_problem(409, "conflict");
    hosted
        .get(&path(GARDEN))
        .await
        .assert_problem(404, "not-found");
    assert_eq!(hosted.on_disk("garden/index.html"), "files");

    hosted.text(MEADOW, "one").await;
    let versions = format!("{MEADOW}/versions");
    hosted
        .post(&versions, None)
        .await
        .assert_problem(409, "conflict");

    // Nor does anybody get a file into a text while it is stored.
    let gate = hosted.store.hold("put", When::After);
    let running = send(
        &hosted,
        sent(&hosted.alice, &path(MEADOW), notes("two").to_string()),
    );
    gate.arrived().await;
    let id = hosted.meta(MEADOW).await["version"]["id"].clone();
    let version = format!("{versions}/{}", id.as_str().unwrap());
    hosted
        .upload(&version, "evil.html", b"x")
        .await
        .assert_problem(409, "conflict");
    hosted
        .ask(
            &hosted.alice,
            Method::DELETE,
            &format!("{version}/files/raw/notes.md.txt"),
            None,
        )
        .await
        .assert_problem(409, "conflict");
    hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await
        .assert_problem(409, "conflict");
    gate.open();
    assert_eq!(running.await.unwrap().status(), 200);
    assert_eq!(hosted.first_file(MEADOW).await, "two");
}

#[tokio::test]
async fn the_limits_of_the_account_hold_for_texts() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let limits = |column: &str, most: i64| {
        hosted.tamper(&format!(
            "DELETE FROM account_limits;
             INSERT INTO account_limits (user_id, {column}, updated_at) SELECT id, {most}, 1 FROM users WHERE login = 'alice'"
        ));
    };
    let long = "x ".repeat(400_000);
    for (column, most, text) in [
        // The page and the raw file are two.
        ("site_files", 1, notes("one")),
        ("site_megabytes", 1, notes(&long)),
        ("storage_megabytes", 1, notes(&long)),
        ("storage_megabytes", 0, notes("one")),
    ] {
        limits(column, most);
        for query in ["?dry_run=true", ""] {
            let path = format!("{}{query}", path(GARDEN));
            let reply = hosted
                .ask(&hosted.alice, Method::PUT, &path, Some(text.clone()))
                .await;
            reply.assert_problem(409, "limit-reached");
        }
    }
    assert_eq!(hosted.meta(GARDEN).await["version"], Value::Null);
    limits("site_files", 2);
    assert_eq!(hosted.put_text(GARDEN, &notes("one")).await.status, 201);

    // The disk itself.
    hosted.store.free_space(1000, None);
    let _calls = hosted.store.calls();
    let reply = hosted.put_text(GARDEN, &notes("two")).await;
    assert_eq!(reply.status, 503, "{}", reply.text());
    assert!(!hosted.store.calls().contains(&"create"));
    assert_eq!(hosted.meta(GARDEN).await["version"], Value::Null);
    assert_eq!(hosted.first_file(GARDEN).await, "one");
}

#[tokio::test]
async fn a_text_that_is_offline_stays_offline() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let id = hosted.number("SELECT id FROM sites");
    let down = hosted
        .ask(
            &hosted.root,
            Method::POST,
            &format!("/api/v1/admin/sites/{id}/take-down"),
            None,
        )
        .await;
    assert_eq!(down.status, 200, "{}", down.text());
    let reply = hosted.put_text(GARDEN, &notes("two")).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.json()["resource"]["meta"]["state"], "unpublished");
    assert_eq!(hosted.routes(), [""; 0]);
    assert_eq!(hosted.first_file(GARDEN).await, "two");
}

#[tokio::test]
async fn a_store_that_fails_leaves_the_text_before() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    for operation in ["create", "put"] {
        for when in [When::Before, When::After] {
            hosted.store.fail(operation, Fault::Broken(when));
            let reply = hosted.put_text(GARDEN, &notes("two")).await;
            reply.assert_problem(503, "storage-unavailable");
            assert!(!reply.text().contains("secret"));
            assert_eq!(hosted.meta(GARDEN).await["version"], Value::Null);
            assert_eq!(hosted.first_file(GARDEN).await, "one");
            hosted.keep_store().await;
            assert_eq!(hosted.unserved(), [""; 0], "{operation} {when:?}");
        }
    }
    assert!(hosted.logged("storing a text") > 0);
    // A publish that has begun is finished by the server.
    for (when, content) in [(When::Before, "two"), (When::After, "three")] {
        hosted.store.fail("publish", Fault::Broken(when));
        let reply = hosted.put_text(GARDEN, &notes(content)).await;
        reply.assert_problem(503, "storage-unavailable");
        assert_eq!(hosted.meta(GARDEN).await["version"]["state"], "publishing");
        hosted.keep_store().await;
        assert_eq!(hosted.first_file(GARDEN).await, content);
        assert_eq!(hosted.meta(GARDEN).await["version"], Value::Null);
    }
    // One that the store refuses is not left as a version that nobody can use.
    let refused = || StorageError::Limit(stuffcloud_storage::LimitKind::Files);
    hosted.store.fail("publish", Fault::Instead(refused));
    hosted
        .put_text(GARDEN, &notes("four"))
        .await
        .assert_problem(409, "limit-reached");
    assert_eq!(hosted.meta(GARDEN).await["version"], Value::Null);
    assert_eq!(hosted.put_text(GARDEN, &notes("four")).await.status, 200);
}

#[test]
fn a_crash_leaves_the_old_text_or_the_new_one() {
    for (operation, content) in [("create", "one"), ("put", "one"), ("publish", "two")] {
        for when in [When::Before, When::After] {
            let hosted = killed(async {
                let hosted = Hosted::new().await;
                hosted.text(GARDEN, "one").await;
                let gate = hosted.store.hold(operation, when);
                let _running = send(
                    &hosted,
                    sent(&hosted.alice, &path(GARDEN), notes("two").to_string()),
                );
                gate.arrived().await;
                hosted
            });
            runtime().block_on(async {
                let hosted = hosted.restarted().await;
                hosted.keep_store().await;
                assert_eq!(
                    hosted.first_file(GARDEN).await,
                    content,
                    "{operation} {when:?}"
                );
                assert_eq!(hosted.meta(GARDEN).await["version"], Value::Null);
                assert_eq!(hosted.unserved(), [""; 0]);
                let next = hosted.put_text(GARDEN, &notes("three")).await;
                assert_eq!(next.status, 200, "{}", next.text());
            });
        }
    }
}

#[tokio::test]
async fn a_text_whose_site_is_deleted_meanwhile_is_gone() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let gate = hosted.store.hold("put", When::After);
    let running = send(
        &hosted,
        sent(&hosted.alice, &path(GARDEN), notes("two").to_string()),
    );
    gate.arrived().await;
    let deleted = hosted
        .ask(&hosted.alice, Method::DELETE, GARDEN, None)
        .await;
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    gate.open();
    assert_eq!(running.await.unwrap().status(), 404);
    hosted.keep_store().await;
    assert_eq!(hosted.served(), [""; 0]);
    assert_eq!(hosted.unserved(), [""; 0]);
}

/// The keeper comes once an hour here, unless it is woken.
#[tokio::test]
async fn the_files_of_a_failed_text_go_at_once() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let keeper = stuffcloud_app::site_work::spawn_store_keeper(
        hosted.app.state.clone(),
        Duration::from_hours(1),
    )
    .unwrap();
    eventually(|| hosted.store.calls().contains(&"sweep")).await;
    hosted.store.fail("put", Fault::Broken(When::After));
    hosted
        .put_text(GARDEN, &notes("one"))
        .await
        .assert_problem(503, "storage-unavailable");
    eventually(|| hosted.unserved().is_empty()).await;
    keeper.abort();
}

/// The draft is made after the pass that deletes what the site has left.
#[tokio::test]
async fn a_draft_that_comes_after_its_site_is_dropped() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let gate = hosted.store.hold("create", When::Before);
    let running = send(
        &hosted,
        sent(&hosted.alice, &path(GARDEN), notes("one").to_string()),
    );
    gate.arrived().await;
    let deleted = hosted
        .ask(&hosted.alice, Method::DELETE, GARDEN, None)
        .await;
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    hosted.keep_store().await;
    gate.open();
    assert_eq!(running.await.unwrap().status(), 404);
    assert_eq!(hosted.unserved(), [""; 0]);
}

/// Whoever waits has the page of nobody in memory, so the number of renderings is what counts.
#[tokio::test]
async fn few_texts_are_rendered_at_once() {
    let hosted = Hosted::new().await;
    let site = |index: usize| format!("/api/v1/sites/example.org/site{index}");
    let who = |index: usize| {
        if index < 2 {
            &hosted.alice
        } else {
            &hosted.bob
        }
    };
    for index in 0..4 {
        let body = json!({"visibility": "internal"});
        let made = hosted
            .ask(who(index), Method::PUT, &site(index), Some(body))
            .await;
        assert_eq!(made.status, 201);
    }
    let request = |index: usize| {
        let body = notes("one").to_string();
        send(&hosted, sent(who(index), &path(&site(index)), body))
    };
    let mut gates = Vec::new();
    let mut running = Vec::new();
    for index in 0..2 {
        let gate = hosted.store.hold("create", When::Before);
        running.push(request(index));
        gate.arrived().await;
        gates.push(gate);
    }
    let _calls = hosted.store.calls();
    running.extend([2, 3].map(request));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!hosted.store.calls().contains(&"create"));
    // And so few wait for one account.
    let refused = hosted.put_text(&site(0), &notes("one")).await;
    refused.assert_problem(429, "too-many-requests");
    assert!(
        refused.text().contains("2 requests with a text"),
        "{}",
        refused.text()
    );
    // The store keeper does not wait for them.
    let keeping = tokio::time::timeout(Duration::from_secs(20), hosted.keep_store());
    keeping.await.expect("the store keeper hangs");
    for gate in gates {
        gate.open();
    }
    for reply in running {
        assert_eq!(reply.await.unwrap().status(), 201);
    }
}

/// A client that sends nothing more has a place among the bodies, and none that others need for the store.
#[tokio::test]
async fn a_text_that_does_not_arrive_keeps_nobody_from_the_store() {
    let idle = Duration::from_millis(400);
    let hosted = Hosted::with_uploads(UploadLimits {
        idle,
        ..UploadLimits::default()
    })
    .await;
    hosted.create(GARDEN).await;
    let endless = || {
        let body = Script::body([Piece::Data(b"{"), Piece::Pause(Duration::from_mins(1))]);
        send(&hosted, sent(&hosted.alice, &path(GARDEN), body))
    };
    let running = [endless(), endless()];
    tokio::time::sleep(idle / 4).await;
    hosted
        .put_text(GARDEN, &notes("one"))
        .await
        .assert_problem(429, "too-many-requests");
    // All four places for calls are free.
    let hung = hosted.store.hang("page", 4);
    hosted.publish(MEADOW, b"one").await;
    let mut lists = Vec::new();
    for _ in 0..4 {
        let mut request = sent(&hosted.alice, &format!("{MEADOW}/files"), "");
        *request.method_mut() = Method::GET;
        lists.push(send(&hosted, request));
    }
    eventually(|| hung.count() == 4).await;
    drop(hung);
    for list in lists {
        assert_eq!(list.await.unwrap().status(), 200);
    }
    for reply in running {
        let reply = reply.await.unwrap();
        assert_eq!(reply.status(), 503);
        let body = axum::body::to_bytes(reply.into_body(), usize::MAX).await;
        let problem: Value = serde_json::from_slice(&body.unwrap()).unwrap();
        assert_eq!(problem["detail"], "nothing of the text arrived for a while");
    }
    assert_eq!(hosted.put_text(GARDEN, &notes("one")).await.status, 201);
    // One that is cut off is no text either.
    let broken = cut_body();
    let reply = hosted
        .app
        .send(sent(&hosted.alice, &path(GARDEN), broken))
        .await;
    reply.assert_problem(400, "bad-request");
}

/// Four accounts could keep everybody else from sending a text, a byte a second. The time on the way counts, whatever becomes of the body.
#[tokio::test]
async fn whoever_sends_slowly_has_to_pause() {
    let hosted = Hosted::with_text_body_reserve(Duration::from_millis(300)).await;
    hosted.create(GARDEN).await;
    // Quick ones have no limit here, also when there are many.
    for _ in 0..10 {
        let stored = hosted.put_text(GARDEN, &notes("one")).await;
        assert!(stored.status.is_success(), "{}", stored.text());
    }
    let slow = |piece| {
        let body = Script::body([
            Piece::Data(b"{"),
            Piece::Pause(Duration::from_millis(700)),
            piece,
        ]);
        hosted.app.send(sent(&hosted.alice, &path(GARDEN), body))
    };
    slow(Piece::Data(b"no JSON"))
        .await
        .assert_problem(400, "malformed-body");
    let refused = hosted.put_text(GARDEN, &notes("two")).await;
    refused.assert_problem(429, "too-many-requests");
    assert!(
        refused
            .text()
            .contains("this account sent texts too slowly"),
        "{}",
        refused.text()
    );
    assert!(refused.header("retry-after").is_some());
    // It can read its text, and somebody else can send one.
    assert_eq!(hosted.first_file(GARDEN).await, "one");
    let made = hosted
        .ask(
            &hosted.bob,
            Method::PUT,
            MEADOW,
            Some(json!({"visibility": "internal"})),
        )
        .await;
    assert_eq!(made.status, 201);
    let body = notes("one").to_string();
    let other = hosted.app.send(sent(&hosted.bob, &path(MEADOW), body));
    assert_eq!(other.await.status, 201);
}

/// The body of a connection that ends in the middle.
fn cut_body() -> Body {
    struct Cut;
    impl hyper::body::Body for Cut {
        type Data = axum::body::Bytes;
        type Error = std::io::Error;

        fn poll_frame(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
            std::task::Poll::Ready(Some(Err(std::io::Error::other("cut"))))
        }
    }
    Body::new(Cut)
}

fn reading(hosted: &Hosted, who: &Browser) -> tokio::task::JoinHandle<axum::response::Response> {
    let mut request = sent(who, &path(GARDEN), "");
    *request.method_mut() = Method::GET;
    send(hosted, request)
}

/// An answer that nobody takes is in memory, so there are only a few.
#[tokio::test]
async fn an_unread_answer_has_a_place_until_it_is_gone() {
    let hosted = Hosted::with_answers(AnswerLimits {
        wait: Duration::from_millis(200),
        ..AnswerLimits::default()
    })
    .await;
    hosted.text(GARDEN, &"\"x\" ".repeat(200_000)).await;
    let unread = reading(&hosted, &hosted.alice).await.unwrap();
    assert_eq!(unread.status(), 200);
    let second = hosted.get(&path(GARDEN)).await;
    second.assert_problem(429, "too-many-requests");
    assert!(
        second.text().contains("1 answers with a text"),
        "{}",
        second.text()
    );
    // Everything else goes on, also for this account.
    assert_eq!(hosted.put_text(GARDEN, &notes("two")).await.status, 200);
    // It is read as it was, and whoever waited for that is next.
    let next = reading(&hosted, &hosted.alice);
    let length: usize = unread.headers()["content-length"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let body = axum::body::to_bytes(unread.into_body(), usize::MAX).await;
    assert_eq!(body.unwrap().len(), length);
    let next = next.await.unwrap();
    assert_eq!(next.status(), 200);
    // One that is dropped gives its place back too.
    drop(next);
    assert_eq!(hosted.first_file(GARDEN).await, "two");
}

#[tokio::test]
async fn a_client_that_takes_nothing_is_cut_off() {
    let hosted = Hosted::with_answers(AnswerLimits {
        patience: Patience {
            stalled: Duration::from_millis(100),
            ..AnswerLimits::default().patience
        },
        ..AnswerLimits::default()
    })
    .await;
    hosted.text(GARDEN, &"x ".repeat(400_000)).await;
    let first = reading(&hosted, &hosted.alice).await.unwrap();
    // Its place is free after a while, and what is left of it does not end well.
    assert_eq!(hosted.first_file(GARDEN).await, "x ".repeat(400_000));
    let body = axum::body::to_bytes(first.into_body(), usize::MAX).await;
    assert!(body.is_err());
}

/// Whoever holds a place for long waits for the next one, and nobody else does.
#[tokio::test]
async fn one_account_does_not_hold_a_place_all_the_time() {
    let hosted = Hosted::with_answers(AnswerLimits {
        reserve: Duration::from_millis(300),
        ..AnswerLimits::default()
    })
    .await;
    hosted.text(GARDEN, &"x ".repeat(400_000)).await;
    let unread = reading(&hosted, &hosted.alice).await.unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    drop(unread);
    let mut refused = hosted.get(&path(GARDEN)).await;
    // The place is free a moment after the answer is gone.
    for _ in 0..100 {
        if refused.status == 429 {
            break;
        }
        refused = hosted.get(&path(GARDEN)).await;
    }
    refused.assert_problem(429, "too-many-requests");
    assert!(
        refused
            .text()
            .contains("this account took answers with a text too slowly"),
        "{}",
        refused.text()
    );
    assert!(refused.header("retry-after").is_some());
    let mut request = sent(&hosted.bob, &path(GARDEN), "");
    *request.method_mut() = Method::GET;
    assert_eq!(hosted.app.send(request).await.status, 404);
}

/// What the owner wrote is nobody else's business, and an entity tag tells whether a guess is right.
#[tokio::test]
async fn admins_see_that_a_site_is_a_text_and_not_which() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let etag = hosted.meta(GARDEN).await["text"]["etag"].clone();
    let id = hosted.number("SELECT id FROM sites");
    let site = format!("/api/v1/admin/sites/{id}");
    for (method, path) in [
        (Method::GET, "/api/v1/admin/sites".to_owned()),
        (Method::GET, site.clone()),
        (Method::POST, format!("{site}/take-down")),
        (Method::DELETE, format!("{site}?dry_run=true")),
        (Method::DELETE, site),
    ] {
        let reply = hosted.ask(&hosted.root, method.clone(), &path, None).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let text = reply.text();
        assert!(
            text.contains(r#"{"files":1,"once":false,"pictures_shown":false}"#),
            "{method} {path}: {text}"
        );
        assert!(!text.contains("Notes") && !text.contains("title"), "{text}");
        assert!(
            !text.contains(etag.as_str().unwrap().trim_matches('"')),
            "{text}"
        );
    }
}

#[tokio::test]
async fn an_answer_does_not_repeat_the_body() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let long = "x".repeat(3_000_000);
    for body in [
        json!({"pictures": false, "once": false, "title": "", "files": long}),
        json!({"pictures": false, "once": false, "title": "", "files": [{"name": long, "content": ""}]}),
        json!({"pictures": false, "once": false, "title": "", "files": [{"name": "a", "content": "", "language": long}]}),
        json!({"pictures": false, "once": false, "title": "", "files": [{"name": "a", "content": "", (long.clone()): 1}]}),
        json!({"pictures": false, "once": false, "title": "", "files": [], (long.clone()): 1}),
    ] {
        let reply = hosted.put_text(GARDEN, &body).await;
        assert_eq!(reply.status, 422);
        assert!(reply.text().len() < 2000, "{}", reply.text().len());
    }
    let reply = hosted
        .put_text(
            GARDEN,
            &json!({"pictures": false, "once": false, "title": "", "files": 1}),
        )
        .await;
    assert_eq!(
        reply.json()["errors"][0]["detail"],
        "invalid type: integer `1`, expected a sequence"
    );
    // Too many files are counted and not read.
    let mut files = vec![json!({"name": "a", "content": ""}); 201];
    files.push(json!("not even a file"));
    let reply = hosted
        .put_text(
            GARDEN,
            &json!({"pictures": false, "once": false, "title": "", "files": files}),
        )
        .await;
    assert_eq!(
        reply.json()["errors"][0]["detail"],
        "a text has at most 50 files"
    );
}

/// The database fails in the moment when a version should go.
#[tokio::test]
async fn a_version_that_was_left_behind_is_dropped_by_the_next_pass() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    hosted.tamper(
        "CREATE TRIGGER stays BEFORE DELETE ON site_drafts BEGIN SELECT RAISE(ABORT, 'no'); END",
    );
    hosted.store.fail("put", Fault::Broken(When::Before));
    hosted
        .put_text(GARDEN, &notes("two"))
        .await
        .assert_problem(503, "storage-unavailable");
    hosted.tamper("DROP TRIGGER stays");
    hosted
        .put_text(GARDEN, &notes("two"))
        .await
        .assert_problem(409, "conflict");
    // One that a task is at stays, and so does a version with files.
    hosted.create(MEADOW).await;
    let _version = hosted.version(MEADOW, b"one").await;
    hosted.create("/api/v1/sites/example.org/busy").await;
    let gate = hosted.store.hold("put", When::Before);
    let running = send(
        &hosted,
        sent(
            &hosted.alice,
            &path("/api/v1/sites/example.org/busy"),
            notes("one").to_string(),
        ),
    );
    gate.arrived().await;
    hosted.keep_store().await;
    assert_eq!(hosted.meta(GARDEN).await["version"], Value::Null);
    assert_eq!(hosted.meta(MEADOW).await["version"]["state"], "draft");
    gate.open();
    assert_eq!(running.await.unwrap().status(), 201);
    assert_eq!(hosted.put_text(GARDEN, &notes("two")).await.status, 200);
}

/// The list of old pages is read once, and each site again when it is its turn.
#[tokio::test]
async fn a_text_that_changes_while_others_are_written_again_did_not_fail() {
    let hosted = Hosted::new().await;
    let gone = "/api/v1/sites/example.org/gone";
    for site in [GARDEN, MEADOW, gone] {
        hosted.text(site, "one").await;
    }
    hosted.tamper("UPDATE site_texts SET renderer = 0");
    let gate = hosted.store.hold("create", When::Before);
    let ((), ()) = tokio::join!(hosted.keep_store(), async {
        gate.arrived().await;
        assert_eq!(hosted.put_text(MEADOW, &notes("two")).await.status, 200);
        let deleted = hosted.ask(&hosted.alice, Method::DELETE, gone, None).await;
        assert_eq!(deleted.status, 200, "{}", deleted.text());
        gate.open();
    });
    for (site, content) in [(GARDEN, "one"), (MEADOW, "two")] {
        assert_eq!(hosted.first_file(site).await, content);
        let text = &hosted.meta(site).await["text"];
        assert_eq!(text["rewrite_failed_at"], Value::Null, "{site}");
    }
    assert_eq!(hosted.logged("could not be written again"), 0);
}

/// A text that ends the process would do it at every start.
#[test]
fn a_page_that_stopped_the_process_is_not_tried_at_the_next_start() {
    let hosted = killed(async {
        let hosted = Hosted::new().await;
        hosted.text(GARDEN, "one").await;
        hosted.make_old();
        let gate = hosted.store.hold("get", When::Before);
        tokio::select! {
            () = hosted.keep_store() => panic!("it did not wait"),
            () = gate.arrived() => {}
        }
        hosted
    });
    runtime().block_on(async {
        let mut hosted = hosted.restarted().await;
        hosted.keep_store().await;
        assert_eq!(hosted.on_disk("garden/index.html"), "an old page");
        hosted.app.clock.advance(DAY);
        hosted.logins_again();
        hosted.keep_store().await;
        assert_ne!(hosted.on_disk("garden/index.html"), "an old page");
    });
}

/// An archive with one page for the garden.
pub(crate) fn archive(hosted: &Hosted, query: &str) -> Request<Body> {
    let zip = site([Entry::stored("a.txt", b"a")]);
    crate::site_archive::request(&hosted.alice, &format!("{GARDEN}/archive{query}"), &zip)
}

#[tokio::test]
async fn a_text_takes_no_archive() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let files = hosted.served();
    for query in ["?dry_run=true", ""] {
        let reply = hosted.app.send(archive(&hosted, query)).await;
        reply.assert_problem(409, "conflict");
        assert!(reply.text().contains("is a text"), "{}", reply.text());
    }
    assert_eq!((hosted.served(), hosted.unserved()), (files, vec![]));
    assert_eq!(hosted.put_text(GARDEN, &notes("two")).await.status, 200);
}

/// Whoever comes first gets the site, and the other one changes nothing.
#[tokio::test]
async fn a_text_and_an_archive_do_not_meet() {
    let dry = format!("{}?dry_run=true", path(GARDEN));
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let gate = hosted.store.hold("put", When::Before);
    let unpacking = send(&hosted, archive(&hosted, ""));
    gate.arrived().await;
    for target in [&dry, &path(GARDEN)] {
        hosted
            .ask(&hosted.alice, Method::PUT, target, Some(notes("one")))
            .await
            .assert_problem(409, "conflict");
    }
    // The pass for texts that were left behind does not take it for one.
    hosted.keep_store().await;
    gate.open();
    assert_eq!(unpacking.await.unwrap().status(), 201);
    let meta = hosted.meta(GARDEN).await;
    assert_eq!(meta["version"]["state"], "draft");
    assert_eq!(meta.get("text"), None);

    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let gate = hosted.store.hold("put", When::Before);
    let request = sent(&hosted.alice, &path(GARDEN), notes("one").to_string());
    let storing = send(&hosted, request);
    gate.arrived().await;
    for query in ["?dry_run=true", ""] {
        let reply = hosted.app.send(archive(&hosted, query)).await;
        reply.assert_problem(409, "conflict");
    }
    gate.open();
    assert_eq!(storing.await.unwrap().status(), 201);
    assert_eq!(hosted.first_file(GARDEN).await, "one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_text_and_an_archive_at_the_same_moment_are_one_of_them() {
    for _round in 0..20 {
        let hosted = Hosted::new().await;
        hosted.create(GARDEN).await;
        let request = sent(&hosted.alice, &path(GARDEN), notes("one").to_string());
        let text = send(&hosted, request);
        let unpacked = send(&hosted, archive(&hosted, ""));
        let text = text.await.unwrap().status().as_u16();
        let unpacked = unpacked.await.unwrap().status().as_u16();
        let meta = hosted.meta(GARDEN).await;
        match (text, unpacked) {
            (201, 409) => {
                assert_eq!(meta.get("version"), None);
                assert_eq!(hosted.first_file(GARDEN).await, "one");
            }
            (409, 201) => {
                assert_eq!(meta["version"]["state"], "draft");
                assert_eq!(meta.get("text"), None);
            }
            other => panic!("{other:?}"),
        }
    }
}

/// While others render, the pages wait for the next pass, and none of them failed.
#[tokio::test]
async fn old_pages_wait_for_new_texts() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    hosted.make_old();
    let mut gates = Vec::new();
    let mut running = Vec::new();
    for site in [MEADOW, "/api/v1/sites/example.org/other"] {
        hosted.create(site).await;
        let gate = hosted.store.hold("create", When::Before);
        let request = sent(&hosted.alice, &path(site), notes("one").to_string());
        running.push(send(&hosted, request));
        gate.arrived().await;
        gates.push(gate);
    }
    let keeping = tokio::time::timeout(Duration::from_secs(20), hosted.keep_store());
    keeping.await.expect("the store keeper hangs");
    assert_eq!(hosted.on_disk("garden/index.html"), "an old page");
    let text = &hosted.meta(GARDEN).await["text"];
    assert_eq!(text["rewrite_failed_at"], Value::Null);
    for gate in gates {
        gate.open();
    }
    for reply in running {
        assert_eq!(reply.await.unwrap().status(), 201);
    }
    hosted.keep_store().await;
    assert_ne!(hosted.on_disk("garden/index.html"), "an old page");
}

/// The finding: a large text that has no room did not let the small ones behind it have theirs.
#[tokio::test]
async fn a_large_old_page_keeps_no_small_one_waiting() {
    let hosted = Hosted::new().await;
    hosted
        .admin_sets(Some(settings(50, (10_000, 10_000), true)))
        .await;
    hosted.create(GARDEN).await;
    let large = hosted.put_text(GARDEN, &of_size(9_000_000)).await;
    assert_eq!(large.status, 201);
    hosted.text(MEADOW, "one").await;
    let meadow = hosted.on_disk("meadow/index.html");
    hosted.make_old();
    hosted.put_on_disk("meadow/index.html", "an old page");

    let other = "/api/v1/sites/example.org/other";
    hosted.create(other).await;
    let gate = hosted.store.hold("create", When::Before);
    let request = sent(&hosted.alice, &path(other), notes("one").to_string());
    let running = send(&hosted, request);
    gate.arrived().await;
    let keeping = tokio::time::timeout(Duration::from_secs(20), hosted.keep_store());
    keeping.await.expect("the store keeper hangs");
    assert_eq!(hosted.on_disk("garden/index.html"), "an old page");
    assert_eq!(hosted.on_disk("meadow/index.html"), meadow);
    let text = &hosted.meta(GARDEN).await["text"];
    assert_eq!(text["rewrite_failed_at"], Value::Null);
    gate.open();
    assert_eq!(running.await.unwrap().status(), 201);
    hosted.keep_store().await;
    assert_ne!(hosted.on_disk("garden/index.html"), "an old page");
}

#[tokio::test]
async fn two_texts_for_one_site_come_one_after_the_other() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let request = |content| sent(&hosted.alice, &path(GARDEN), notes(content).to_string());
    let gate = hosted.store.hold("put", When::Before);
    let first = send(&hosted, request("two"));
    gate.arrived().await;
    let second = send(&hosted, request("three"));
    gate.open();
    assert_eq!(first.await.unwrap().status(), 200);
    assert_eq!(second.await.unwrap().status(), 200);
    assert_eq!(hosted.first_file(GARDEN).await, "three");

    // Not for ever.
    let gate = hosted.store.hold("put", When::Before);
    let first = send(&hosted, request("four"));
    gate.arrived().await;
    hosted
        .put_text(GARDEN, &notes("five"))
        .await
        .assert_problem(409, "conflict");
    // A dry run waits for nobody, and says what is in the way.
    let dry = format!("{}?dry_run=true", path(GARDEN));
    hosted
        .ask(&hosted.alice, Method::PUT, &dry, Some(notes("five")))
        .await
        .assert_problem(409, "conflict");
    gate.open();
    assert_eq!(first.await.unwrap().status(), 200);
}

#[tokio::test]
async fn a_request_that_goes_away_does_not_stop_its_text() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let gate = hosted.store.hold("create", When::Before);
    let running = send(
        &hosted,
        sent(&hosted.alice, &path(GARDEN), notes("one").to_string()),
    );
    gate.arrived().await;
    running.abort();
    gate.open();
    eventually(|| !hosted.served().is_empty()).await;
    eventually(|| hosted.number("SELECT count(*) FROM site_drafts") == 0).await;
    assert_eq!(hosted.first_file(GARDEN).await, "one");
}

#[tokio::test]
async fn a_text_is_read_as_a_whole_or_not_at_all() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let garden = path(GARDEN);
    // It is replaced while it is read.
    let gate = hosted.store.hold("get", When::Before);
    let mut request = sent(&hosted.alice, &garden, "");
    *request.method_mut() = Method::GET;
    let reading = send(&hosted, request);
    gate.arrived().await;
    assert_eq!(hosted.put_text(GARDEN, &notes("two")).await.status, 200);
    gate.open();
    let read = reading.await.unwrap();
    assert_eq!(read.status(), 200);
    let etag = read.headers()["etag"].to_str().unwrap().to_owned();
    drop(read);
    assert_eq!(
        hosted.get(&garden).await.header("etag"),
        Some(etag.as_str())
    );

    // The files are not what was stored: changed, no text any more, too large, or gone.
    let raw = "garden/raw/notes.md.txt";
    let file = hosted.app.sites_dir().join("example.org").join(raw);
    for content in [b"three".as_slice(), b"\xff", &vec![b'x'; 1_000_001]] {
        std::fs::write(&file, content).unwrap();
        hosted
            .get(&garden)
            .await
            .assert_problem(503, "storage-unavailable");
    }
    std::fs::remove_file(&file).unwrap();
    hosted
        .get(&garden)
        .await
        .assert_problem(503, "storage-unavailable");
    // A new text repairs it.
    assert_eq!(hosted.put_text(GARDEN, &notes("three")).await.status, 200);
    assert_eq!(hosted.first_file(GARDEN).await, "three");
    hosted.store.fail("get", Fault::Broken(When::Before));
    hosted
        .get(&garden)
        .await
        .assert_problem(503, "storage-unavailable");
}

#[tokio::test]
async fn old_pages_are_written_again() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "# one").await;
    let page = hosted.on_disk("garden/index.html");
    let (before, etag) = (
        hosted.meta(GARDEN).await,
        hosted
            .get(&path(GARDEN))
            .await
            .header("etag")
            .map(str::to_owned),
    );
    let rows = hosted.number("SELECT count(*) FROM audit_log");
    hosted.make_old();
    // The account has no room any more, and hosting there is over. That stops new texts only.
    hosted.tamper(
        "INSERT INTO account_limits (user_id, storage_megabytes, site_files, updated_at) SELECT id, 0, 1, 1 FROM users WHERE login = 'alice';
         UPDATE zones SET enabled = 0",
    );
    hosted.keep_store().await;
    assert_eq!(hosted.on_disk("garden/index.html"), page);
    let after = hosted.meta(GARDEN).await;
    for field in ["state", "expires_at", "text", "etag", "usage"] {
        assert_eq!(after[field], before[field], "{field}");
    }
    assert_eq!(
        hosted.get(&path(GARDEN)).await.header("etag"),
        etag.as_deref()
    );
    assert_eq!(hosted.number("SELECT count(*) FROM audit_log"), rows);
    assert_eq!(hosted.logged("pages of texts written again"), 1);
    // Once is enough.
    let _calls = hosted.store.calls();
    hosted.keep_store().await;
    assert!(!hosted.store.calls().contains(&"create"));
    assert_eq!(hosted.logged("pages of texts written again"), 1);
}

#[tokio::test]
async fn one_pass_writes_ten_pages() {
    let hosted = Hosted::new().await;
    for index in 0..12 {
        hosted
            .text(&format!("/api/v1/sites/example.org/site{index}"), "one")
            .await;
    }
    hosted.tamper("UPDATE site_texts SET renderer = 0");
    let old = || hosted.number("SELECT count(*) FROM site_texts WHERE renderer = 0");
    for left in [2, 0] {
        hosted.keep_store().await;
        assert_eq!(old(), left);
    }
    // Those that somebody was faster with are none of the ten.
    hosted.tamper(
        "UPDATE site_texts SET renderer = 0;
         CREATE TRIGGER faster BEFORE UPDATE ON site_texts
         WHEN old.site_id < (SELECT max(site_id) - 1 FROM site_texts) BEGIN SELECT RAISE(IGNORE); END",
    );
    hosted.keep_store().await;
    assert_eq!(old(), 10);
}

/// A version of the app with another record of a text wrote it in another form. It is the same text, so its page is written again, and what
/// goes wrong is noted.
#[tokio::test]
async fn a_text_in_another_form_is_written_again() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let page = hosted.on_disk("garden/index.html");
    let etag = hosted.meta(GARDEN).await["text"]["etag"].clone();
    // As the version before pictures wrote it, and with a space that no version writes.
    hosted.tamper(
        r#"UPDATE site_texts SET record = replace(json_remove(record, '$.pictures'), '"files"', ' "files"')"#,
    );
    hosted.make_old();
    hosted.store.fail("create", Fault::Broken(When::Before));
    hosted.keep_store().await;
    assert_eq!(hosted.logged("could not be written again"), 1);
    assert_ne!(
        hosted.meta(GARDEN).await["text"]["rewrite_failed_at"],
        Value::Null
    );
    hosted.tamper("UPDATE site_texts SET rewrite_failed_at = NULL");
    hosted.keep_store().await;
    assert_eq!(hosted.on_disk("garden/index.html"), page);
    assert_eq!(hosted.meta(GARDEN).await["text"]["etag"], etag);
}

#[tokio::test]
async fn a_page_that_cannot_be_written_again_stays_and_says_so() {
    let mut hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let line = "could not be written again";
    let failed_at = async |hosted: &Hosted| {
        let site = hosted.meta(GARDEN).await["text"]["rewrite_failed_at"].clone();
        let text = hosted.get(&path(GARDEN)).await;
        if text.status == 200 {
            assert_eq!(text.json()["meta"]["rewrite_failed_at"], site);
        }
        site
    };
    assert_eq!(failed_at(&hosted).await, Value::Null);
    for (count, operation) in ["get", "create", "put"].into_iter().enumerate() {
        hosted.make_old();
        hosted.store.fail(operation, Fault::Broken(When::Before));
        hosted.keep_store().await;
        assert_eq!(hosted.on_disk("garden/index.html"), "an old page");
        assert_eq!(hosted.routes(), ["example.org/garden.internal-text"]);
        let now = hosted.app.state.now_millis();
        let noted = stuffcloud_app::resource::rfc3339(now).unwrap();
        assert_eq!(failed_at(&hosted).await, noted, "{operation}");
        assert_eq!(hosted.logged(line), count + 1);
        assert_eq!(hosted.meta(GARDEN).await["version"], Value::Null);
        // Not the whole time.
        hosted.app.clock.advance(DAY - 1);
        hosted.logins_again();
        hosted.keep_store().await;
        assert_eq!(hosted.on_disk("garden/index.html"), "an old page");
        assert_eq!(hosted.unserved(), [""; 0]);
        hosted.app.clock.advance(1);
        hosted.keep_store().await;
        assert_ne!(hosted.on_disk("garden/index.html"), "an old page");
        assert_eq!(failed_at(&hosted).await, Value::Null);
    }

    // The raw files are not those of the text: its page is not made of something else.
    hosted.make_old();
    hosted.put_on_disk("garden/raw/notes.md.txt", "from somewhere else");
    hosted.keep_store().await;
    assert_eq!(hosted.on_disk("garden/index.html"), "an old page");
    assert_eq!(hosted.logged(line), 4);
}

#[tokio::test]
async fn a_full_disk_is_no_fault_of_a_text() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    hosted.make_old();
    hosted.store.free_space(1000, None);
    hosted.keep_store().await;
    assert_eq!(hosted.on_disk("garden/index.html"), "an old page");
    let text = &hosted.meta(GARDEN).await["text"];
    assert_eq!(text["rewrite_failed_at"], Value::Null);
    // Nor does it make an older failure undone.
    let failed_at = EPOCH - 2 * DAY;
    hosted.tamper(&format!(
        "UPDATE site_texts SET rewrite_failed_at = {failed_at}"
    ));
    hosted.keep_store().await;
    assert_eq!(
        hosted.meta(GARDEN).await["text"]["rewrite_failed_at"],
        stuffcloud_app::resource::rfc3339(failed_at).unwrap()
    );
    // The next pass has room.
    hosted.store.free_space(1 << 50, None);
    hosted.keep_store().await;
    assert_ne!(hosted.on_disk("garden/index.html"), "an old page");
}

#[tokio::test]
async fn a_page_is_not_written_again_over_a_new_text() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    hosted.make_old();
    // The owner is storing the next one.
    let gate = hosted.store.hold("create", When::Before);
    let running = send(
        &hosted,
        sent(&hosted.alice, &path(GARDEN), notes("two").to_string()),
    );
    gate.arrived().await;
    hosted.keep_store().await;
    gate.open();
    assert_eq!(running.await.unwrap().status(), 200);
    assert_eq!(hosted.first_file(GARDEN).await, "two");
    assert_eq!(hosted.logged("could not be written again"), 0);

    // The site is deleted while its raw files turn out to be wrong: nothing is left that could have failed.
    hosted.text(MEADOW, "one").await;
    hosted.tamper("UPDATE site_texts SET renderer = 0 WHERE site_id = (SELECT max(id) FROM sites)");
    hosted.put_on_disk("meadow/raw/notes.md.txt", "from somewhere else");
    let gate = hosted.store.hold("get", When::Before);
    let ((), ()) = tokio::join!(hosted.keep_store(), async {
        gate.arrived().await;
        let deleted = hosted
            .ask(&hosted.alice, Method::DELETE, MEADOW, None)
            .await;
        assert_eq!(deleted.status, 200, "{}", deleted.text());
        gate.open();
    });
    assert_eq!(hosted.logged("could not be written again"), 0);

    // The site is deleted while its page is written.
    hosted.make_old();
    let gate = hosted.store.hold("put", When::After);
    let ((), ()) = tokio::join!(hosted.keep_store(), async {
        gate.arrived().await;
        let deleted = hosted
            .ask(&hosted.alice, Method::DELETE, GARDEN, None)
            .await;
        assert_eq!(deleted.status, 200, "{}", deleted.text());
        gate.open();
    });
    hosted.keep_store().await;
    assert_eq!(hosted.served(), [""; 0]);
    assert_eq!(hosted.unserved(), [""; 0]);
    assert_eq!(hosted.logged("could not be written again"), 0);
}

const PICTURE: &str = "![A tree](https://pictures.example/tree.png)";

/// [`notes`] whose owner wants its pictures shown.
fn with_pictures() -> Value {
    let mut text = notes(PICTURE);
    text["pictures"] = json!(true);
    text
}

fn settings(max_files: u32, sizes: (u32, u32), pictures: bool) -> Value {
    json!({
        "max_files": max_files, "file_kilobytes": sizes.0, "text_kilobytes": sizes.1, "pictures": pictures
    })
}

impl Hosted {
    /// The admin writes the settings group `texts`, or deletes it.
    pub(crate) async fn admin_sets(&self, settings: Option<Value>) {
        let method = if settings.is_some() {
            Method::PUT
        } else {
            Method::DELETE
        };
        let path = "/api/v1/settings/texts";
        let reply = self.ask(&self.root, method, path, settings).await;
        assert!(reply.status.is_success(), "{}", reply.text());
    }

    /// Whether the garden shows pictures: what its page has, what its route opens, and what the documents say to its owner and to an admin.
    async fn pictures(&self) -> (bool, bool, Value, Value) {
        let mine = self.meta(GARDEN).await["text"]["pictures_shown"].clone();
        let site = format!(
            "/api/v1/admin/sites/{}",
            self.number("SELECT id FROM sites")
        );
        let admins = self.ask(&self.root, Method::GET, &site, None).await;
        let seen = self.get(&path(GARDEN)).await.json()["meta"]["pictures_shown"].clone();
        assert_eq!(seen, mine);
        (
            self.on_disk("garden/index.html").contains("<img "),
            self.routes() == ["example.org/garden.internal-text-pictures"],
            mine,
            admins.json()["meta"]["text"]["pictures_shown"].clone(),
        )
    }
}

/// Without pictures a text has the entity tag that it had before there was a choice: every raw file is compared with it.
#[tokio::test]
async fn the_tag_of_a_text_without_pictures_is_the_old_one() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let etag = hosted.meta(GARDEN).await["text"]["etag"].clone();
    let old = r#"{"title":"Notes","files":[{"name":"notes.md","language":null,"content":"one"}]}"#;
    let id = hosted.number("SELECT id FROM sites").to_string();
    let expected = stuffcloud_db::etag_for("site-text", &id, old);
    assert_eq!(etag, format!("\"{expected}\""));
    // A record of that time is read as one without pictures.
    hosted.tamper("UPDATE site_texts SET record = json_remove(record, '$.pictures')");
    let read = hosted.get(&path(GARDEN)).await;
    assert_eq!(read.status, 200, "{}", read.text());
    assert_eq!(read.json()["pictures"], false);
}

#[tokio::test]
async fn pictures_need_the_owner_and_the_admin() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, PICTURE).await;
    let (no, yes) = (json!(false), json!(true));
    let none = (false, false, no.clone(), no.clone());
    assert_eq!(hosted.pictures().await, none);
    let plain = hosted.meta(GARDEN).await["text"]["etag"].clone();
    let link = r#"href="https://pictures.example/tree.png""#;
    assert!(hosted.on_disk("garden/index.html").contains(link));

    let reply = hosted.put_text(GARDEN, &with_pictures()).await;
    assert_eq!(reply.json()["result"], "updated");
    assert_ne!(reply.header("etag"), plain.as_str());
    let all = (true, true, yes.clone(), yes);
    assert_eq!(hosted.pictures().await, all);
    let etag = hosted.meta(GARDEN).await["text"]["etag"].clone();

    // The admin forbids them. With the answer the web server loads none, and the page follows.
    let rows = hosted.actors("site.published").len();
    hosted
        .admin_sets(Some(settings(50, (1000, 2000), false)))
        .await;
    let shut = (true, false, no.clone(), no.clone());
    assert_eq!(hosted.pictures().await, shut);
    hosted.keep_store().await;
    assert_eq!(hosted.pictures().await, none);
    let read = hosted.get(&path(GARDEN)).await;
    assert_eq!(read.json()["pictures"], true, "the choice is kept");
    assert_eq!(read.header("etag"), etag.as_str());
    let _calls = hosted.store.calls();
    hosted.keep_store().await;
    let calls = hosted.store.calls();
    assert!(!calls.contains(&"create"), "{calls:?}");

    // A new text with them is stored, and shows links.
    let mut text = with_pictures();
    text["title"] = json!("Trees");
    let reply = hosted.put_text(GARDEN, &text).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(hosted.pictures().await, none);

    // Without the group the default counts, and the page gets them back.
    hosted.admin_sets(None).await;
    assert_eq!(hosted.pictures().await, none);
    hosted.keep_store().await;
    assert_eq!(hosted.pictures().await, all);
    assert_eq!(hosted.actors("site.published").len(), rows + 1);

    // The owner takes them away.
    text["pictures"] = json!(false);
    assert_eq!(hosted.put_text(GARDEN, &text).await.status, 200);
    assert_eq!(hosted.pictures().await, none);
}

#[tokio::test]
async fn the_admin_sets_how_large_a_text_can_be() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let sized = |sizes: &[usize]| {
        let files: Vec<Value> = (0..)
            .zip(sizes)
            .map(
                |(number, size)| json!({"name": format!("{number}"), "content": "x".repeat(*size)}),
            )
            .collect();
        json!({"title": "", "files": files, "pictures": false, "once": false})
    };
    let large = sized(&[3000, 1000, 1000]);
    assert_eq!(hosted.put_text(GARDEN, &large).await.status, 201);
    let page = hosted.on_disk("garden/index.html");

    hosted.admin_sets(Some(settings(2, (2, 3), true))).await;
    let options = hosted.get("/api/v1/hosting").await.json();
    assert_eq!(
        options["texts"],
        json!({"files": 2, "file_bytes": 2000, "bytes": 3000, "pictures": true})
    );
    for (sizes, detail) in [
        (&[1, 1, 1][..], "a text has at most 2 files"),
        (&[2001], "one has at most 2000"),
        (&[1501, 1500], "a text has at most 3000"),
    ] {
        let reply = hosted.put_text(GARDEN, &sized(sizes)).await;
        assert_eq!(reply.status, 422, "{}", reply.text());
        let errors = reply.json()["errors"].to_string();
        assert!(errors.contains(detail), "{errors}");
    }

    // What is there stays: it can be read, its page is written again, and its owner can change what is not about its size.
    assert_eq!(hosted.first_file(GARDEN).await, "x".repeat(3000));
    hosted.make_old();
    hosted.keep_store().await;
    assert_eq!(hosted.on_disk("garden/index.html"), page);
    let mut titled = large.clone();
    titled["title"] = json!("Large");
    titled["pictures"] = json!(true);
    assert_eq!(hosted.put_text(GARDEN, &titled).await.status, 200);
    titled["files"][2]["content"] = json!("y");
    assert_eq!(hosted.put_text(GARDEN, &titled).await.status, 422);
    assert_eq!(
        hosted.put_text(GARDEN, &sized(&[2000, 1000])).await.status,
        200
    );
    assert_eq!(hosted.put_text(GARDEN, &large).await.status, 422);
}

/// A text with one file of so many bytes.
fn of_size(bytes: usize) -> Value {
    json!({"title": "", "files": [{"name": "a", "content": "x".repeat(bytes)}], "pictures": false, "once": false})
}

/// #539: the admin can allow more than the defaults, and what is stored stays when the admin allows less again.
#[tokio::test]
async fn a_text_can_be_larger_when_the_admin_allows_it() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let garden = path(GARDEN);
    // Longer than any text needs, by a byte.
    let body = |megabytes: usize, more: usize| {
        let text = notes("one").to_string();
        let length = 3_000_000 * megabytes + 256 * 1024 + more;
        sent(
            &hosted.alice,
            &garden,
            format!("{text}{}", " ".repeat(length - text.len())),
        )
    };
    let large = of_size(10_000_000);
    assert_eq!(
        hosted.put_text(GARDEN, &of_size(2_000_001)).await.status,
        422
    );
    hosted
        .put_text(GARDEN, &large)
        .await
        .assert_problem(413, "payload-too-large");

    hosted
        .admin_sets(Some(settings(200, (10_000, 10_000), true)))
        .await;
    assert_eq!(hosted.app.send(body(10, 0)).await.status, 201);
    let refused = hosted.app.send(body(10, 1)).await;
    refused.assert_problem(413, "payload-too-large");
    assert!(
        refused.text().contains("larger than 30262144 bytes"),
        "{}",
        refused.text()
    );
    let stored = hosted.put_text(GARDEN, &large).await;
    assert_eq!(stored.status, 200, "{}", stored.text());
    assert_eq!(
        hosted.put_text(GARDEN, &of_size(10_000_001)).await.status,
        422
    );
    hosted.create(MEADOW).await;
    let many = |count: usize| {
        let files: Vec<Value> = (0..count)
            .map(|number| json!({"name": format!("{number}"), "content": "x"}))
            .collect();
        json!({"title": "", "files": files, "pictures": false, "once": false})
    };
    assert_eq!(hosted.put_text(MEADOW, &many(201)).await.status, 422);
    assert_eq!(hosted.put_text(MEADOW, &many(200)).await.status, 201);

    // The admin allows less than that one has. It can be read, sent with another title, and written again.
    hosted.admin_sets(Some(settings(1, (1, 1), true))).await;
    assert_eq!(hosted.first_file(GARDEN).await, "x".repeat(10_000_000));
    let mut titled = large.clone();
    titled["title"] = json!("Large");
    let reply = hosted.put_text(GARDEN, &titled).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    hosted.make_old();
    hosted.keep_store().await;
    assert!(hosted.on_disk("garden/index.html").len() > 10_000_000);
    // With a small one the body has to be as small.
    assert_eq!(hosted.put_text(GARDEN, &notes("one")).await.status, 200);
    hosted
        .put_text(GARDEN, &large)
        .await
        .assert_problem(413, "payload-too-large");
}

/// The finding: a control character is six bytes in JSON, so the owner of a text with many of them could not send back what was read.
#[tokio::test]
async fn a_text_of_control_characters_can_be_sent_back() {
    let hosted = Hosted::new().await;
    hosted
        .admin_sets(Some(settings(1, (10_000, 10_000), true)))
        .await;
    hosted.create(GARDEN).await;
    let mut text = of_size(0);
    text["files"][0]["content"] = json!("\u{1}".repeat(4_900_000));
    let stored = hosted.put_text(GARDEN, &text).await;
    assert_eq!(stored.status, 201, "{}", stored.text());
    hosted.admin_sets(Some(settings(1, (1, 1), true))).await;
    let mut read = hosted.get(&path(GARDEN)).await.json();
    read["title"] = json!("Another");
    let renamed = hosted.put_text(GARDEN, &read).await;
    assert_eq!(renamed.status, 200, "{}", renamed.text());
}

/// The files say how much is read, and the database how much that may be.
#[tokio::test]
async fn raw_files_that_grew_are_not_read() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    hosted.put_on_disk("garden/raw/notes.md.txt", "two");
    let changed = hosted.get(&path(GARDEN)).await;
    changed.assert_problem(503, "storage-unavailable");
    hosted.put_on_disk("garden/raw/notes.md.txt", "one and more");
    let grown = hosted.get(&path(GARDEN)).await;
    grown.assert_problem(503, "storage-unavailable");
    // One of the time before the size was noted is read as before.
    hosted.put_on_disk("garden/raw/notes.md.txt", "one");
    hosted.tamper("UPDATE site_texts SET record = json_remove(record, '$.size')");
    assert_eq!(hosted.first_file(GARDEN).await, "one");
}

/// The account has used up its time for answers. The last one counts a moment after its client has it.
async fn eventually_paused(hosted: &Hosted) {
    for _ in 0..40 {
        let reply = hosted.get(&path(GARDEN)).await;
        if reply.text().contains("took answers with a text") {
            return reply.assert_problem(429, "too-many-requests");
        }
        assert_ne!(reply.status, 200, "there was time left");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the account never had to pause");
}

/// Somebody waits for a small text, and it is a large one when it is their turn. Its answer needs more memory than was asked for.
#[tokio::test]
async fn a_text_that_grows_while_somebody_waits_for_it_gets_the_places_it_needs() {
    // How long the server needs for the large text says nothing here: nobody is cut off or sent away meanwhile, and what counts is `least`, not the
    // time. The free time is that of five places, ten minutes.
    let minute = Duration::from_mins(1);
    let hosted = Hosted::with_answers_in_no_hurry(AnswerLimits {
        patience: Patience {
            stalled: 10 * minute,
            grace: 10 * minute,
            ..AnswerLimits::default().patience
        },
        wait: 10 * minute,
        least: 3 * minute,
        reserve: 2 * minute,
        ..AnswerLimits::default()
    })
    .await;
    hosted
        .admin_sets(Some(settings(1, (10_000, 10_000), true)))
        .await;
    hosted.create(GARDEN).await;
    let one = hosted.put_text(GARDEN, &of_size(2_000_000)).await;
    assert_eq!(one.status, 201);
    let unread = reading(&hosted, &hosted.alice).await.unwrap();
    let next = reading(&hosted, &hosted.alice);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        hosted.put_text(GARDEN, &of_size(9_000_000)).await.status,
        200
    );
    drop(unread);
    let next = next.await.unwrap();
    assert_eq!(next.status(), 200);
    let body = axum::body::to_bytes(next.into_body(), usize::MAX).await;
    assert!(body.unwrap().len() > 9_000_000);
    // It counted for five places: a quarter of an hour on top of the three minutes of the first one. A small one would have made it six minutes, which leaves room for more.
    eventually_paused(&hosted).await;
}

/// A larger body has more time on the same line.
#[tokio::test]
async fn a_larger_text_may_take_longer() {
    let hosted = Hosted::with_request_timeout(Duration::from_millis(1500)).await;
    hosted.create(GARDEN).await;
    // It does not say how long it is, so it may be the longest.
    let slow = || {
        let body = Script::body([
            Piece::Data(br#"{"title": "", "pictures": false, "once": false, "#),
            Piece::Pause(Duration::from_millis(2500)),
            Piece::Data(br#""files": [{"name": "a", "content": ""}]}"#),
        ]);
        hosted.app.send(sent(&hosted.alice, &path(GARDEN), body))
    };
    let late = slow().await;
    late.assert_problem(503, "timeout");
    assert!(
        late.text().contains("longer than 1500 ms"),
        "{}",
        late.text()
    );
    hosted
        .admin_sets(Some(settings(50, (1000, 10_000), true)))
        .await;
    let arrived = slow().await;
    assert_eq!(arrived.status, 201, "{}", arrived.text());
}

/// What counts is what the admin allows when the text is there, not when it began to arrive.
#[tokio::test]
async fn a_text_is_checked_by_the_settings_of_the_moment_when_it_is_there() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let begun = |gate: &Gate| {
        let body = Script::body([
            Piece::Data(
                br#"{"title": "", "pictures": false, "once": false, "files": [{"name": "a", "content": ""}"#,
            ),
            Piece::Held(gate.clone()),
            Piece::Data(br#", {"name": "b", "content": ""}]}"#),
        ]);
        send(&hosted, sent(&hosted.alice, &path(GARDEN), body))
    };
    for (files, status) in [(1, 422), (2, 201)] {
        let gate = Gate::new();
        let arriving = begun(&gate);
        gate.arrived().await;
        hosted
            .admin_sets(Some(settings(files, (1000, 10_000), true)))
            .await;
        gate.open();
        assert_eq!(arriving.await.unwrap().status(), status);
    }
}

/// Settings that cannot be read are no reason to allow what the admin may have forbidden.
#[tokio::test]
async fn settings_of_texts_that_cannot_be_read_allow_nothing() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    assert_eq!(hosted.put_text(GARDEN, &with_pictures()).await.status, 201);
    hosted
        .admin_sets(Some(settings(50, (1000, 2000), true)))
        .await;
    hosted.tamper("UPDATE resources SET body = '{}' WHERE key = 'texts'");
    let reply = hosted.put_text(GARDEN, &notes("two")).await;
    assert!(reply.status.is_server_error(), "{}", reply.text());
    assert_eq!(hosted.meta(GARDEN).await["text"]["pictures_shown"], false);
    // What is there can be read.
    assert_eq!(hosted.get(&path(GARDEN)).await.status, 200);
    hosted.keep_store().await;
    assert!(!hosted.on_disk("garden/index.html").contains("<img "));
    // Whatever they say, a new write of them helps.
    hosted
        .admin_sets(Some(settings(50, (1000, 2000), true)))
        .await;
    assert_eq!(hosted.put_text(GARDEN, &notes("two")).await.status, 200);
}

/// #544: what a text writes counts for the pace of files, and a text never waits for it.
#[tokio::test]
async fn the_files_of_a_text_count_and_never_stop_it() {
    let hosted = Hosted::with_file_pace(Pace {
        interval_ms: 1000,
        burst: 1,
        overdraft: 1000,
    })
    .await;
    hosted.create(MEADOW).await;
    let version = hosted.start(MEADOW).await;
    let waits = async |seconds: &str| {
        let refused = hosted.upload(&version, "a.txt", b"x").await;
        assert_eq!(refused.header("retry-after"), Some(seconds));
    };
    // The file, the page and the directory of the files.
    hosted.text(GARDEN, "one").await;
    waits("3").await;
    let changed = hosted.put_text(GARDEN, &notes("two")).await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    waits("6").await;
    // Neither a dry run nor the same text again writes anything.
    let dry = format!("{}?dry_run=true", path(GARDEN));
    let three = notes("three");
    let tried = hosted
        .ask(&hosted.alice, Method::PUT, &dry, Some(three))
        .await;
    assert_eq!(tried.status, 200, "{}", tried.text());
    let same = hosted.put_text(GARDEN, &notes("two")).await;
    assert_eq!(same.status, 200, "{}", same.text());
    waits("6").await;
    // A page that the app writes again by itself is nothing that the account did.
    hosted.make_old();
    hosted.keep_store().await;
    assert_ne!(hosted.on_disk("garden/index.html"), "an old page");
    waits("6").await;
    // Whoever has an edit link writes too, and the account does not wait for it.
    let secret = hosted.link(GARDEN).await;
    let changed = hosted.change_with(&secret, &linked("four")).await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    assert_eq!(hosted.first_file(GARDEN).await, "four");
    waits("6").await;
    // The account itself still counts.
    let changed = hosted.put_text(GARDEN, &notes("five")).await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    waits("9").await;
}

/// The largest text writes what the overdraft of the pace reckons with.
#[tokio::test]
async fn the_largest_text_has_two_entries_beside_its_files() {
    let hosted = Hosted::new().await;
    hosted
        .admin_sets(Some(settings(MOST_FILES, (100, 1000), false)))
        .await;
    hosted.create(GARDEN).await;
    let files: Vec<Value> = (0..MOST_FILES)
        .map(|index| json!({"name": format!("{index}.txt"), "language": null, "content": "x"}))
        .collect();
    let largest = json!({"title": "Many", "files": files, "pictures": false, "once": false});
    let made = hosted.put_text(GARDEN, &largest).await;
    assert_eq!(made.status, 201, "{}", made.text());
    let usage = hosted.meta(GARDEN).await["usage"].clone();
    assert_eq!(
        (&usage["files"], &usage["folders"]),
        (&json!(MOST_FILES + 1), &json!(1)),
        "{usage}"
    );
}
