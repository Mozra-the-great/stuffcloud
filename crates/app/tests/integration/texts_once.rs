//! Texts that can be read once (#53, ADR 0074) through the API: what their owner sees, what they do not go together with, and how long their content is
//! there after somebody read it. What `edge` does is played by [`visit`]; `tests/serving` has the real one.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::read_once::ReadId;
use stuffcloud_edge_db::{Once, Side, find, marks};

use crate::common::Reply;
use crate::edit_links::with_secret;
use crate::hosted::{Fault, GARDEN, HOUR, Hosted, MEADOW, When, killed, runtime};
use crate::site_texts::{notes, path};

const PRESUME: &str = "/api/v1/admin/texts/presume-read";
const CONFIRM: &str = "/api/v1/admin/texts/confirm-unread";
/// A word that is nowhere but in the text.
const CONTENT: &str = "zucchini-7f3a under the shed";

fn once(content: &str) -> Value {
    let mut text = notes(content);
    text["once"] = json!(true);
    text["title"] = json!("A title with zucchini-7f3a");
    text
}

/// Somebody opens the site and confirms: which version they get.
fn visit(hosted: &Hosted, name: &str) -> Option<ReadId> {
    let host = format!("{name}.example.org");
    let state = || {
        find(&hosted.app.edge_dir(), Side::Lan, &host)
            .unwrap()
            .and_then(|site| site.once)
    };
    let Some(Once::Unread(id)) = state() else {
        return None;
    };
    let first = marks::mark(&hosted.app.marks_dir(), id).unwrap() == marks::Marking::First;
    (first && state() == Some(Once::Unread(id))).then_some(id)
}

impl Hosted {
    async fn put_once(&self, site: &str) -> Reply {
        let reply = self.put_text(site, &once(CONTENT)).await;
        assert!(
            [200, 201].contains(&reply.status.as_u16()),
            "{}",
            reply.text()
        );
        reply
    }

    /// The pass that the app makes every few seconds.
    fn follow(&self) {
        self.app.state.site_routes().apply(&self.app.db).unwrap();
    }

    /// The files of the store with the word in them, the trash included.
    fn on_the_disk(&self) -> Vec<std::path::PathBuf> {
        fn search(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    search(&path, found);
                } else if has_word(&std::fs::read(&path).unwrap()) {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        search(&self.app.sites_dir(), &mut found);
        found
    }

    /// The same for the database and its write-ahead log.
    fn in_the_database(&self) -> Vec<&'static str> {
        ["test.sqlite3", "test.sqlite3-wal"]
            .into_iter()
            .filter(|file| {
                std::fs::read(self.app.dir.path().join(file)).is_ok_and(|bytes| has_word(&bytes))
            })
            .collect()
    }
}

fn has_word(bytes: &[u8]) -> bool {
    bytes
        .windows(13)
        .any(|window| window == "zucchini-7f3a".as_bytes())
}

fn meta(reply: &Reply) -> Value {
    reply.json()["resource"]["meta"].clone()
}

