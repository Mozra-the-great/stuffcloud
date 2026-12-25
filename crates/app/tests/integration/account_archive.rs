//! The copy of an account with the files of its sites (#49, ADR 0058), end to end: the archive as a client gets it, read by a
//! strict reader (`crates/core/tests/unzip`). What it has to hold:
//!
//! - the files of every site of the account, published and not, and no other file, whatever happens to the names meanwhile;
//! - the document always comes, and says plainly when files are missing and why;
//! - one site that cannot be read or does not come to rest does not stop the others;
//! - a copy that breaks off never ends well, and it ends with the session that asked for it;
//! - an account cannot have more than one at once, and the place is free only when the store is done.

use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request};
use axum::response::Response;
use serde_json::{Value, json};
use stuffcloud_app::account_data::{Piece, begin_for};
use stuffcloud_app::hosting::{CopyLimits, Hosting};
use stuffcloud_db::WriteContext;
use stuffcloud_storage::StorageError;

use crate::common::{Browser, EPOCH, TIMEOUTS, TestApp, csrf_headers};
use crate::hosted::{Fault, GARDEN, HOUR, Hosted, MEADOW, When, send};
use crate::unzip::{self, Archive};

const EXPORT: &str = "/api/v1/account/export";
const WITH_FILES: &str = "/api/v1/account/export?files=true";
const DOCUMENT: &str = "account.json";

/// Nobody else publishes for longer than a test may take, so an answer that never comes fails it.
const LONG: Duration = Duration::from_secs(20);

fn request(who: &Browser, path: &str) -> Request<Body> {
    let mut request = Request::post(path);
    for (name, value) in who.write_headers() {
        request = request.header(name, value);
    }
    request.body(Body::empty()).unwrap()
}

/// The whole answer, or `None` when it broke off.
async fn body(response: Response) -> Option<Vec<u8>> {
    assert_eq!(response.status(), 200);
    let read = axum::body::to_bytes(response.into_body(), usize::MAX);
    let read = tokio::time::timeout(LONG, read).await.unwrap();
    read.ok().map(|bytes| bytes.to_vec())
}

/// The copy of `who`, and the document in it.
async fn copy(app: &TestApp, who: &Browser) -> (Archive, Value) {
    let reply = app.send(request(who, WITH_FILES)).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.header("content-type"), Some("application/zip"));
    assert_eq!(
        reply.header("content-disposition"),
        Some("attachment; filename=\"stuffcloud-account.zip\"")
    );
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    opened(&reply.body)
}

fn opened(bytes: &[u8]) -> (Archive, Value) {
    let mut archive = unzip::read(bytes).unwrap();
    // It is the last one, because it says what the others are.
    assert_eq!(archive.order.last().unwrap(), DOCUMENT);
    let document = archive.files.remove(DOCUMENT).unwrap();
    (archive, serde_json::from_slice(&document).unwrap())
}

fn names(archive: &Archive) -> Vec<&str> {
    archive.files.keys().map(String::as_str).collect()
}

async fn publish(hosted: &Hosted, version: &str) {
    let path = format!("{version}/publish");
    let published = hosted.post(&path, Some(json!({}))).await;
    assert_eq!(published.status, 200, "{}", published.text());
}

/// Whether a copy of alice that a test let go on ends whole.
async fn ends_whole(running: tokio::task::JoinHandle<Response>) -> bool {
    body(running.await.unwrap()).await.is_some()
}

