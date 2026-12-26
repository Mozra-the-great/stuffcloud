//! A text becomes a site with files, and back (#534, ADR 0071): what stays, what goes, what somebody has to say yes to, and what is left when
//! something breaks or happens in the middle.

use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::hosting::WRITE_PACE;
use stuffcloud_storage::StorageError;

use crate::account_files::delete_own;
use crate::common::{Browser, Reply};
use crate::edit_links::{link_path, linked};
use crate::hosted::{
    Fault, GARDEN, Gate, Hosted, MEADOW, When, killed, open_zone, put_zone, runtime, send,
};
use crate::site_texts::{archive, notes, path};

const HTML: &str = "<script>document.title = 'mine'</script>";

fn to_files(site: &str) -> String {
    format!("{site}/text/to-files")
}

/// A text with one plain file and two that are more on a site with files.
fn mixed() -> Value {
    json!({
        "title": "Plans",
        "files": [
            {"name": "notes.md", "language": null, "content": "# one"},
            {"name": "index.html", "language": null, "content": HTML},
            {"name": "app.js", "language": "text", "content": "alert(1)"},
        ],
        "pictures": false,
        "once": false,
    })
}

fn request(
    who: &Browser,
    path: &str,
    etag: Option<&str>,
    body: &Value,
) -> Request<axum::body::Body> {
    let mut request = Request::post(path).header("content-type", "application/json");
    for (name, value) in who.write_headers() {
        if name != "content-type" {
            request = request.header(name, value);
        }
    }
    if let Some(etag) = etag {
        request = request.header("if-match", etag);
    }
    request.body(body.to_string().into()).unwrap()
}

impl Hosted {
    async fn convert(&self, site: &str) -> Reply {
        self.ask(&self.alice, Method::POST, &to_files(site), Some(json!({})))
            .await
    }

    async fn convert_if(&self, etag: Option<&str>, body: &Value) -> Reply {
        self.app
            .send(request(&self.alice, &to_files(GARDEN), etag, body))
            .await
    }

    async fn text_back(&self, site: &str, text: &Value) -> Reply {
        let path = format!("{}?replace_files=true", path(site));
        self.ask(&self.alice, Method::PUT, &path, Some(text.clone()))
            .await
    }

    /// The conversion of the garden, in a task of its own.
    fn converting(&self) -> tokio::task::JoinHandle<axum::response::Response> {
        let request = request(&self.alice, &to_files(GARDEN), None, &json!({}));
        send(self, request)
    }

    /// The garden is the text `content`, and nothing else is there.
    async fn is_text(&self, content: &str, what: &str) {
        assert_eq!(self.first_file(GARDEN).await, content, "{what}");
        assert_eq!(self.meta(GARDEN).await.get("version"), None, "{what}");
        assert_eq!(
            self.served(),
            [
                "example.org/garden/index.html",
                "example.org/garden/raw/notes.md.txt"
            ],
            "{what}"
        );
        assert_eq!(self.unserved(), [""; 0], "{what}");
    }

    /// The garden has the one file of its text, and nothing else is there.
    async fn is_files(&self, what: &str) {
        self.get(&path(GARDEN))
            .await
            .assert_problem(404, "not-found");
        let meta = self.meta(GARDEN).await;
        assert_eq!(
            (meta.get("version"), meta.get("text")),
            (None, None),
            "{what}"
        );
        assert_eq!(self.served(), ["example.org/garden/notes.md"], "{what}");
        assert_eq!(self.unserved(), [""; 0], "{what}");
    }
}