#[tokio::test]
async fn a_text_that_was_read_has_no_content_any_more() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let made = hosted.put_once(GARDEN).await;
    assert_eq!(meta(&made)["text"]["once"], true);
    assert_eq!(made.json()["edit_link_ended"], false);
    assert_eq!(hosted.routes(), ["example.org/garden.internal-text-once"]);
    // No visitor gets to a file by its path, for nobody knows it.
    let served = hosted.served();
    assert_eq!(served.len(), 2);
    for file in &served {
        let id = file.split('/').nth(2).unwrap();
        assert!(ReadId::parse(id).is_ok(), "{file}");
    }

    // Its owner looks, as often as they like.
    for _look in 0..2 {
        let text = hosted.get(&path(GARDEN)).await;
        assert_eq!(text.status, 200);
        let text = text.json();
        assert_eq!(text["files"][0]["content"], CONTENT);
        assert_eq!(text["once"], true);
        assert_eq!(text["meta"]["raw"], json!([]));
        assert!(text["meta"].get("read_at").is_none());
        assert_eq!(text["meta"]["read_state"], "unread");
    }
    let etag = |reply: &Reply| reply.header("etag").unwrap().to_owned();
    let before = etag(&hosted.get(&path(GARDEN)).await);

    assert!(visit(&hosted, "garden").is_some());
    assert_eq!(visit(&hosted, "garden"), None);
    // They see that at once, before any pass.
    let text = hosted.get(&path(GARDEN)).await;
    assert_eq!(text.status, 200, "{}", text.text());
    assert_ne!(etag(&text), before);
    let text = text.json();
    assert_eq!(text["title"], "");
    assert_eq!(text["files"], json!([]));
    assert_eq!(text["once"], true);
    assert!(text["meta"]["read_at"].is_string());
    assert_eq!(text["meta"]["read_state"], "read");
    let site = hosted.meta(GARDEN).await;
    assert_eq!(site["text"]["read_at"], text["meta"]["read_at"]);
    assert_eq!(site["text"]["once"], true);
    assert_eq!(site["text"]["files"], 0);
    assert_eq!(site["state"], "published");
    assert_eq!(hosted.counted(), 0);
    assert_eq!(hosted.actors("site.text_read"), [""], "nobody knows who");
    assert!(!text.to_string().contains("zucchini"));

    hosted.follow();
    assert_eq!(visit(&hosted, "garden"), None);
    // The copy of the account says that there was one, and has nothing of it.
    let copy = hosted.post("/api/v1/account/export", None).await;
    assert_eq!(copy.status, 200, "{}", copy.text());
    assert!(!copy.text().contains("zucchini"));
    let copied = copy.json()["sites"][0]["text"].clone();
    assert_eq!(copied["once"], true);
    assert_eq!(copied["read_at"], site["text"]["read_at"]);
    assert_eq!(copied["read_state"], "read");
    let files = hosted.get(&format!("{GARDEN}/files")).await;
    assert_eq!(files.json()["files"], json!([]), "{}", files.text());
}

/// The acceptance criterion: what is read is gone from the disk and from the database after the next passes. Free blocks of the disk are not looked at.
#[tokio::test]
async fn nothing_of_the_content_is_left() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let _made = hosted.put_once(GARDEN).await;
    hosted.create(MEADOW).await;
    let other = hosted.put_text(MEADOW, &notes("something else")).await;
    assert_eq!(other.status, 201);
    assert_eq!(hosted.on_the_disk().len(), 2, "the page and the raw file");
    assert!(!hosted.in_the_database().is_empty(), "its title");
    let _read = visit(&hosted, "garden").unwrap();
    hosted.follow();
    // Whoever reads it at this moment gets the whole of it.
    hosted.keep_store().await;
    assert_eq!(hosted.on_the_disk().len(), 2);
    hosted.app.clock.advance(30_000);
    hosted.keep_store().await;
    // The store of the tests keeps nothing in its trash.
    hosted.keep_store().await;
    assert_eq!(hosted.on_the_disk(), Vec::<std::path::PathBuf>::new());
    assert_eq!(
        hosted.served(),
        [
            "example.org/meadow/index.html",
            "example.org/meadow/raw/notes.md.txt"
        ]
    );
    let now = stuffcloud_app::state::Clock::now_millis(&*hosted.app.clock);
    let left = hosted.app.db.remove_traces(now).unwrap();
    assert_eq!(left, stuffcloud_db::Traces::Gone);
    assert_eq!(hosted.in_the_database(), Vec::<&str>::new());
    // The site is still there, and its next text is unread.
    let _made = hosted.put_once(GARDEN).await;
    assert!(hosted.meta(GARDEN).await["text"].get("read_at").is_none());
    assert!(visit(&hosted, "garden").is_some());
}