#[tokio::test]
async fn the_copy_has_the_files_of_every_site_and_of_nobody_else() {
    let hosted = Hosted::new().await;
    // Longer than a block of the archive and than what is read at once.
    let long: &'static [u8] = Box::leak(vec![b'l'; 200_000].into_boxed_slice());
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"<h1>garden</h1>").await;
    for (file, content) in [("img/long.txt", long), ("img/empty.txt", b"")] {
        assert_eq!(hosted.upload(&version, file, content).await.status, 201);
    }
    publish(&hosted, &version).await;
    let _next = hosted.version(GARDEN, b"<h1>next</h1>").await;
    // Never published.
    hosted.create(MEADOW).await;
    let _first = hosted.version(MEADOW, b"meadow").await;
    // Only a name.
    hosted.create("/api/v1/sites/example.org/bare").await;
    // Of somebody else.
    let theirs = "/api/v1/sites/example.org/theirs";
    let made = hosted.ask(
        &hosted.bob,
        Method::PUT,
        theirs,
        Some(json!({"visibility": "public"})),
    );
    assert_eq!(made.await.status, 201);

    let (archive, document) = copy(&hosted.app, &hosted.alice).await;
    assert_eq!(
        names(&archive),
        [
            "sites/garden.example.org/draft/index.html",
            "sites/garden.example.org/published/img/empty.txt",
            "sites/garden.example.org/published/img/long.txt",
            "sites/garden.example.org/published/index.html",
            "sites/meadow.example.org/draft/index.html",
        ]
    );
    let file = |name: &str| archive.files[name].as_slice();
    assert_eq!(
        file("sites/garden.example.org/draft/index.html"),
        b"<h1>next</h1>"
    );
    assert_eq!(
        file("sites/garden.example.org/published/index.html"),
        b"<h1>garden</h1>"
    );
    assert_eq!(
        file("sites/garden.example.org/published/img/long.txt"),
        long
    );
    assert_eq!(archive.comment, "");

    assert_eq!(document["profile"]["login"], "alice");
    assert_eq!(document["audit_log"][0]["action"], "user.exported");
    assert_eq!(
        document["site_files"],
        json!({
            "complete": true,
            "note": "No files of sites are missing: they are all in this archive, or there are none.",
        })
    );
    let sites = document["sites"].as_array().unwrap();
    let addresses: Vec<&str> = sites
        .iter()
        .map(|site| site["address"].as_str().unwrap())
        .collect();
    assert_eq!(
        addresses,
        [
            "garden.example.org",
            "meadow.example.org",
            "bare.example.org"
        ]
    );
    let inside = |folder: &str| json!({"folder": folder, "left_out": null});
    assert_eq!(
        sites[0]["files"],
        inside("sites/garden.example.org/published")
    );
    assert_eq!(
        sites[0]["draft"]["files"],
        inside("sites/garden.example.org/draft")
    );
    assert_eq!(sites[1]["files"], Value::Null);
    assert_eq!(
        sites[1]["draft"]["files"],
        inside("sites/meadow.example.org/draft")
    );
    assert_eq!(
        (&sites[2]["files"], &sites[2]["draft"]),
        (&Value::Null, &Value::Null)
    );

    // An account without sites has a copy as well.
    let (archive, document) = copy(&hosted.app, &hosted.root).await;
    assert_eq!(names(&archive), Vec::<&str>::new());
    assert_eq!(document["site_files"]["complete"], true);
}

/// Without the files, and where there is no store, the document comes all the same and says what is missing.
/// #503: a site whose row cannot be read must not keep its owner from the rest, and the copy says that it is missing.
#[tokio::test]
async fn a_site_that_cannot_be_read_is_left_out_and_named() {
    const MISSING: &str = "The server cannot read what it has stored about some sites, so they are NOT in this copy at all. unreadable_sites has their numbers; the operator of this instance can look at them.";
    const NOT_REQUESTED: &str = " The files of the sites are NOT in this copy. Ask for a copy with files=true to get them too.";
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    hosted.publish(MEADOW, b"two").await;
    hosted.tamper("UPDATE sites SET state = 'later' WHERE id = 1");
    let (archive, document) = copy(&hosted.app, &hosted.alice).await;
    assert_eq!(
        names(&archive),
        ["sites/meadow.example.org/published/index.html"]
    );
    assert_eq!(document["sites"].as_array().unwrap().len(), 1);
    assert_eq!(document["unreadable_sites"], json!([1]));
    let missing = json!({"complete": false, "note": MISSING});
    assert_eq!(document["site_files"], missing);
    // The web page reads the first line.
    assert_eq!(archive.comment, format!("left_out: unreadable\n{MISSING}"));

    let plain = || async {
        let reply = hosted.app.send(request(&hosted.alice, EXPORT)).await;
        reply.json()["site_files"].clone()
    };
    let both = json!({"complete": false, "note": format!("{MISSING}{NOT_REQUESTED}")});
    assert_eq!(plain().await, both);
    hosted.tamper("DELETE FROM sites WHERE id = 2");
    assert_eq!(plain().await, missing);
}