#[tokio::test]
async fn a_text_becomes_its_files_and_keeps_the_rest() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "# one").await;
    let password = json!({"password": "tomatoes in may"});
    let set = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            &format!("{GARDEN}/password"),
            Some(password),
        )
        .await;
    assert_eq!(set.status, 200, "{}", set.text());
    let secret = hosted.link(GARDEN).await;
    let before = hosted.get(GARDEN).await.json();
    assert_eq!(
        hosted.routes(),
        ["example.org/garden.internal-text-protected"]
    );

    let dry = format!("{}?dry_run=true", to_files(GARDEN));
    let shown = hosted
        .ask(&hosted.alice, Method::POST, &dry, Some(json!({})))
        .await;
    assert_eq!(shown.status, 200, "{}", shown.text());
    let planned = shown.json();
    assert_eq!(planned["dry_run"], true);
    assert_eq!(planned["text_etag"], before["meta"]["text"]["etag"]);
    assert_eq!(hosted.get(GARDEN).await.json(), before);
    assert_eq!(hosted.read_with(&secret).await.status, 200);

    let done = hosted.convert(GARDEN).await;
    assert_eq!(done.status, 200, "{}", done.text());
    let answer = done.json();
    assert_eq!(
        (&answer["result"], &answer["dry_run"]),
        (&json!("updated"), &json!(false))
    );
    assert_eq!(
        answer["files"],
        json!([{"path": "notes.md", "content_type": "text/plain; charset=utf-8", "download": false, "changes_type": false}])
    );
    assert_eq!(answer["files"], planned["files"]);
    assert_eq!(answer["start_page"], false);
    // What goes: the text, with its link.
    let gone = &answer["diff"][0];
    assert_eq!(
        (&gone["pointer"], gone.get("after")),
        (&json!("/meta/text"), None)
    );
    assert_eq!(gone["before"]["title"], "Notes");
    assert!(gone["before"]["edit_link_since"].is_string());
    assert_eq!(answer["diff"].as_array().unwrap().len(), 1);
    assert_eq!(
        done.header("etag"),
        answer["resource"]["meta"]["etag"].as_str()
    );

    hosted.is_files("converted").await;
    assert_eq!(hosted.on_disk("garden/notes.md"), "# one");
    let after = hosted.get(GARDEN).await.json();
    for kept in [
        "/visibility",
        "/meta/state",
        "/meta/expires_at",
        "/meta/has_password",
        "/meta/address",
    ] {
        assert_eq!(after.pointer(kept), before.pointer(kept), "{kept}");
        assert!(after.pointer(kept).is_some(), "{kept}");
    }
    assert_eq!(
        hosted.routes(),
        ["example.org/garden.internal-account-protected"]
    );
    let _said = hosted.refused(&secret).await;
    assert_eq!(hosted.actors("site.text_to_files").len(), 1);
    assert_eq!(hosted.actors("site.edit_link_removed").len(), 1);

    // It is a site like any other now, and a text no more.
    hosted
        .convert(GARDEN)
        .await
        .assert_problem(404, "not-found");
    hosted
        .ask(&hosted.alice, Method::POST, &link_path(GARDEN), None)
        .await
        .assert_problem(409, "conflict");
    let version = hosted.version(GARDEN, b"a page").await;
    let published = hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await;
    assert_eq!(published.status, 200, "{}", published.text());
    assert_eq!(hosted.on_disk("garden/index.html"), "a page");
}

#[tokio::test]
async fn files_that_get_another_type_need_a_yes_to_this_very_text() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let made = hosted.put_text(GARDEN, &mixed()).await;
    let etag = made.header("etag").unwrap().to_owned();
    let secret = hosted.link(GARDEN).await;

    // A dry run needs none and says for which files.
    let dry = format!("{}?dry_run=true", to_files(GARDEN));
    let shown = hosted
        .ask(&hosted.alice, Method::POST, &dry, Some(json!({})))
        .await;
    assert_eq!(shown.status, 200, "{}", shown.text());
    let shown = shown.json();
    let changes: Vec<_> = shown["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| (file["path"].as_str().unwrap(), file["changes_type"] == true))
        .collect();
    assert_eq!(
        changes,
        [("notes.md", false), ("index.html", true), ("app.js", true)]
    );
    assert_eq!(
        (&shown["start_page"], &shown["text_etag"]),
        (&json!(true), &json!(etag))
    );

    let yes = json!({"accept_types": true});
    for no in [json!({}), json!({"accept_types": false})] {
        let refused = hosted.convert_if(Some(&etag), &no).await;
        let problem = refused.problem(422, "validation-failed");
        assert_eq!(problem["errors"][0]["pointer"], "/accept_types");
        assert!(
            refused.text().contains("index.html, app.js"),
            "{}",
            refused.text()
        );
    }
    for blind in [None, Some("*")] {
        hosted
            .convert_if(blind, &yes)
            .await
            .assert_problem(428, "precondition-required");
    }
    // Whoever has the link puts another script there after the owner has looked.
    let mut other = linked("two");
    other["files"][0]["name"] = json!("index.html");
    assert_eq!(hosted.change_with(&secret, &other).await.status, 200);
    hosted
        .convert_if(Some(&etag), &yes)
        .await
        .assert_problem(412, "precondition-failed");
    assert_eq!(hosted.first_file(GARDEN).await, "two");
    assert_eq!(hosted.unserved(), [""; 0]);

    let now = hosted.meta(GARDEN).await["text"]["etag"].clone();
    let done = hosted.convert_if(now.as_str(), &yes).await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(hosted.served(), ["example.org/garden/index.html"]);
    assert_eq!(hosted.on_disk("garden/index.html"), "two");
}