/// The files of a text that was read are gone, and the process ended before it could note that. Or it ended before they were.
#[test]
fn a_restart_finds_a_text_whose_files_are_gone() {
    for when in [When::Before, When::After] {
        let hosted = killed(async {
            let hosted = Hosted::new().await;
            hosted.create(GARDEN).await;
            let _made = hosted.put_once(GARDEN).await;
            let _read = visit(&hosted, "garden").unwrap();
            hosted.follow();
            hosted.app.clock.advance(HOUR / 60);
            let gate = hosted.store.hold("remove", when);
            tokio::select! {
                () = hosted.keep_store() => panic!("it did not wait"),
                () = gate.arrived() => {}
            }
            hosted
        });
        runtime().block_on(async {
            let hosted = hosted.restarted().await;
            hosted.keep_store().await;
            hosted.keep_store().await;
            assert_eq!(hosted.on_the_disk(), Vec::<std::path::PathBuf>::new());
            assert_eq!(hosted.number("SELECT count(wipe_at) FROM site_texts"), 0);
            assert!(hosted.meta(GARDEN).await["text"]["read_at"].is_string());
            let _made = hosted.put_once(GARDEN).await;
            assert!(visit(&hosted, "garden").is_some());
        });
    }
}

#[tokio::test]
async fn a_store_that_fails_deletes_a_text_that_was_read_later() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let _made = hosted.put_once(GARDEN).await;
    let _read = visit(&hosted, "garden").unwrap();
    hosted.follow();
    hosted.app.clock.advance(30_000);
    hosted.store.fail("remove", Fault::Broken(When::Before));
    hosted.keep_store().await;
    assert_eq!(hosted.on_the_disk().len(), 2);
    assert_eq!(hosted.logged("deleting a text that was read"), 1);
    assert_eq!(hosted.logged("zucchini"), 0);
    hosted.keep_store().await;
    hosted.keep_store().await;
    assert_eq!(hosted.on_the_disk(), Vec::<std::path::PathBuf>::new());
}

#[tokio::test]
async fn a_text_becomes_one_that_is_read_once_and_back() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, CONTENT).await;
    let plain = hosted
        .get(&path(GARDEN))
        .await
        .header("etag")
        .map(str::to_owned);
    let secret = hosted.link(GARDEN).await;

    // A dry run says what happens to the link, and does nothing.
    let ask = |query: &'static str, text: Value| {
        let url = format!("{}{query}", path(GARDEN));
        let hosted = &hosted;
        async move {
            hosted
                .ask(&hosted.alice, Method::PUT, &url, Some(text))
                .await
        }
    };
    let dry = ask("?dry_run=true", once(CONTENT)).await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(dry.json()["edit_link_ended"], true);
    assert_eq!(meta(&dry)["text"]["once"], true);
    assert_eq!(hosted.meta(GARDEN).await["text"]["once"], false);

    let set = ask("", once(CONTENT)).await;
    assert_eq!(set.status, 200, "{}", set.text());
    assert_eq!(set.json()["edit_link_ended"], true);
    let diff = set.json()["diff"][0].clone();
    assert_eq!(diff["pointer"], "/meta/text");
    assert_eq!(
        (&diff["before"]["once"], &diff["after"]["once"]),
        (&json!(false), &json!(true))
    );
    assert!(diff["before"]["edit_link_since"].is_string());
    assert!(diff["after"].get("edit_link_since").is_none());
    hosted
        .app
        .call(
            Method::GET,
            crate::edit_links::LINKED,
            &with_secret(&secret),
            None,
        )
        .await
        .assert_problem(401, "unauthenticated");
    // And there is no new one.
    let refused = hosted.post(&format!("{GARDEN}/text/edit-link"), None).await;
    refused.assert_problem(409, "conflict");
    assert!(refused.text().contains("read once"), "{}", refused.text());
    // Nor files from it.
    let refused = hosted
        .post(&format!("{GARDEN}/text/to-files"), Some(json!({})))
        .await;
    refused.assert_problem(409, "conflict");
    assert!(refused.text().contains("read once"), "{}", refused.text());

    // The same again is another version: whoever has read the one before cannot read this one with the same mark.
    let first = visit(&hosted, "garden").unwrap();
    let again = ask("", once(CONTENT)).await;
    assert_eq!(again.status, 200, "{}", again.text());
    let second = visit(&hosted, "garden").unwrap();
    assert_ne!(first, second);

    // Back to a text for everybody. Its tag is the one it had, which is not that of the same text to be read once.
    let _again = ask("", once(CONTENT)).await;
    let once_tag = hosted.get(&path(GARDEN)).await;
    assert_ne!(once_tag.header("etag").map(str::to_owned), plain);
    let back = ask("", notes(CONTENT)).await;
    assert_eq!(back.status, 200, "{}", back.text());
    assert_eq!(back.json()["edit_link_ended"], false);
    assert_eq!(
        hosted
            .get(&path(GARDEN))
            .await
            .header("etag")
            .map(str::to_owned),
        plain
    );
    assert_eq!(hosted.routes(), ["example.org/garden.internal-text"]);
    assert_eq!(visit(&hosted, "garden"), None);
    let _link = hosted.link(GARDEN).await;
}