#[tokio::test]
async fn a_copy_without_the_files_says_so() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let _version = hosted.version(GARDEN, b"two").await;
    let check = |document: &Value, reason: &str, note: &str| {
        let left_out = json!({"folder": null, "left_out": reason});
        assert_eq!(document["sites"][0]["files"], left_out);
        assert_eq!(document["sites"][0]["draft"]["files"], left_out);
        assert_eq!(
            document["site_files"],
            json!({"complete": false, "note": note})
        );
    };
    let _setup = hosted.store.calls();
    for path in [EXPORT, "/api/v1/account/export?files=false"] {
        let plain = hosted.app.send(request(&hosted.alice, path)).await;
        assert_eq!(plain.header("content-type"), Some("application/json"));
        check(
            &plain.json(),
            "not_requested",
            "The files of the sites are NOT in this copy. Ask for a copy with files=true to get them too.",
        );
    }
    // The operator makes one on the host.
    let ctx = WriteContext {
        now: EPOCH,
        actor: None,
        dry_run: false,
    };
    let mut pieces = begin_for(&hosted.app.db, "alice", &ctx).unwrap();
    let mut text = String::new();
    while let Piece::Text(piece) = pieces.next_piece(&hosted.app.db).unwrap() {
        text.push_str(&piece);
    }
    check(
        &serde_json::from_str(&text).unwrap(),
        "host_command",
        "The files of the sites are NOT in this copy, because the command on the host does not read them. The operator finds them in the directory of the sites.",
    );
    // Nobody who has no files is told that some are missing.
    let none = hosted.app.send(request(&hosted.bob, EXPORT)).await;
    assert_eq!(none.json()["site_files"]["complete"], true);
    assert_eq!(hosted.store.calls(), Vec::<&str>::new());

    let Hosted {
        app, store, alice, ..
    } = hosted;
    drop(store);
    let dir = app.sites_dir();
    let mut app = app;
    for (hosting, reason, note) in [
        (
            Hosting::new(Some(dir)),
            "storage_unavailable",
            "The files of the sites are NOT in this copy, because their storage was not available. Ask for another copy later.",
        ),
        (
            Hosting::new(None),
            "hosting_off",
            "The files of the sites are NOT in this copy, because this instance has switched hosting off. Ask its operator for them.",
        ),
    ] {
        app = app.started_again().hosting(hosting);
        let (archive, document) = copy(&app, &alice).await;
        assert_eq!(names(&archive), Vec::<&str>::new());
        check(&document, reason, note);
        assert_eq!(archive.comment, format!("left_out: {reason}\n{note}"));
    }
}

#[tokio::test]
async fn a_query_that_is_none_is_refused() {
    let hosted = Hosted::new().await;
    for query in ["files=zip", "file=true", "files=true&files=true"] {
        let path = format!("{EXPORT}?{query}");
        let refused = hosted.app.send(request(&hosted.alice, &path)).await;
        refused.assert_problem(400, "bad-request");
    }
    // A dry run hands the files out too, so it is in the audit log.
    let path = format!("{WITH_FILES}&dry_run=true");
    let reply = hosted.app.send(request(&hosted.alice, &path)).await;
    let (_archive, document) = opened(&reply.body);
    assert_eq!(document["audit_log"][0]["action"], "user.exported");
}

/// What the document says when some files are missing.
const SOME: &str =
    "Some files of the sites are NOT in this copy. left_out says at each site which ones and why.";

/// The files of a site are gone from the store: the rest comes, and the document says what is missing.
#[tokio::test]
async fn files_that_were_lost_are_named() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    hosted.publish(MEADOW, b"two").await;
    let version = hosted.version(MEADOW, b"three").await;
    std::fs::remove_dir_all(hosted.app.sites_dir().join("example.org/garden")).unwrap();
    let id = version.rsplit('/').next().unwrap();
    let draft = hosted.app.sites_dir().join(".work/drafts").join(id);
    std::fs::remove_dir_all(draft).unwrap();
    let (archive, document) = copy(&hosted.app, &hosted.alice).await;
    assert_eq!(
        names(&archive),
        ["sites/meadow.example.org/published/index.html"]
    );
    let (garden, meadow) = (&document["sites"][0], &document["sites"][1]);
    assert_eq!(garden["files"]["left_out"], "lost");
    assert_eq!(meadow["files"]["left_out"], Value::Null);
    assert_eq!(meadow["draft"]["files"]["left_out"], "lost");
    assert_eq!(
        document["site_files"],
        json!({"complete": false, "note": SOME})
    );
    assert_eq!(archive.comment, format!("left_out: lost\n{SOME}"));
}