#[tokio::test]
async fn what_cannot_become_files_stays_a_text() {
    let hosted = Hosted::new().await;
    hosted
        .convert(GARDEN)
        .await
        .assert_problem(404, "not-found");
    hosted.create(GARDEN).await;
    hosted
        .convert(GARDEN)
        .await
        .assert_problem(404, "not-found");
    hosted.publish(MEADOW, b"files").await;
    hosted
        .convert(MEADOW)
        .await
        .assert_problem(404, "not-found");

    let gone = hosted
        .ask(&hosted.alice, Method::DELETE, MEADOW, None)
        .await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    hosted.keep_store().await;

    let mut text = notes("one");
    text["files"][0]["name"] = json!("shell.php");
    assert_eq!(hosted.put_text(GARDEN, &text).await.status, 201);
    let refused = hosted.convert(GARDEN).await;
    refused.assert_problem(409, "conflict");
    assert!(refused.text().contains("shell.php"), "{}", refused.text());

    assert_eq!(hosted.put_text(GARDEN, &notes("one")).await.status, 200);
    let theirs = hosted
        .ask(
            &hosted.bob,
            Method::POST,
            &to_files(GARDEN),
            Some(json!({})),
        )
        .await;
    theirs.assert_problem(404, "not-found");
    for (query, body) in [
        ("?replace_files=true", json!({})),
        ("", json!({"yes": true})),
    ] {
        let path = format!("{}{query}", to_files(GARDEN));
        let reply = hosted
            .ask(&hosted.alice, Method::POST, &path, Some(body))
            .await;
        assert!(
            [400, 422].contains(&reply.status.as_u16()),
            "{}",
            reply.text()
        );
    }
    // One that is over needs an end first.
    hosted.tamper("UPDATE sites SET expires_at = 1");
    hosted.convert(GARDEN).await.assert_problem(409, "conflict");
    hosted.is_text("one", "nothing happened").await;
}

#[tokio::test]
async fn files_become_a_text_only_when_that_is_asked_for() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"files").await;
    let refused = hosted.put_text(GARDEN, &notes("one")).await;
    refused.assert_problem(409, "conflict");
    assert!(
        refused.text().contains("replace_files=true"),
        "{}",
        refused.text()
    );
    let no = format!("{}?replace_files=false", path(GARDEN));
    hosted
        .ask(&hosted.alice, Method::PUT, &no, Some(notes("one")))
        .await
        .assert_problem(409, "conflict");

    let before = hosted.get(GARDEN).await.json();
    let dry = format!("{}?replace_files=true&dry_run=true", path(GARDEN));
    let shown = hosted
        .ask(&hosted.alice, Method::PUT, &dry, Some(notes("one")))
        .await;
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(shown.json()["replaced_files"], before["meta"]["usage"]);
    assert_eq!(hosted.get(GARDEN).await.json(), before);

    // The rules of a text hold, and the condition is about the site as long as there is no text.
    let mut wrong = notes("one");
    wrong["files"] = json!([]);
    hosted
        .text_back(GARDEN, &wrong)
        .await
        .assert_problem(422, "validation-failed");
    let etag = before["meta"]["etag"].as_str().unwrap();
    let mut headers = hosted.alice.write_headers();
    headers.push(("if-match".to_owned(), "\"another\"".to_owned()));
    let target = format!("{}?replace_files=true", path(GARDEN));
    hosted
        .app
        .call(Method::PUT, &target, &headers, Some(&notes("one")))
        .await
        .assert_problem(412, "precondition-failed");
    assert_eq!(hosted.on_disk("garden/index.html"), "files");
    let last = headers.len() - 1;
    headers[last].1 = etag.to_owned();
    let done = hosted
        .app
        .call(Method::PUT, &target, &headers, Some(&notes("one")))
        .await;
    assert_eq!(done.status, 201, "{}", done.text());
    assert_eq!(done.json()["replaced_files"], before["meta"]["usage"]);
    hosted.is_text("one", "converted").await;
    assert_eq!(hosted.routes(), ["example.org/garden.internal-text"]);
    let after = hosted.get(GARDEN).await.json();
    for kept in ["/visibility", "/meta/state", "/meta/expires_at"] {
        assert_eq!(after.pointer(kept), before.pointer(kept), "{kept}");
    }
    assert_eq!(hosted.actors("site.files_to_text").len(), 1);

    // On a text it means nothing.
    let next = hosted.text_back(GARDEN, &notes("two")).await;
    assert_eq!(next.status, 200, "{}", next.text());
    assert_eq!(next.json().get("replaced_files"), None);
    assert_eq!(hosted.actors("site.files_to_text").len(), 1);
}