/// First the password, then the question; `edge` has both.
#[tokio::test]
async fn a_text_that_can_be_read_once_can_have_a_password_too() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let _made = hosted.put_once(GARDEN).await;
    let set = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            &format!("{GARDEN}/password"),
            Some(json!({"password": "tomatoes in may"})),
        )
        .await;
    assert_eq!(set.status, 200, "{}", set.text());
    assert_eq!(hosted.routes(), ["example.org/garden.internal-text-once"]);
    let site = find(&hosted.app.edge_dir(), Side::Lan, "garden.example.org")
        .unwrap()
        .unwrap();
    assert!(site.password.is_some());
    assert!(matches!(site.once, Some(Once::Unread(_))));
}

/// An offline text keeps its place, and one whose pages are old is written again under the same version.
#[tokio::test]
async fn an_old_page_is_written_again_as_the_same_version() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let _made = hosted.put_once(GARDEN).await;
    let served = hosted.served();
    hosted.tamper("UPDATE site_texts SET renderer = 0");
    hosted.keep_store().await;
    assert_eq!(hosted.number("SELECT renderer > 0 FROM site_texts"), 1);
    assert_eq!(hosted.served(), served);
    // One that was read is not written again.
    let _read = visit(&hosted, "garden").unwrap();
    hosted.follow();
    hosted.tamper("UPDATE site_texts SET renderer = 0");
    let _calls = hosted.store.calls();
    hosted.keep_store().await;
    assert!(!hosted.store.calls().contains(&"create"));
}

/// The app says it before anybody relies on it.
#[tokio::test]
async fn an_instance_without_marks_has_no_such_texts() {
    let hosted = Hosted::new().await;
    let document = hosted.get("/api/v1/hosting").await.json();
    assert_eq!(document["texts_read_once"], true);

    let routes = stuffcloud_app::site_routes::SiteRoutes::new(
        Some(hosted.app.routes_dir()),
        hosted.app.dir.path().join("routes.lock"),
    )
    .with_edge(Some(stuffcloud_app::edge_file::EdgeFile::new(
        hosted.app.edge_dir(),
    )));
    let state = hosted
        .app
        .state
        .clone()
        .with_site_routes(std::sync::Arc::new(routes));
    let without = stuffcloud_app::server::router(state);
    let ask = async |method: Method, path: &str, body: Option<Value>| {
        let mut request = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json");
        for (name, value) in hosted.alice.write_headers() {
            request = request.header(name, value);
        }
        let body = body.map_or_else(axum::body::Body::empty, |body| body.to_string().into());
        let answer = tower::ServiceExt::oneshot(without.clone(), request.body(body).unwrap())
            .await
            .unwrap();
        let status = answer.status().as_u16();
        let bytes = axum::body::to_bytes(answer.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, serde_json::from_slice::<Value>(&bytes).unwrap())
    };
    let (_status, document) = ask(Method::GET, "/api/v1/hosting", None).await;
    assert_eq!(document["texts_read_once"], false);
    hosted.create(GARDEN).await;
    let (status, problem) = ask(Method::PUT, &path(GARDEN), Some(once(CONTENT))).await;
    assert_eq!(status, 409);
    assert!(
        problem["type"]
            .as_str()
            .unwrap()
            .ends_with("read-once-not-configured"),
        "{problem}"
    );
    assert_eq!(hosted.unserved(), Vec::<String>::new());
    let (status, _text) = ask(Method::PUT, &path(GARDEN), Some(notes("one"))).await;
    assert_eq!(status, 201);
}