/// The directory of the archive is in memory, so it has a limit. A version that does not fit is left out as a whole.
#[tokio::test]
async fn a_version_with_too_many_files_is_left_out() {
    // One line of the directory for the published file, and room for the longest lines of three files of the version.
    let published = 46 + "sites/meadow.example.org/published/index.html".len();
    let longest = |file: &str| 46 + 28 + "sites/meadow.example.org/draft/".len() + file.len();
    let fits = published + longest("index.html") + longest("a.html") + longest("b.html");
    for (directory_bytes, left_out) in [(fits, Value::Null), (fits - 1, json!("too_many"))] {
        let hosted = Hosted::with_copies(CopyLimits {
            directory_bytes,
            ..CopyLimits::default()
        })
        .await;
        hosted.publish(MEADOW, b"two").await;
        let version = hosted.version(MEADOW, b"three").await;
        for file in ["a.html", "b.html"] {
            assert_eq!(hosted.upload(&version, file, b"x").await.status, 201);
        }
        let (archive, document) = copy(&hosted.app, &hosted.alice).await;
        let whole = left_out.is_null();
        assert_eq!(archive.files.len(), if whole { 4 } else { 1 });
        assert_eq!(document["sites"][0]["draft"]["files"]["left_out"], left_out);
        assert_eq!(document["site_files"]["complete"], whole);
        let comment = format!("left_out: too_many\n{SOME}");
        assert_eq!(archive.comment, if whole { "" } else { &comment });
    }
}

/// A site whose files cannot be listed does not stop the others: nothing of it was sent yet (M1 of the review of #49).
#[tokio::test]
async fn a_site_that_cannot_be_listed_is_left_out() {
    let foreign: fn() -> StorageError = || StorageError::Foreign {
        path: "garden/index.html".to_owned(),
    };
    for fault in [Fault::Broken(When::Before), Fault::Instead(foreign)] {
        let hosted = Hosted::new().await;
        hosted.publish(GARDEN, b"one").await;
        hosted.publish(MEADOW, b"two").await;
        hosted.store.fail("list", fault);
        let (archive, document) = copy(&hosted.app, &hosted.alice).await;
        assert_eq!(
            names(&archive),
            ["sites/meadow.example.org/published/index.html"]
        );
        let left_out = json!({"folder": null, "left_out": "unreadable"});
        assert_eq!(document["sites"][0]["files"], left_out);
        assert_eq!(document["sites"][1]["files"]["left_out"], Value::Null);
        assert_eq!(
            document["site_files"],
            json!({"complete": false, "note": SOME})
        );
        assert_eq!(archive.comment, format!("left_out: unreadable\n{SOME}"));
        let log = hosted.log.text();
        assert!(log.contains("copying an account"), "{log}");
        for private in ["garden", "index.html", "secret/path"] {
            assert!(!log.contains(private), "{private}");
        }
    }
}

/// So for one whose version never finishes going online: every repair fails as well.
#[tokio::test]
async fn a_site_that_stays_in_a_publish_is_left_out() {
    let hosted = Hosted::with_copies(CopyLimits {
        pause: Duration::from_millis(1),
        ..CopyLimits::default()
    })
    .await;
    hosted.publish(GARDEN, b"one").await;
    hosted.publish(MEADOW, b"two").await;
    let version = hosted.version(GARDEN, b"three").await;
    hosted.store.fail("publish", Fault::Broken(When::Before));
    let failed = hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await;
    failed.assert_problem(503, "storage-unavailable");
    let line = "the copy of an account goes on without the files of a site";
    assert_eq!(hosted.logged(line), 0);
    let (archive, document) = copy(&hosted.app, &hosted.alice).await;
    assert_eq!(
        names(&archive),
        ["sites/meadow.example.org/published/index.html"]
    );
    let garden = &document["sites"][0];
    assert_eq!(garden["files"]["left_out"], "unreadable");
    assert_eq!(garden["draft"]["files"]["left_out"], "unreadable");
    assert_eq!(archive.comment, format!("left_out: unreadable\n{SOME}"));
    assert_eq!(hosted.logged(line), 1);
    assert!(hosted.log.text().contains("publishing=true"));
    // Once the publish is repaired the files are there again.
    hosted.keep_store().await;
    let (archive, document) = copy(&hosted.app, &hosted.alice).await;
    assert_eq!(archive.files.len(), 2);
    assert_eq!(document["site_files"]["complete"], true);
}