#[tokio::test]
async fn an_old_link_does_not_come_back_with_the_text() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    assert_eq!(hosted.convert(GARDEN).await.status, 200);
    let _files = hosted.refused(&secret).await;
    assert_eq!(hosted.text_back(GARDEN, &notes("two")).await.status, 201);
    let _text = hosted.refused(&secret).await;
    assert_eq!(
        hosted.meta(GARDEN).await["text"].get("edit_link_since"),
        None
    );
    let next = hosted.link(GARDEN).await;
    assert_eq!(hosted.read_with(&next).await.status, 200);
    let _still = hosted.refused(&secret).await;
}

/// Not even with `replace_files`: whoever has a link changes a text and nothing else.
#[tokio::test]
async fn a_link_converts_nothing() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let headers = crate::edit_links::with_secret(&secret);
    let convert = hosted
        .app
        .call(Method::POST, &to_files(GARDEN), &headers, Some(&json!({})))
        .await;
    convert.assert_problem(401, "unauthenticated");
    let target = format!("{}?replace_files=true", crate::edit_links::LINKED);
    let replace = hosted
        .app
        .call(Method::PUT, &target, &headers, Some(&linked("two")))
        .await;
    replace.assert_problem(400, "bad-request");
    hosted.is_text("one", "with a link").await;
}

#[tokio::test]
async fn a_site_that_is_offline_stays_offline() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let down = hosted.post(&format!("{GARDEN}/take-down"), None).await;
    assert_eq!(down.status, 200, "{}", down.text());
    assert_eq!(hosted.convert(GARDEN).await.status, 200);
    assert_eq!(hosted.meta(GARDEN).await["state"], "unpublished");
    assert_eq!(hosted.text_back(GARDEN, &notes("two")).await.status, 201);
    assert_eq!(hosted.meta(GARDEN).await["state"], "unpublished");
    assert_eq!(hosted.routes(), [""; 0]);
}

#[tokio::test]
async fn a_store_that_fails_leaves_the_text() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    for operation in ["get", "create", "put"] {
        for when in [When::Before, When::After] {
            hosted.store.fail(operation, Fault::Broken(when));
            let reply = hosted.convert(GARDEN).await;
            reply.assert_problem(503, "storage-unavailable");
            assert!(!reply.text().contains("secret"));
            hosted.keep_store().await;
            hosted.is_text("one", operation).await;
        }
    }
    assert!(hosted.logged("making a text a site with files") > 0);
    // What the store refuses is no version that somebody could fill.
    let refused = || StorageError::Limit(stuffcloud_storage::LimitKind::Files);
    hosted.store.fail("publish", Fault::Instead(refused));
    hosted
        .convert(GARDEN)
        .await
        .assert_problem(409, "limit-reached");
    hosted.keep_store().await;
    hosted.is_text("one", "refused").await;
    assert_eq!(hosted.read_with(&secret).await.status, 200);

    // Files that somebody changed outside the app are not taken for the text.
    let raw = hosted
        .app
        .sites_dir()
        .join("example.org/garden/raw/notes.md.txt");
    std::fs::write(&raw, "changed").unwrap();
    hosted
        .convert(GARDEN)
        .await
        .assert_problem(503, "storage-unavailable");
    std::fs::write(&raw, "one").unwrap();

    // A publish that has begun is finished by the server.
    for when in [When::Before, When::After] {
        hosted.store.fail("publish", Fault::Broken(when));
        hosted
            .convert(GARDEN)
            .await
            .assert_problem(503, "storage-unavailable");
        assert_eq!(hosted.meta(GARDEN).await["version"]["state"], "publishing");
        hosted.keep_store().await;
        hosted.is_files("finished later").await;
        let _said = hosted.refused(&secret).await;
        assert_eq!(hosted.text_back(GARDEN, &notes("one")).await.status, 201);
    }
}