/// After a restore of the whole server.
#[tokio::test]
async fn an_admin_ends_all_unread_texts() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let _made = hosted.put_once(GARDEN).await;
    hosted.text(MEADOW, "for everybody").await;
    let ask = |who, query: &'static str| {
        let hosted = &hosted;
        async move {
            hosted
                .ask(who, Method::POST, &format!("{PRESUME}{query}"), None)
                .await
        }
    };
    ask(&hosted.alice, "")
        .await
        .assert_problem(403, "forbidden");
    let dry = ask(&hosted.root, "?dry_run=true").await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(dry.json(), json!({"dry_run": true, "texts": 1}));
    assert!(hosted.meta(GARDEN).await["text"].get("read_at").is_none());
    let done = ask(&hosted.root, "").await;
    assert_eq!(done.json(), json!({"dry_run": false, "texts": 1}));
    assert_eq!(visit(&hosted, "garden"), None, "the web server knows");
    let text = hosted.meta(GARDEN).await["text"].clone();
    assert_eq!(text["read_state"], "presumed_read");
    assert!(text["read_at"].is_string());
    let document = hosted.get(&path(GARDEN)).await.json();
    assert_eq!(document["meta"]["read_state"], "presumed_read");
    assert_eq!(
        hosted.actors("site.text_presumed_read"),
        [format!("user:{}/session", hosted.root.session.user.id)]
    );
    assert_eq!(hosted.first_file(MEADOW).await, "for everybody");
    let again = ask(&hosted.root, "").await;
    assert_eq!(again.json(), json!({"dry_run": false, "texts": 0}));
}

/// The file of `edge` was lost: nobody gets the text, its owner has it still, and an admin says what it is.
#[tokio::test]
async fn a_text_that_nobody_knows_about_waits_for_the_admin() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let _made = hosted.put_once(GARDEN).await;
    assert_eq!(hosted.meta(GARDEN).await["text"]["read_state"], "unread");
    std::fs::remove_file(hosted.app.edge_dir().join(stuffcloud_edge_db::FILE_NAME)).unwrap();
    hosted.follow();
    assert_eq!(visit(&hosted, "garden"), None);
    let text = hosted.meta(GARDEN).await["text"].clone();
    assert_eq!(text["read_state"], "unknown");
    assert!(text.get("read_at").is_none());
    let document = hosted.get(&path(GARDEN)).await.json();
    assert_eq!(document["meta"]["read_state"], "unknown");
    assert_eq!(document["files"][0]["content"], CONTENT);

    let ask = |who, query: &'static str| {
        let hosted = &hosted;
        async move {
            hosted
                .ask(who, Method::POST, &format!("{CONFIRM}{query}"), None)
                .await
        }
    };
    ask(&hosted.alice, "")
        .await
        .assert_problem(403, "forbidden");
    let dry = ask(&hosted.root, "?dry_run=true").await;
    assert_eq!(dry.json(), json!({"dry_run": true, "texts": 1}));
    assert_eq!(visit(&hosted, "garden"), None);
    let done = ask(&hosted.root, "").await;
    assert_eq!(done.json(), json!({"dry_run": false, "texts": 1}));
    assert_eq!(
        hosted.actors("site.text_confirmed_unread"),
        [format!("user:{}/session", hosted.root.session.user.id)]
    );
    assert!(visit(&hosted, "garden").is_some(), "once, as before");
    assert_eq!(visit(&hosted, "garden"), None);
}

/// Somebody read the text a moment before its owner sends the next one. Without a look at the marks nobody would ever know.
#[tokio::test]
async fn a_reading_just_before_a_new_text_is_not_lost() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let _made = hosted.put_once(GARDEN).await;
    assert!(visit(&hosted, "garden").is_some());
    assert_eq!(hosted.actors("site.text_read"), Vec::<String>::new());
    let next = hosted.put_text(GARDEN, &once("the next one")).await;
    let etag = next.header("etag").unwrap();
    assert_eq!(hosted.actors("site.text_read").len(), 1);
    assert!(
        hosted.meta(GARDEN).await["text"].get("read_at").is_none(),
        "the new one is unread"
    );
    // Whoever replaces what they saw last is told that it is not there any more.
    assert!(visit(&hosted, "garden").is_some());
    let stale = hosted
        .put_text_if(GARDEN, ("if-match", etag), &once("a third one"))
        .await;
    assert_eq!(stale.status, 412, "{}", stale.text());
}