/// The memory is one for all copies. Who comes while others have it gets the rest and the reason, and it is there again
/// afterwards (M2 of the review of #49).
#[tokio::test]
async fn copies_share_one_memory() {
    let mut hosted = Hosted::with_copies(CopyLimits {
        memory_bytes: 1000,
        ..CopyLimits::default()
    })
    .await;
    let long = "a".repeat(150);
    // Each of the two has a file with a long name.
    for site in [GARDEN, MEADOW] {
        hosted.create(site).await;
        let version = hosted.version(site, b"one").await;
        assert_eq!(hosted.upload(&version, &long, b"x").await.status, 201);
        std::mem::swap(&mut hosted.alice, &mut hosted.bob);
    }

    let gate = hosted.store.hold("get", When::Before);
    let running = send(&hosted, request(&hosted.alice, WITH_FILES));
    gate.arrived().await;
    let (archive, document) = copy(&hosted.app, &hosted.bob).await;
    assert_eq!(names(&archive), Vec::<&str>::new());
    assert_eq!(document["sites"][0]["draft"]["files"]["left_out"], "busy");
    assert_eq!(archive.comment, format!("left_out: busy\n{SOME}"));
    gate.open();
    assert!(ends_whole(running).await);
    let (archive, document) = copy(&hosted.app, &hosted.bob).await;
    assert_eq!(archive.files.len(), 2);
    assert_eq!(document["site_files"]["complete"], true);
}

/// A file cannot be read any more, or one that was listed is gone: the transfer breaks. The log says that the store failed,
/// without a name.
#[tokio::test]
async fn a_copy_whose_files_cannot_be_read_breaks_off() {
    let gone: fn() -> StorageError = || StorageError::FileNotFound;
    for (operation, fault) in [
        ("get", Fault::Broken(When::After)),
        ("get", Fault::Instead(gone)),
    ] {
        let hosted = Hosted::new().await;
        hosted.publish(GARDEN, b"one").await;
        hosted.store.fail(operation, fault);
        let running = send(&hosted, request(&hosted.alice, WITH_FILES));
        assert!(!ends_whole(running).await);
        let log = hosted.log.text();
        assert!(log.contains("copying an account"), "{log}");
        for private in ["garden", "index.html", "secret/path"] {
            assert!(!log.contains(private), "{private}");
        }
        // Nothing holds up the next one.
        let (archive, _document) = copy(&hosted.app, &hosted.alice).await;
        assert_eq!(archive.files.len(), 1);
    }
}

/// The archive would be a whole one, with a file that lacks its end, or whose end nobody expected.
#[tokio::test]
async fn a_file_with_another_size_than_before_breaks_the_copy_off() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    for wrong_by in [1, -1, -3] {
        hosted.store.wrong_size(wrong_by);
        let running = send(&hosted, request(&hosted.alice, WITH_FILES));
        assert!(!ends_whole(running).await, "{wrong_by}");
    }
    let (archive, _document) = copy(&hosted.app, &hosted.alice).await;
    assert_eq!(archive.files.len(), 1);
}

/// What somebody does while the files are sent. The copy waits right before it opens the first file.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Meanwhile {
    SiteDeleted,
    NameTaken,
    NewVersion,
    LoggedOut,
    LoggedOutEverywhere,
    PasswordReset,
    Disabled,
    AccountDeleted,
    /// The session was not used for too long. A copy is no use of it.
    Idle,
}