#[tokio::test]
async fn a_store_that_fails_leaves_the_files() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"files").await;
    for operation in ["create", "put"] {
        for when in [When::Before, When::After] {
            hosted.store.fail(operation, Fault::Broken(when));
            hosted
                .text_back(GARDEN, &notes("one"))
                .await
                .assert_problem(503, "storage-unavailable");
            hosted.keep_store().await;
            assert_eq!(hosted.on_disk("garden/index.html"), "files");
            let meta = hosted.meta(GARDEN).await;
            assert_eq!((meta.get("version"), meta.get("text")), (None, None));
            assert_eq!(hosted.unserved(), [""; 0], "{operation} {when:?}");
        }
    }
    hosted.store.fail("publish", Fault::Broken(When::Before));
    hosted
        .text_back(GARDEN, &notes("one"))
        .await
        .assert_problem(503, "storage-unavailable");
    assert_eq!(hosted.on_disk("garden/index.html"), "files");
    hosted.keep_store().await;
    hosted.is_text("one", "finished later").await;
}

#[test]
fn a_crash_leaves_the_text_or_the_files() {
    for (operation, converted) in [("create", false), ("put", false), ("publish", true)] {
        for when in [When::Before, When::After] {
            let hosted = killed(async {
                let hosted = Hosted::new().await;
                hosted.text(GARDEN, "one").await;
                let gate = hosted.store.hold(operation, when);
                let _running = hosted.converting();
                gate.arrived().await;
                hosted
            });
            runtime().block_on(async {
                let hosted = hosted.restarted().await;
                hosted.keep_store().await;
                if converted {
                    hosted.is_files(operation).await;
                } else {
                    hosted.is_text("one", operation).await;
                    assert_eq!(hosted.convert(GARDEN).await.status, 200);
                }
            });
        }
    }
}

#[test]
fn a_crash_leaves_the_files_or_the_text() {
    for (operation, converted) in [("create", false), ("put", false), ("publish", true)] {
        for when in [When::Before, When::After] {
            let hosted = killed(async {
                let hosted = Hosted::new().await;
                hosted.publish(GARDEN, b"files").await;
                let gate = hosted.store.hold(operation, when);
                let target = format!("{}?replace_files=true", path(GARDEN));
                let mut put = request(&hosted.alice, &target, None, &notes("one"));
                *put.method_mut() = Method::PUT;
                let _running = send(&hosted, put);
                gate.arrived().await;
                hosted
            });
            runtime().block_on(async {
                let hosted = hosted.restarted().await;
                hosted.keep_store().await;
                if converted {
                    hosted.is_text("one", operation).await;
                } else {
                    assert_eq!(hosted.on_disk("garden/index.html"), "files");
                    assert_eq!(hosted.meta(GARDEN).await.get("text"), None);
                    assert_eq!(hosted.unserved(), [""; 0]);
                }
            });
        }
    }
}

/// What the owner does while the files of the text are on their way.
#[tokio::test]
async fn what_happens_meanwhile_is_heard() {
    let begun = async || -> (Hosted, Gate) {
        let hosted = Hosted::new().await;
        hosted.text(GARDEN, "one").await;
        let gate = hosted.store.hold("put", When::After);
        (hosted, gate)
    };
    let (hosted, gate) = begun().await;
    let running = hosted.converting();
    gate.arrived().await;
    // Nobody fills or publishes the version, and the text is still there to be read.
    let id = hosted.meta(GARDEN).await["version"]["id"].clone();
    let version = format!("{GARDEN}/versions/{}", id.as_str().unwrap());
    hosted
        .upload(&version, "evil.html", b"x")
        .await
        .assert_problem(409, "conflict");
    hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await
        .assert_problem(409, "conflict");
    hosted
        .post(&format!("{GARDEN}/versions"), None)
        .await
        .assert_problem(409, "conflict");
    assert_eq!(hosted.first_file(GARDEN).await, "one");
    assert_eq!(hosted.routes(), ["example.org/garden.internal-text"]);
    // The pass for what was left behind leaves it alone.
    hosted.keep_store().await;
    let down = hosted.post(&format!("{GARDEN}/take-down"), None).await;
    assert_eq!(down.status, 200, "{}", down.text());
    gate.open();
    assert_eq!(running.await.unwrap().status(), 200);
    assert_eq!(hosted.meta(GARDEN).await["state"], "unpublished");
    hosted.is_files("offline").await;

    let (hosted, gate) = begun().await;
    let running = hosted.converting();
    gate.arrived().await;
    hosted.tamper("UPDATE sites SET expires_at = 1");
    gate.open();
    assert_eq!(running.await.unwrap().status(), 409);
    hosted.keep_store().await;
    hosted.is_text("one", "its end came").await;

    let (hosted, gate) = begun().await;
    let running = hosted.converting();
    gate.arrived().await;
    let gone = hosted
        .ask(&hosted.alice, Method::DELETE, GARDEN, None)
        .await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    gate.open();
    assert_eq!(running.await.unwrap().status(), 404);
    hosted.keep_store().await;
    assert_eq!((hosted.served(), hosted.unserved()), (vec![], vec![]));

    let (hosted, gate) = begun().await;
    let running = hosted.converting();
    gate.arrived().await;
    let mut closed = open_zone();
    closed.enabled = false;
    put_zone(&hosted.app, "example.org", &closed);
    gate.open();
    assert_eq!(running.await.unwrap().status(), 403);
    put_zone(&hosted.app, "example.org", &open_zone());
    hosted.keep_store().await;
    hosted.is_text("one", "the zone was off").await;
}