/// Ends the session of alice.
async fn end_session(hosted: &Hosted, meanwhile: Meanwhile) {
    match meanwhile {
        Meanwhile::LoggedOut | Meanwhile::LoggedOutEverywhere => {
            let path = if meanwhile == Meanwhile::LoggedOut {
                "/api/v1/auth/session"
            } else {
                "/api/v1/auth/sessions"
            };
            let out = hosted.ask(&hosted.alice, Method::DELETE, path, None);
            assert!(out.await.status.is_success());
        }
        Meanwhile::PasswordReset => {
            let path = "/api/v1/admin/users/alice/password-reset";
            let link = hosted.ask(&hosted.root, Method::POST, path, None).await;
            assert_eq!(link.status, 201, "{}", link.text());
            let token = link.json()["token"].clone();
            let body = json!({"token": token, "password": "a brand new passphrase"});
            let headers = csrf_headers();
            let reset = "/api/v1/auth/password-reset";
            let done = hosted.app.call(Method::POST, reset, &headers, Some(&body));
            assert!(done.await.status.is_success());
        }
        Meanwhile::Disabled => hosted.app.disable("alice"),
        Meanwhile::AccountDeleted => {
            let path = "/api/v1/admin/users/alice";
            let deleted = hosted.ask(&hosted.root, Method::DELETE, path, None);
            assert_eq!(deleted.await.status, 200);
        }
        Meanwhile::Idle => hosted.app.clock.advance(TIMEOUTS.idle_ms),
        Meanwhile::SiteDeleted | Meanwhile::NameTaken | Meanwhile::NewVersion => {
            panic!("the session goes on")
        }
    }
}

/// The files belong together and to the account, or the copy breaks off. Above all nobody gets a file of whoever has the
/// name now.
#[tokio::test]
async fn a_site_that_changes_while_it_is_sent_breaks_the_copy() {
    for meanwhile in [
        Meanwhile::SiteDeleted,
        Meanwhile::NameTaken,
        Meanwhile::NewVersion,
        Meanwhile::LoggedOut,
        Meanwhile::LoggedOutEverywhere,
        Meanwhile::PasswordReset,
        Meanwhile::Disabled,
        Meanwhile::AccountDeleted,
        Meanwhile::Idle,
    ] {
        let hosted = Hosted::new().await;
        hosted.publish(GARDEN, b"one").await;
        let gate = hosted.store.hold("get", When::Before);
        let running = send(&hosted, request(&hosted.alice, WITH_FILES));
        gate.arrived().await;
        match meanwhile {
            Meanwhile::SiteDeleted | Meanwhile::NameTaken => {
                let deleted = hosted.ask(&hosted.alice, Method::DELETE, GARDEN, None);
                assert_eq!(deleted.await.status, 200);
            }
            Meanwhile::NewVersion => {
                hosted.app.clock.advance(1);
                let version = hosted.version(GARDEN, b"two").await;
                publish(&hosted, &version).await;
            }
            ended => end_session(&hosted, ended).await,
        }
        if meanwhile == Meanwhile::NameTaken {
            hosted.keep_store().await;
            let mut hosted_by_bob = hosted;
            std::mem::swap(&mut hosted_by_bob.alice, &mut hosted_by_bob.bob);
            hosted_by_bob.publish(GARDEN, b"of bob").await;
            assert_eq!(hosted_by_bob.served(), ["example.org/garden/index.html"]);
        }
        gate.open();
        let response = running.await.unwrap();
        assert_eq!(response.status(), 200);
        let mut stream = response.into_body().into_data_stream();
        let mut arrived = Vec::new();
        let broke = loop {
            match next(&mut stream).await {
                Some(Ok(piece)) => arrived.extend_from_slice(&piece),
                Some(Err(_broken)) => break true,
                None => break false,
            }
        };
        assert!(broke, "{meanwhile:?}");
        // Not even its first byte was sent.
        assert_eq!(arrived, b"", "{meanwhile:?}");
    }
}

async fn next(
    stream: &mut axum::body::BodyDataStream,
) -> Option<Result<axum::body::Bytes, axum::Error>> {
    let next = std::future::poll_fn(|cx| {
        futures_core::Stream::poll_next(std::pin::Pin::new(&mut *stream), cx)
    });
    tokio::time::timeout(LONG, next).await.unwrap()
}