/// The change through the link waits, and finds no text any more. One that was first is a text that the owner has not seen.
#[tokio::test]
async fn a_change_through_the_link_and_the_conversion_come_one_after_the_other() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let gate = hosted.store.hold("publish", When::Before);
    let running = hosted.converting();
    gate.arrived().await;
    let two = linked("two");
    let ((), change) = tokio::join!(
        async {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            gate.open();
        },
        hosted.change_with(&secret, &two),
    );
    change.assert_problem(401, "unauthenticated");
    assert_eq!(running.await.unwrap().status(), 200);
    hosted.is_files("the conversion was first").await;
    let _said = hosted.refused(&secret).await;

    hosted.text(MEADOW, "one").await;
    let secret = hosted.link(MEADOW).await;
    let etag = hosted.meta(MEADOW).await["text"]["etag"].clone();
    let gate = hosted.store.hold("publish", When::Before);
    let (change, convert) = tokio::join!(hosted.change_with(&secret, &two), async {
        gate.arrived().await;
        let target = to_files(MEADOW);
        let request = request(&hosted.alice, &target, etag.as_str(), &json!({}));
        let convert = send(&hosted, request);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        gate.open();
        convert.await.unwrap()
    });
    assert_eq!(change.status, 200, "{}", change.text());
    assert_eq!(convert.status(), 412);
    assert_eq!(hosted.first_file(MEADOW).await, "two");
    assert_eq!(hosted.read_with(&secret).await.status, 200);
}

/// The page that the app writes again and the conversion do not meet.
#[tokio::test]
async fn an_old_page_that_is_written_again_is_waited_for() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    hosted.tamper("UPDATE site_texts SET renderer = 0");
    let gate = hosted.store.hold("publish", When::Before);
    let (_pass, done) = tokio::join!(hosted.keep_store(), async {
        gate.arrived().await;
        let running = hosted.converting();
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        gate.open();
        running.await.unwrap()
    });
    assert_eq!(done.status(), 200);
    hosted.is_files("after the rewrite").await;
    // Files are no page that anybody writes again.
    hosted.keep_store().await;
    hosted.is_files("after the next pass").await;
}

/// A version that somebody fills is not thrown away for a text.
#[tokio::test]
async fn a_version_that_is_there_comes_first() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"files").await;
    let version = hosted.post(&format!("{GARDEN}/versions"), None).await;
    assert_eq!(version.status, 201, "{}", version.text());
    hosted
        .text_back(GARDEN, &notes("one"))
        .await
        .assert_problem(409, "conflict");
    assert_eq!(hosted.meta(GARDEN).await["version"]["state"], "draft");
    assert_eq!(hosted.on_disk("garden/index.html"), "files");
}

/// The database fails when the version should go; the next pass drops it.
#[tokio::test]
async fn a_conversion_that_was_left_behind_is_dropped_by_the_next_pass() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    hosted.tamper(
        "CREATE TRIGGER stays BEFORE DELETE ON site_drafts BEGIN SELECT RAISE(ABORT, 'no'); END",
    );
    hosted.store.fail("put", Fault::Broken(When::Before));
    let reply = hosted.convert(GARDEN).await;
    assert!(reply.status.is_server_error(), "{}", reply.text());
    assert!(hosted.meta(GARDEN).await["version"].is_object());
    hosted.tamper("DROP TRIGGER stays");
    hosted.keep_store().await;
    hosted.is_text("one", "dropped").await;
}