/// A step-up in another tab gives the session a new token, and it is the same session (L3 of the review of #49).
#[tokio::test]
async fn a_step_up_does_not_end_the_copy() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let password = "alice's long passphrase";
    let hash = hosted.app.state.accounts().passwords().hash(password);
    let hash = hash.await.unwrap();
    let keep = Some(hosted.alice.session.id);
    let set = hosted
        .app
        .db
        .set_password(hosted.alice.session.user.id, &hash, keep, EPOCH);
    let _set = set.unwrap();
    let gate = hosted.store.hold("get", When::Before);
    let running = send(&hosted, request(&hosted.alice, WITH_FILES));
    gate.arrived().await;
    let body = Some(json!({"password": password}));
    let stepped = hosted
        .ask(&hosted.alice, Method::POST, "/api/v1/auth/step-up", body)
        .await;
    assert_eq!(stepped.status, 200, "{}", stepped.text());
    // The old token is worth nothing any more.
    let old = hosted.get("/api/v1/account/passkeys").await;
    assert_eq!(old.status, 401);
    gate.open();
    assert!(ends_whole(running).await);
}

/// A session that ends stops the copy in the middle of a file and before the document, not only between two files (L2 of
/// the review of #49).
#[tokio::test]
async fn a_copy_ends_with_the_session_also_within_a_file() {
    let megabytes = |count: usize| count * 1024 * 1024;
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"one").await;
    let large: &'static [u8] = Box::leak(vec![b'l'; megabytes(9)].into_boxed_slice());
    assert_eq!(hosted.upload(&version, "a.bin", large).await.status, 201);
    // Root has no sites, so all of its copy is the document.
    for (who, most) in [(&hosted.alice, megabytes(5)), (&hosted.root, megabytes(1))] {
        let response = send(&hosted, request(who, WITH_FILES)).await.unwrap();
        let mut stream = response.into_body().into_data_stream();
        let mut arrived = 0;
        if most > megabytes(1) {
            // The file is on its way.
            while arrived < 70_000 {
                arrived += next(&mut stream).await.unwrap().unwrap().len();
            }
        }
        let path = "/api/v1/auth/session";
        let out = hosted.ask(who, Method::DELETE, path, None);
        assert!(out.await.status.is_success());
        let broke = loop {
            match next(&mut stream).await {
                Some(Ok(piece)) => arrived += piece.len(),
                Some(Err(_broken)) => break true,
                None => break false,
            }
        };
        assert!(broke && arrived < most, "{broke} {arrived}");
    }
}

/// What changes before the first file of a site is sent does no harm: the copy looks again.
#[tokio::test]
async fn a_site_that_changes_before_its_turn_is_taken_as_it_is_then() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    hosted.publish(MEADOW, b"two").await;
    hosted
        .publish("/api/v1/sites/example.org/over", b"three")
        .await;
    // While the first site is listed it gets a new version, one is changed, and one is deleted.
    let gate = hosted.store.hold("list", When::After);
    let running = send(&hosted, request(&hosted.alice, WITH_FILES));
    gate.arrived().await;
    for site in [GARDEN, MEADOW] {
        let version = hosted.version(site, b"new").await;
        publish(&hosted, &version).await;
    }
    let over = "/api/v1/sites/example.org/over";
    let deleted = hosted.ask(&hosted.alice, Method::DELETE, over, None);
    assert_eq!(deleted.await.status, 200);
    gate.open();
    let (archive, document) = opened(&body(running.await.unwrap()).await.unwrap());
    assert_eq!(
        archive.files.values().collect::<Vec<_>>(),
        [&b"new".to_vec(), &b"new".to_vec()]
    );
    assert_eq!(document["sites"].as_array().unwrap().len(), 2);
    assert_eq!(document["site_files"]["complete"], true);
}

/// While a version goes online its files are in one place or in the other, so the copy waits until that is over.
#[tokio::test]
async fn a_copy_waits_for_a_publish() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.version(GARDEN, b"two").await;
    let gate = hosted.store.hold("publish", When::After);
    let mut publish = request(&hosted.alice, &format!("{version}/publish"));
    *publish.body_mut() = Body::from("{}");
    let json = "application/json".parse().unwrap();
    let _none = publish.headers_mut().insert("content-type", json);
    let publishing = send(&hosted, publish);
    gate.arrived().await;
    let _before = hosted.store.calls();
    let running = send(&hosted, request(&hosted.alice, WITH_FILES));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(hosted.store.calls(), Vec::<&str>::new());
    gate.open();
    assert_eq!(publishing.await.unwrap().status(), 200);
    let (archive, _document) = opened(&body(running.await.unwrap()).await.unwrap());
    assert_eq!(archive.files.values().collect::<Vec<_>>(), [b"two"]);
    assert_eq!(
        names(&archive),
        ["sites/garden.example.org/published/index.html"]
    );
}

/// A copy of an account is one at a time, and there are few in all. The place is that of the work: a client that goes away
/// while the store hangs does not make room for the next one.
#[tokio::test]
async fn copies_with_files_have_places() {
    let hosted = Hosted::with_copies(CopyLimits {
        total: 2,
        ..CopyLimits::default()
    })
    .await;
    hosted.publish(GARDEN, b"one").await;
    let gate = hosted.store.hold("list", When::Before);
    let running = send(&hosted, request(&hosted.alice, WITH_FILES));
    gate.arrived().await;
    drop(running.await.unwrap());
    // More often than an account may ask in an hour: who has to wait for a place has not used up an attempt.
    for _ in 0..8 {
        let second = hosted.app.send(request(&hosted.alice, WITH_FILES)).await;
        let detail = second.problem(429, "too-many-requests")["detail"].clone();
        assert!(
            detail
                .as_str()
                .unwrap()
                .starts_with("1 copies with files of this account"),
            "{detail}"
        );
    }
    // The document alone needs no place.
    let plain = hosted.app.send(request(&hosted.alice, EXPORT)).await;
    assert_eq!(plain.status, 200);
    // One of somebody else fits, and no third.
    let made = hosted.ask(
        &hosted.bob,
        Method::PUT,
        MEADOW,
        Some(json!({"visibility": "public"})),
    );
    assert_eq!(made.await.status, 201);
    let versions = format!("{MEADOW}/versions");
    let start = hosted.ask(&hosted.bob, Method::POST, &versions, None);
    assert_eq!(start.await.status, 201);
    let other = hosted.store.hold("list", When::Before);
    let theirs = send(&hosted, request(&hosted.bob, WITH_FILES));
    other.arrived().await;
    let third = hosted.app.send(request(&hosted.root, WITH_FILES)).await;
    third.assert_problem(429, "too-many-requests");
    other.open();
    assert!(ends_whole(theirs).await);

    gate.open();
    let mut whole = None;
    for _ in 0..1000 {
        let reply = hosted.app.send(request(&hosted.alice, WITH_FILES)).await;
        if reply.status == 200 {
            whole = Some(opened(&reply.body));
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(whole.unwrap().0.files.len(), 1);
}

/// A client that takes nothing, or too little, does not keep its place, and has no whole copy.
#[tokio::test]
async fn a_client_that_is_too_slow_loses_its_place() {
    let stalled = CopyLimits {
        stalled: Duration::from_millis(50),
        ..CopyLimits::default()
    };
    let crawling = CopyLimits {
        grace: Duration::ZERO,
        bytes_per_second: u64::MAX,
        ..CopyLimits::default()
    };
    for limits in [stalled, crawling] {
        let hosted = Hosted::with_copies(limits).await;
        hosted.publish(GARDEN, b"one").await;
        let response = send(&hosted, request(&hosted.alice, WITH_FILES))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        // The place is free again.
        let next = send(&hosted, request(&hosted.alice, WITH_FILES));
        assert_eq!(next.await.unwrap().status(), 200);
        assert!(body(response).await.is_none());
    }
}

/// The copy shares the limit of copies with the document alone.
#[tokio::test]
async fn copies_with_files_count_as_copies() {
    let mut hosted = Hosted::new().await;
    for path in [WITH_FILES, EXPORT, WITH_FILES, EXPORT, WITH_FILES, EXPORT] {
        assert_eq!(
            hosted.app.send(request(&hosted.alice, path)).await.status,
            200
        );
    }
    let refused = hosted.app.send(request(&hosted.alice, WITH_FILES)).await;
    refused.assert_problem(429, "too-many-requests");
    // The place it had for a moment is free.
    hosted.app.clock.advance(HOUR / 4);
    hosted.logins_again();
    let (_archive, _document) = copy(&hosted.app, &hosted.alice).await;
}