#[tokio::test]
async fn a_conversion_has_the_pace_and_the_limits_of_the_account() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, &"x".repeat(900_000)).await;
    // The files count next to the text and its page until they take their place.
    hosted.tamper(
        "INSERT INTO account_limits (user_id, storage_megabytes, updated_at)
         SELECT owner_id, 2, 1 FROM sites",
    );
    let full = hosted.convert(GARDEN).await;
    full.assert_problem(409, "limit-reached");
    assert!(
        full.text().contains("the files of this text need"),
        "{}",
        full.text()
    );
    hosted.tamper("UPDATE account_limits SET storage_megabytes = 3");
    assert_eq!(hosted.convert(GARDEN).await.status, 200);
    let mut last = 0;
    for _again in 0..=WRITE_PACE.burst {
        last = hosted.convert(MEADOW).await.status.as_u16();
    }
    assert_eq!(last, 429);
}

/// A dry run does not wait for its turn, so the text can be replaced while it is read. The answer is about one text, not about half of two.
#[tokio::test]
async fn a_dry_run_is_about_a_whole_text() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let gate = hosted.store.hold("get", When::Before);
    let dry = format!("{}?dry_run=true", to_files(GARDEN));
    let running = send(&hosted, request(&hosted.alice, &dry, None, &json!({})));
    gate.arrived().await;
    assert_eq!(hosted.put_text(GARDEN, &mixed()).await.status, 200);
    gate.open();
    let reply = running.await.unwrap();
    assert_eq!(reply.status(), 200);
    let bytes = axum::body::to_bytes(reply.into_body(), 1_000_000)
        .await
        .unwrap();
    let shown: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        shown["text_etag"],
        hosted.meta(GARDEN).await["text"]["etag"]
    );
    assert_eq!(shown["files"].as_array().unwrap().len(), 3);
    assert_eq!(shown["start_page"], true);
}

/// Whoever comes first gets the site, in both directions.
#[tokio::test]
async fn an_archive_and_a_conversion_do_not_meet() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let gate = hosted.store.hold("put", When::Before);
    let running = hosted.converting();
    gate.arrived().await;
    let late = hosted.app.send(archive(&hosted, "")).await;
    late.assert_problem(409, "conflict");
    gate.open();
    assert_eq!(running.await.unwrap().status(), 200);
    hosted.is_files("the conversion was first").await;

    // Now it takes one, and a text waits for nobody's files.
    let gate = hosted.store.hold("put", When::Before);
    let unpacking = send(&hosted, archive(&hosted, ""));
    gate.arrived().await;
    hosted
        .text_back(GARDEN, &notes("two"))
        .await
        .assert_problem(409, "conflict");
    hosted.keep_store().await;
    gate.open();
    assert_eq!(unpacking.await.unwrap().status(), 201);
    let meta = hosted.meta(GARDEN).await;
    assert_eq!(meta["version"]["state"], "draft");
    assert_eq!(meta.get("text"), None);
    assert_eq!(hosted.on_disk("garden/notes.md"), "one");
}

/// Nothing comes back for an account that is gone, whatever step the conversion is at.
#[tokio::test]
async fn the_account_goes_while_its_text_is_converted() {
    for operation in ["create", "put", "publish"] {
        let hosted = Hosted::new().await;
        hosted.text(GARDEN, "one").await;
        let secret = hosted.link(GARDEN).await;
        let gate = hosted.store.hold(operation, When::Before);
        let running = hosted.converting();
        gate.arrived().await;
        delete_own(&hosted.app, &hosted.alice).await;
        gate.open();
        let status = running.await.unwrap().status().as_u16();
        assert!([401, 404].contains(&status), "{operation}: {status}");
        hosted.keep_store().await;
        for table in ["sites", "site_drafts", "site_texts", "site_edit_links"] {
            let rows = hosted.number(&format!("SELECT count(*) FROM {table}"));
            assert_eq!(rows, 0, "{operation}: {table}");
        }
        assert_eq!(hosted.served(), [""; 0], "{operation}");
        assert_eq!(hosted.unserved(), [""; 0], "{operation}");
        let _said = hosted.refused(&secret).await;
    }
}
