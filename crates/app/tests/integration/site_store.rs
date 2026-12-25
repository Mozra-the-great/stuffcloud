//! What becomes of a hosted site when something goes wrong halfway (H-05, ADR 0057): the process dies, the client goes
//! away, the disk fails, or two things happen at once. The store is the real one, with a fault where a test wants it.

use std::num::NonZeroU32;
use std::time::Duration;

use axum::body::Body;
use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::hosting::{Hosting, Store, UploadLimits};
use stuffcloud_app::site_work::{keep_store, keep_time, open_store, take_into_use};
use stuffcloud_db::Database;
use stuffcloud_storage::{DraftId, FsStorage, StorageBackend, StorageError};
use tokio::io::AsyncWriteExt;

use crate::common::{Policy, Reply, TestApp};
use crate::hosted::{
    DAY, Fault, Flaky, GARDEN, HOUR, Hosted, Log, MEADOW, Piece, Script, When, eventually, killed,
    open_zone, put_zone, runtime, send,
};

fn publish_request(hosted: &Hosted, version: &str) -> axum::http::Request<Body> {
    let mut request = axum::http::Request::post(format!("{version}/publish"));
    for (name, value) in hosted.alice.write_headers() {
        request = request.header(name, value);
    }
    request
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap()
}

async fn publish(hosted: &Hosted, version: &str) -> Reply {
    hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await
}

async fn meta(hosted: &Hosted, site: &str) -> Value {
    hosted.get(site).await.json()["meta"].clone()
}

/// ADR 0056: killed at every step, a publish has happened or not; the next start finishes one that had begun, and what was
/// served before stays until then.
#[test]
fn a_publish_survives_a_kill_at_every_step() {
    for (operation, when, begun) in [
        ("usage", When::Before, false),
        ("usage", When::After, false),
        ("publish", When::Before, true),
        ("publish", When::After, true),
    ] {
        let step = format!("{operation} {when:?}");
        let (hosted, version) = killed(async {
            let hosted = Hosted::new().await;
            hosted.publish(GARDEN, b"one").await;
            let version = hosted.version(GARDEN, b"second").await;
            let gate = hosted.store.hold(operation, when);
            let _running = send(&hosted, publish_request(&hosted, &version));
            gate.arrived().await;
            (hosted, version)
        });
        runtime().block_on(async {
            let hosted = hosted.restarted().await;
            let state = meta(&hosted, GARDEN).await["version"]["state"].clone();
            assert_eq!(state, if begun { "publishing" } else { "draft" }, "{step}");
            assert_eq!(hosted.served(), ["example.org/garden/index.html"], "{step}");
            hosted.keep_store().await;
            if !begun {
                assert_eq!(publish(&hosted, &version).await.status, 200, "{step}");
            }
            let meta = meta(&hosted, GARDEN).await;
            assert_eq!(meta["state"], "published", "{step}");
            // Whoever asked for it did it, also when the app finishes it after a restart.
            let alice = format!("user:{}/session", hosted.alice.session.user.id);
            assert_eq!(
                hosted.actors("site.published"),
                [&*alice, &*alice],
                "{step}"
            );
            assert_eq!(meta["usage"]["bytes"], 6, "{step}");
            assert_eq!(meta.get("version"), None, "{step}");
            assert_eq!(hosted.unserved(), Vec::<String>::new(), "{step}");
            assert_eq!(hosted.counted(), 6, "{step}");
        });
    }
}

/// The same for the files of a deleted site. Nobody gets the name before they are gone.
#[test]
fn a_deletion_survives_a_kill_at_every_step() {
    for (operation, when) in [
        ("discard", When::Before),
        ("discard", When::After),
        ("remove", When::Before),
        ("remove", When::After),
    ] {
        let step = format!("{operation} {when:?}");
        let hosted = killed(async {
            let hosted = Hosted::new().await;
            hosted.publish(GARDEN, b"one").await;
            let _version = hosted.version(GARDEN, b"two").await;
            let gate = hosted.store.hold(operation, when);
            let deleted = hosted
                .ask(&hosted.alice, Method::DELETE, GARDEN, None)
                .await;
            assert_eq!(deleted.status, 200);
            let state = hosted.app.state.clone();
            let _running =
                tokio::spawn(async move { keep_store(&state, false, &mut Vec::new()).await });
            gate.arrived().await;
            hosted
        });
        runtime().block_on(async {
            let hosted = hosted.restarted().await;
            let wanted = Some(json!({"visibility": "internal"}));
            let taken = hosted
                .ask(&hosted.bob, Method::PUT, GARDEN, wanted.clone())
                .await;
            taken.assert_problem(409, "name-taken");
            hosted.keep_store().await;
            assert_eq!(hosted.served(), Vec::<String>::new(), "{step}");
            assert_eq!(hosted.unserved(), Vec::<String>::new(), "{step}");
            let free = hosted.ask(&hosted.bob, Method::PUT, GARDEN, wanted).await;
            assert_eq!(free.status, 201, "{step}: {}", free.text());
        });
    }
}

/// And for what comes before a publish. A version that has no files yet is dropped, a file is there whole or not at all, and
/// what the database counts is what the store has.
#[test]
fn a_version_survives_a_kill_at_every_step() {
    for (operation, when, versions, bytes) in [
        ("create", When::Before, 0, 0),
        ("create", When::After, 1, 0),
        ("put", When::Before, 1, 3),
        ("put", When::After, 1, 6),
        ("delete", When::Before, 1, 3),
        ("delete", When::After, 1, 0),
    ] {
        let step = format!("{operation} {when:?}");
        let hosted = killed(async {
            let hosted = Hosted::new().await;
            hosted.create(GARDEN).await;
            let start = operation == "create";
            let version = if start {
                String::new()
            } else {
                hosted.version(GARDEN, b"one").await
            };
            let gate = hosted.store.hold(operation, when);
            let file = format!("{version}/files/index.html");
            let mut request =
                Hosted::upload_request(&hosted.alice, &file, Some("6"), Body::from("second"));
            if start {
                *request.uri_mut() = format!("{GARDEN}/versions").parse().unwrap();
                *request.method_mut() = Method::POST;
            } else if operation == "delete" {
                *request.method_mut() = Method::DELETE;
            }
            let _running = send(&hosted, request);
            gate.arrived().await;
            hosted
        });
        runtime().block_on(async {
            let hosted = hosted.restarted().await;
            hosted.keep_store().await;
            let there = hosted.number("SELECT count(*) FROM site_drafts");
            assert_eq!(there, versions, "{step}");
            assert_eq!(hosted.counted(), bytes, "{step}");
            let in_store = hosted.store.drafts().await.unwrap().len();
            assert_eq!(i64::try_from(in_store).unwrap(), versions, "{step}");
        });
    }
}

/// The disk fails instead: the same repairs without a restart.
#[tokio::test]
async fn a_publish_on_a_broken_disk_is_repeated() {
    for when in [When::Before, When::After] {
        let hosted = Hosted::new().await;
        hosted.create(GARDEN).await;
        let version = hosted.version(GARDEN, b"one").await;
        hosted.store.fail("publish", Fault::Broken(when));
        let failed = publish(&hosted, &version).await;
        failed.assert_problem(503, "storage-unavailable");
        assert!(failed.text().contains("repeats it"), "{}", failed.text());
        assert!(!failed.text().contains("/secret/path"), "{}", failed.text());
        assert_eq!(
            meta(&hosted, GARDEN).await["version"]["state"],
            "publishing"
        );
        // Until then nothing goes in or out, and nobody publishes a second time.
        hosted
            .upload(&version, "a.html", b"x")
            .await
            .assert_problem(409, "conflict");
        let file = format!("{version}/files/index.html");
        let removed = hosted.ask(&hosted.alice, Method::DELETE, &file, None).await;
        removed.assert_problem(409, "conflict");
        publish(&hosted, &version)
            .await
            .assert_problem(409, "conflict");
        hosted.keep_store().await;
        assert_eq!(meta(&hosted, GARDEN).await["state"], "published");
        assert_eq!(hosted.routes().len(), 1);
    }
}

/// What the store refuses for good ends the publish: the old version stays online, the new one can be changed.
#[tokio::test]
async fn a_publish_that_cannot_work_is_given_up() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.version(GARDEN, b"second").await;
    let refusals: [fn() -> StorageError; 3] = [
        || StorageError::Foreign {
            path: "x".to_owned(),
        },
        || StorageError::Missing {
            path: "x".to_owned(),
        },
        || StorageError::Collision {
            existing: "x".to_owned(),
        },
    ];
    for refusal in refusals {
        hosted.store.fail("publish", Fault::Instead(refusal));
        let failed = publish(&hosted, &version).await;
        assert!(
            [409, 503].contains(&failed.status.as_u16()),
            "{}",
            failed.text()
        );
        let meta = meta(&hosted, GARDEN).await;
        assert_eq!(
            (&meta["state"], &meta["version"]["state"]),
            (&json!("published"), &json!("draft"))
        );
    }
    // A full disk may be empty a minute later.
    hosted
        .store
        .fail("publish", Fault::Instead(|| StorageError::Full));
    publish(&hosted, &version)
        .await
        .assert_problem(503, "storage-unavailable");
    assert_eq!(
        meta(&hosted, GARDEN).await["version"]["state"],
        "publishing"
    );
    hosted.keep_store().await;
    assert_eq!(meta(&hosted, GARDEN).await["usage"]["bytes"], 6);
}

/// T2: a version whose files are gone never counts as published.
#[tokio::test]
async fn a_version_without_files_in_the_store_is_not_published() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.version(GARDEN, b"second").await;
    let draft = DraftId::parse(version.rsplit('/').next().unwrap()).unwrap();
    hosted.store.discard(&draft).await.unwrap();
    let _setup = hosted.store.calls();
    publish(&hosted, &version)
        .await
        .assert_problem(409, "conflict");
    assert_eq!(hosted.store.calls(), ["usage"]);
    let meta = meta(&hosted, GARDEN).await;
    assert_eq!(
        (&meta["usage"]["bytes"], &meta["version"]["state"]),
        (&json!(3), &json!("draft"))
    );
}

/// Files that were lost while the version was being published: it is dropped, and the site can start again.
#[tokio::test]
async fn a_publish_whose_files_were_lost_is_dropped() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"one").await;
    hosted.store.fail("publish", Fault::Broken(When::Before));
    publish(&hosted, &version)
        .await
        .assert_problem(503, "storage-unavailable");
    let draft = DraftId::parse(version.rsplit('/').next().unwrap()).unwrap();
    hosted.store.discard(&draft).await.unwrap();
    hosted.keep_store().await;
    let meta = meta(&hosted, GARDEN).await;
    assert_eq!(
        (&meta["state"], meta.get("version")),
        (&json!("draft"), None)
    );
    let _version = hosted.version(GARDEN, b"two").await;
}

/// T3: of a request and the store keeper only one publishes; and it finishes for a client that has gone, and for one who
/// logged out meanwhile.
#[tokio::test]
async fn a_publish_goes_on_without_its_request() {
    for logs_out in [false, true] {
        let hosted = Hosted::new().await;
        hosted.create(GARDEN).await;
        let version = hosted.version(GARDEN, b"one").await;
        let _setup = hosted.store.calls();
        let gate = hosted.store.hold("publish", When::Before);
        let running = send(&hosted, publish_request(&hosted, &version));
        gate.arrived().await;
        keep_store(&hosted.app.state, false, &mut Vec::new())
            .await
            .unwrap();
        publish(&hosted, &version)
            .await
            .assert_problem(409, "conflict");
        assert_eq!(hosted.store.calls(), ["usage", "stat", "publish"]);
        if logs_out {
            hosted.app.sql("DELETE FROM sessions");
            gate.open();
            assert_eq!(running.await.unwrap().status(), 200);
        } else {
            running.abort();
            assert!(running.await.unwrap_err().is_cancelled());
            gate.open();
        }
        eventually(|| hosted.routes().len() == 1).await;
        assert_eq!(hosted.number("SELECT count(*) FROM site_drafts"), 0);
    }
}

/// T3: the publish is noted although the web server was not told; that is a failure of the route, which the app repairs, and
/// not of the publish.
#[tokio::test]
async fn a_publish_whose_route_fails_is_not_taken_back() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"one").await;
    let routes = hosted.app.routes_dir();
    std::fs::remove_dir_all(&routes).unwrap();
    std::fs::write(&routes, "no directory").unwrap();
    let answer = publish(&hosted, &version).await;
    assert!(!answer.status.is_client_error(), "{}", answer.text());
    let meta = meta(&hosted, GARDEN).await;
    assert_eq!(
        (&meta["state"], meta.get("version")),
        (&json!("published"), None)
    );
    assert_eq!(hosted.served(), ["example.org/garden/index.html"]);
}

/// T1: files of deleted sites go one after the other, the version before the site, also when two passes meet; and one that
/// cannot be deleted holds up nobody else.
#[tokio::test]
async fn files_are_deleted_one_after_the_other() {
    let hosted = Hosted::new().await;
    for site in [GARDEN, MEADOW] {
        hosted.publish(site, b"one").await;
        let _version = hosted.version(site, b"two").await;
    }
    let _setup = hosted.store.calls();
    for site in [GARDEN, MEADOW] {
        assert_eq!(
            hosted
                .ask(&hosted.alice, Method::DELETE, site, None)
                .await
                .status,
            200
        );
    }
    // The requests themselves delete nothing.
    assert_eq!(hosted.store.calls(), Vec::<&str>::new());
    hosted.store.fail("remove", Fault::Broken(When::Before));
    keep_store(&hosted.app.state, false, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!(
        hosted.store.calls(),
        ["discard", "remove", "discard", "remove"]
    );
    assert_eq!(hosted.served(), ["example.org/garden/index.html"]);

    // K5: the operator sees what waits, and for how long.
    hosted.app.clock.advance(90_000);
    let metrics = hosted.app.get("/metrics").await.text();
    assert!(
        metrics.contains("\nstuffcloud_site_removals_waiting 1\n"),
        "{metrics}"
    );
    assert!(
        metrics.contains("\nstuffcloud_site_removals_oldest_seconds 90\n"),
        "{metrics}"
    );
    hosted.keep_store().await;
    assert_eq!(hosted.served(), Vec::<String>::new());
    let metrics = hosted.app.get("/metrics").await.text();
    assert!(
        metrics.contains("\nstuffcloud_site_removals_waiting 0\n"),
        "{metrics}"
    );
    assert!(
        metrics.contains("\nstuffcloud_site_removals_oldest_seconds 0\n"),
        "{metrics}"
    );
}

/// The client goes away in the middle of a file, on a real connection: nothing of it stays, neither on the disk nor in what
/// the account is said to use.
#[tokio::test]
async fn an_upload_that_is_cut_off_leaves_nothing() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"old").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = hosted.app.router.clone();
    let _server = tokio::spawn(async move { axum::serve(listener, router).await });
    let mut head = format!(
        "PUT {version}/files/index.html HTTP/1.1\r\nhost: app.example.com\r\ncontent-length: 1000\r\n"
    );
    for (name, value) in hosted.alice.write_headers() {
        for part in [name.as_str(), ": ", &value, "\r\n"] {
            head.push_str(part);
        }
    }
    let gate = hosted.store.hold("put", When::Before);
    let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
    client
        .write_all(format!("{head}\r\nhalf of it").as_bytes())
        .await
        .unwrap();
    gate.arrived().await;
    // The whole size is reserved while it runs.
    assert_eq!(hosted.counted(), 1003);
    gate.open();
    eventually(|| hosted.unserved().len() == 2).await;
    drop(client);
    eventually(|| hosted.counted() == 3).await;
    assert_eq!(hosted.unserved().len(), 1);
    assert_eq!(publish(&hosted, &version).await.status, 200);
    assert_eq!(meta(&hosted, GARDEN).await["usage"]["bytes"], 3);
}

/// An upload is not given for ever: neither when nothing comes, nor when a little always comes.
#[tokio::test]
async fn a_slow_upload_ends() {
    let quick = |idle, longest| UploadLimits {
        idle: Duration::from_millis(idle),
        longest: Duration::from_millis(longest),
        ..UploadLimits::default()
    };
    let stalled = || {
        vec![
            Piece::Data(b"a"),
            Piece::Pause(Duration::from_hours(1)),
            Piece::Data(b"b"),
        ]
    };
    let dripping = || {
        (0..1000)
            .flat_map(|_| [Piece::Data(b"a"), Piece::Pause(Duration::from_millis(5))])
            .collect()
    };
    for (limits, pieces, said) in [
        (quick(50, 60_000), stalled(), "for a while"),
        (quick(60_000, 100), dripping(), "too long"),
        (quick(60_000, 100), stalled(), "too long"),
    ] {
        let hosted = Hosted::with_uploads(limits).await;
        hosted.create(GARDEN).await;
        let version = hosted.start(GARDEN).await;
        let path = format!("{version}/files/index.html");
        let request =
            Hosted::upload_request(&hosted.alice, &path, Some("1000"), Script::body(pieces));
        let reply = hosted.app.send(request).await;
        reply.assert_problem(503, "timeout");
        assert!(reply.text().contains(said), "{}", reply.text());
        assert_eq!(hosted.counted(), 0);
        assert_eq!(hosted.unserved(), Vec::<String>::new());
    }
    // One that is slow and finishes in time is fine.
    let hosted = Hosted::with_uploads(quick(5_000, 60_000)).await;
    hosted.create(GARDEN).await;
    let version = hosted.start(GARDEN).await;
    let pieces = vec![
        Piece::Data(b"a"),
        Piece::Pause(Duration::from_millis(20)),
        Piece::Data(b"b"),
    ];
    let path = format!("{version}/files/index.html");
    let request = Hosted::upload_request(&hosted.alice, &path, Some("2"), Script::body(pieces));
    assert_eq!(hosted.app.send(request).await.status, 201);
}

/// T4: what an upload announces counts from its beginning, so uploads at once share the limit of the account.
#[tokio::test]
async fn uploads_at_once_share_the_limit() {
    static CONTENT: [u8; 400_000] = [0; 400_000];
    let hosted = Hosted::new().await;
    let quotas = json!({"sites_per_account": 5, "site_megabytes": 1, "site_files": 10, "site_folders": 10, "storage_megabytes": 1});
    let set = hosted
        .ask(
            &hosted.root,
            Method::PUT,
            "/api/v1/settings/quotas",
            Some(quotas),
        )
        .await;
    assert_eq!(set.status, 201, "{}", set.text());
    hosted.create(GARDEN).await;
    hosted.create(MEADOW).await;
    let garden = hosted.start(GARDEN).await;
    let meadow = hosted.start(MEADOW).await;
    let mut held = Vec::new();
    for version in [&garden, &meadow] {
        let gate = hosted.store.hold("put", When::Before);
        let path = format!("{version}/files/a.bin");
        let request = Hosted::upload_request(
            &hosted.alice,
            &path,
            Some("400000"),
            Body::from(&CONTENT[..]),
        );
        let running = send(&hosted, request);
        gate.arrived().await;
        held.push((gate, running));
    }
    // Not a byte of them is there, and there is no room for a third.
    let refused = hosted.upload(&garden, "b.bin", &CONTENT).await;
    refused.assert_problem(409, "limit-reached");
    for (gate, running) in held {
        gate.open();
        assert_eq!(running.await.unwrap().status(), 201);
    }
    assert_eq!(hosted.counted(), 800_000);
    // The last byte fits, with 4096 for each of the three files.
    assert_eq!(
        hosted
            .upload(&garden, "b.bin", &CONTENT[..187_712])
            .await
            .status,
        201
    );
    hosted
        .upload(&garden, "c.bin", b"")
        .await
        .assert_problem(409, "limit-reached");
}

/// #503: the database is often on the same disk, so uploads leave some of it free. What gives room back always works.
#[tokio::test]
async fn uploads_leave_room_on_the_disk() {
    const RESERVE: u64 = 1_000_000_000;
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    hosted.create(MEADOW).await;
    let version = hosted.version(GARDEN, b"old").await;
    let counted = hosted.counted();
    let line = "the disk of STUFFCLOUD_SITES_DIR is nearly full";
    // Three bytes, the file and its two directories.
    let needs = 3 + 3 * 4096;
    let send_file = || hosted.upload(&version, "a/b/c.html", b"abc");
    for (bytes, entries) in [
        (RESERVE + needs - 1, None),
        (RESERVE + needs, Some(RESERVE / 16_384 + 2)),
    ] {
        hosted.store.free_space(bytes, entries);
        let refused = send_file().await;
        refused.assert_problem(503, "storage-unavailable");
        assert!(refused.text().contains("nearly full"), "{}", refused.text());
        assert_eq!(hosted.counted(), counted);
    }
    assert_eq!(hosted.logged(line), 1);
    // Another upload that runs needs its room first.
    hosted
        .store
        .free_space(RESERVE + needs, Some(RESERVE / 16_384 + 3));
    let gate = hosted.store.hold("put", When::Before);
    let path = format!("{version}/files/other.html");
    let request = Hosted::upload_request(&hosted.alice, &path, Some("0"), Body::empty());
    let running = send(&hosted, request);
    gate.arrived().await;
    let refused = send_file().await;
    refused.assert_problem(503, "storage-unavailable");
    gate.open();
    assert_eq!(running.await.unwrap().status(), 201);
    assert_eq!(send_file().await.status, 201);

    // A new version has a directory.
    hosted.store.free_space(RESERVE + 4095, None);
    let refused = hosted.post(&format!("{MEADOW}/versions"), None).await;
    refused.assert_problem(503, "storage-unavailable");
    assert!(meta(&hosted, MEADOW).await.get("version").is_none());
    hosted.store.free_space(RESERVE + 4096, None);
    let _version = hosted.start(MEADOW).await;

    hosted.store.free_space(0, Some(0));
    let file = format!("{version}/files/a/b/c.html");
    let removed = hosted.ask(&hosted.alice, Method::DELETE, &file, None).await;
    assert_eq!(removed.status, 200);
    assert_eq!(publish(&hosted, &version).await.status, 200);
    let deleted = hosted.ask(&hosted.alice, Method::DELETE, GARDEN, None);
    assert_eq!(deleted.await.status, 200);
    hosted.keep_store().await;
    assert_eq!(hosted.served(), Vec::<String>::new());
    // A disk that does not answer has no room to promise.
    hosted.store.free_space(u64::MAX, None);
    hosted.store.fail("free", Fault::Broken(When::Before));
    let refused = hosted.post(&format!("{GARDEN}/versions"), None).await;
    refused.assert_problem(503, "storage-unavailable");
}

/// A file that fits into no site is refused before it takes the room of others.
#[tokio::test]
async fn a_file_larger_than_a_site_is_not_received() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.start(GARDEN).await;
    let path = format!("{version}/files/a.bin");
    let _calls = hosted.store.calls();
    for (size, status, calls) in [
        ("200000001", 409, &[][..]),
        ("200000000", 400, &["free", "put"][..]),
    ] {
        let request = Hosted::upload_request(&hosted.alice, &path, Some(size), Script::body([]));
        let reply = hosted.app.send(request).await;
        assert_eq!(reply.status, status, "{}", reply.text());
        assert_eq!(hosted.store.calls(), calls);
        assert_eq!(hosted.counted(), 0);
    }
}

/// #503: somebody who sends a few bytes now and then does not keep a place for an hour.
#[tokio::test]
async fn an_upload_that_crawls_ends() {
    let limits = UploadLimits {
        grace: Duration::ZERO,
        bytes_per_second: u64::MAX,
        ..UploadLimits::default()
    };
    let hosted = Hosted::with_uploads(limits).await;
    hosted.create(GARDEN).await;
    let version = hosted.start(GARDEN).await;
    let path = format!("{version}/files/index.html");
    let pieces = || {
        [
            Piece::Data(b"a"),
            Piece::Pause(Duration::from_millis(20)),
            Piece::Data(b"b"),
        ]
    };
    let request = Hosted::upload_request(&hosted.alice, &path, Some("3"), Script::body(pieces()));
    let reply = hosted.app.send(request).await;
    reply.assert_problem(503, "timeout");
    assert!(
        reply.text().contains("fewer files at once"),
        "{}",
        reply.text()
    );
    assert_eq!(hosted.counted(), 0);
}

/// #503: a pass deletes what was there when it began. Otherwise somebody who deletes all the time keeps the task from the rest.
#[tokio::test]
async fn a_pass_leaves_new_deletions_to_the_next_one() {
    const REMOVALS: &str = "SELECT count(*) FROM site_removals";
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    hosted.publish(MEADOW, b"two").await;
    let delete = |site: &'static str| hosted.ask(&hosted.alice, Method::DELETE, site, None);
    assert_eq!(delete(GARDEN).await.status, 200);
    let gate = hosted.store.hold("remove", When::Before);
    let state = hosted.app.state.clone();
    let pass =
        tokio::spawn(async move { keep_store(&state, false, &mut Vec::new()).await.is_ok() });
    gate.arrived().await;
    assert_eq!(delete(MEADOW).await.status, 200);
    gate.open();
    assert!(pass.await.unwrap());
    assert_eq!(hosted.number(REMOVALS), 1);
    assert_eq!(hosted.served(), ["example.org/meadow/index.html"]);
    hosted.keep_store().await;
    assert_eq!(hosted.number(REMOVALS), 0);
    assert_eq!(hosted.served(), Vec::<String>::new());
}

#[tokio::test]
async fn only_so_many_uploads_run_at_once() {
    let limits = UploadLimits {
        total: 2,
        per_account: 1,
        ..UploadLimits::default()
    };
    let hosted = Hosted::with_uploads(limits).await;
    let mut versions = Vec::new();
    for (browser, name) in [
        (&hosted.alice, "one"),
        (&hosted.bob, "two"),
        (&hosted.root, "three"),
    ] {
        let site = format!("/api/v1/sites/example.org/{name}");
        let made = hosted
            .ask(
                browser,
                Method::PUT,
                &site,
                Some(json!({"visibility": "internal"})),
            )
            .await;
        assert_eq!(made.status, 201, "{}", made.text());
        let started = hosted
            .ask(browser, Method::POST, &format!("{site}/versions"), None)
            .await
            .json();
        let id = started["resource"]["meta"]["version"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        versions.push((browser, format!("{site}/versions/{id}/files/index.html")));
    }
    let request = |index: usize| {
        let (browser, path) = &versions[index];
        Hosted::upload_request(browser, path, Some("1"), Body::from("x"))
    };
    let mut held = Vec::new();
    for index in [0, 1] {
        let gate = hosted.store.hold("put", When::Before);
        let running = send(&hosted, request(index));
        gate.arrived().await;
        held.push((gate, running));
        let refused = hosted.app.send(request(0)).await;
        refused.assert_problem(429, "too-many-requests");
        assert!(
            refused.text().contains("1 uploads of this account"),
            "{}",
            refused.text()
        );
        assert!(refused.header("retry-after").is_some());
    }
    let refused = hosted.app.send(request(2)).await;
    refused.assert_problem(429, "too-many-requests");
    assert!(
        refused.text().contains("as the server takes"),
        "{}",
        refused.text()
    );
    // The place comes back when an upload is over, whether anybody waits for it or not.
    for (gate, running) in held {
        running.abort();
        gate.open();
    }
    let mut status = 429;
    for _ in 0..1000 {
        if status != 429 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
        status = hosted.app.send(request(2)).await.status.as_u16();
    }
    assert_eq!(status, 201);
}

/// Review of #500: a call of the store has a thread of the pool that the database needs too, and keeps it when the request is
/// given up. So one account, or all together, get only some of them.
#[test]
fn lists_that_hang_leave_threads_to_the_database() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(16)
        .build()
        .unwrap();
    runtime.block_on(async {
        let hosted = Hosted::new().await;
        let mut lists = Vec::new();
        for (browser, name) in [
            (&hosted.alice, "one"),
            (&hosted.bob, "two"),
            (&hosted.root, "three"),
        ] {
            let site = format!("/api/v1/sites/example.org/{name}");
            let body = json!({"visibility": "internal"});
            let made = hosted.ask(browser, Method::PUT, &site, Some(body)).await;
            assert_eq!(made.status, 201, "{}", made.text());
            let versions = format!("{site}/versions");
            let started = hosted.ask(browser, Method::POST, &versions, None).await;
            let id = started.json()["resource"]["meta"]["version"]["id"].clone();
            lists.push((
                browser,
                format!("{versions}/{}/files", id.as_str().unwrap()),
            ));
        }
        let request = |index: usize| {
            let (browser, path) = &lists[index];
            let mut request = axum::http::Request::get(path);
            for (name, value) in browser.read_headers() {
                request = request.header(name, value);
            }
            request.body(Body::empty()).unwrap()
        };
        let hung = hosted.store.hang("page", 100);
        let running: Vec<_> = (0..60)
            .map(|number| send(&hosted, request(number % 3)))
            .collect();
        let answered = || running.iter().filter(|task| task.is_finished()).count();
        for _ in 0..600 {
            if answered() == 48 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // A route that needs nothing but the database.
        let sites = tokio::time::timeout(Duration::from_secs(5), hosted.get("/api/v1/sites"));
        assert_eq!(sites.await.expect("no thread is left").status, 200);
        assert_eq!((answered(), hung.count()), (48, 12));
        for task in running {
            if task.is_finished() {
                assert_eq!(task.await.unwrap().status(), 429);
            } else {
                task.abort();
            }
        }
        // Nobody waits for the lists any more, and their threads are as busy as before.
        let refused = hosted.app.send(request(0)).await;
        refused.assert_problem(429, "too-many-requests");
        assert!(refused.header("retry-after").is_some());
        assert!(
            refused
                .text()
                .contains("4 requests for files of this account"),
            "{}",
            refused.text()
        );
        assert_eq!(hung.count(), 12);
        drop(hung);
        let mut status = 429;
        for _ in 0..1000 {
            if status != 429 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
            status = hosted.app.send(request(0)).await.status.as_u16();
        }
        assert_eq!(status, 200);
    });
}

/// The same places are for everything else that uses the store and is no upload, and a request that goes away does not give
/// its place back.
#[tokio::test]
async fn every_call_of_the_store_has_a_place() {
    for operation in ["create", "delete", "publish"] {
        let hosted = Hosted::new().await;
        hosted.create(GARDEN).await;
        let version = hosted.version(GARDEN, b"one").await;
        hosted.create(MEADOW).await;
        let (method, path) = match operation {
            "create" => (Method::POST, format!("{MEADOW}/versions")),
            "delete" => (Method::DELETE, format!("{version}/files/index.html")),
            _ => (Method::POST, format!("{version}/publish")),
        };
        let request = || {
            let mut request = Hosted::upload_request(&hosted.alice, &path, None, Body::from("{}"));
            *request.method_mut() = method.clone();
            let json = "application/json".parse().unwrap();
            let _none = request.headers_mut().insert("content-type", json);
            request
        };
        let files = format!("{version}/files");
        let list = || {
            let mut request = Hosted::upload_request(&hosted.alice, &files, None, Body::empty());
            *request.method_mut() = Method::GET;
            request
        };
        // All places are taken.
        let hung = hosted.store.hang("page", 4);
        let running: Vec<_> = (0..4).map(|_| send(&hosted, list())).collect();
        eventually(|| hung.count() == 4).await;
        let refused = hosted.app.send(request()).await;
        refused.assert_problem(429, "too-many-requests");
        assert!(meta(&hosted, MEADOW).await.get("version").is_none());
        assert_eq!(meta(&hosted, GARDEN).await["version"]["state"], "draft");
        // Uploads have their own.
        assert_eq!(hosted.upload(&version, "b.html", b"x").await.status, 201);
        drop(hung);
        for list in running {
            assert_eq!(list.await.unwrap().status(), 200);
        }
        // It has one of them until the store is done.
        let gate = hosted.store.hold(operation, When::Before);
        let given_up = send(&hosted, request());
        gate.arrived().await;
        given_up.abort();
        let hung = hosted.store.hang("page", 4);
        let running: Vec<_> = (0..3).map(|_| send(&hosted, list())).collect();
        eventually(|| hung.count() == 3).await;
        let fourth = hosted.app.send(list()).await;
        fourth.assert_problem(429, "too-many-requests");
        gate.open();
        drop(hung);
        for list in running {
            let _answered = list.await.unwrap();
        }
    }
}

/// Review of #500: an older copy of the database was brought back, and the name of a site that only the store knows is free
/// again. Whoever takes it sees nothing of the files that were there.
#[tokio::test]
async fn the_next_owner_of_a_name_sees_no_file_of_the_former_one() {
    let hosted = Hosted::new().await;
    let files = format!("{GARDEN}/files");
    hosted.publish(GARDEN, b"one").await;
    hosted.tamper("DELETE FROM sites");
    let hosted = hosted.restarted().await;
    assert_eq!(hosted.served(), ["example.org/garden/index.html"]);
    let body = json!({"visibility": "internal"});
    let taken = hosted
        .ask(&hosted.bob, Method::PUT, GARDEN, Some(body))
        .await;
    assert_eq!(taken.status, 201, "{}", taken.text());
    let _before = hosted.store.calls();
    let seen = hosted.ask(&hosted.bob, Method::GET, &files, None).await;
    assert_eq!(seen.json(), json!({"files": []}));
    assert_eq!(hosted.store.calls(), Vec::<&str>::new());
    // One that was published and has lost its files has none either.
    hosted.publish(MEADOW, b"two").await;
    std::fs::remove_dir_all(hosted.app.sites_dir().join("example.org/meadow")).unwrap();
    assert_eq!(
        hosted.get(&format!("{MEADOW}/files")).await.json(),
        json!({"files": []})
    );
}

/// Review of #500: with many versions the comparison at the start takes long. Until it is done sites answer 503, and the rest of
/// the app answers.
#[tokio::test]
async fn the_app_answers_while_the_store_is_compared() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"one").await;
    let Hosted {
        app,
        store,
        alice,
        log: _log,
        capture: _capture,
        ..
    } = hosted;
    let app = app
        .started_again()
        .hosting(Hosting::new(Some(std::path::PathBuf::from("sites"))));
    let gate = store.hold("usage", When::Before);
    let state = app.state.clone();
    let again = Store::new(std::sync::Arc::new(store), Vec::new);
    let opening = tokio::spawn(async move { take_into_use(&state, again).await });
    gate.arrived().await;
    let headers = alice.read_headers();
    let get = async |path: &str| app.call(Method::GET, path, &headers, None).await;
    let refused = get(&format!("{version}/files")).await;
    refused.assert_problem(503, "storage-unavailable");
    assert_eq!(get(GARDEN).await.status, 200);
    assert_eq!(get("/readyz").await.status, 200);
    gate.open();
    assert!(opening.await.unwrap());
    assert_eq!(get(&format!("{version}/files")).await.status, 200);
}

/// T6: the store makes the version after it was dropped. It would be there for ever.
#[tokio::test]
async fn a_version_that_was_dropped_before_it_was_made_is_not_left() {
    for when in [When::Before, When::After] {
        let hosted = Hosted::new().await;
        hosted.create(GARDEN).await;
        let gate = hosted.store.hold("create", when);
        let mut request = Hosted::upload_request(
            &hosted.alice,
            &format!("{GARDEN}/versions"),
            None,
            Body::empty(),
        );
        *request.method_mut() = Method::POST;
        let running = send(&hosted, request);
        gate.arrived().await;
        let version = meta(&hosted, GARDEN).await["version"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let dropped = hosted
            .ask(
                &hosted.alice,
                Method::DELETE,
                &format!("{GARDEN}/versions/{version}"),
                None,
            )
            .await;
        assert_eq!(dropped.status, 200, "{}", dropped.text());
        hosted.keep_store().await;
        gate.open();
        assert_eq!(running.await.unwrap().status(), 404);
        assert_eq!(
            hosted.store.drafts().await.unwrap(),
            Vec::<DraftId>::new(),
            "{when:?}"
        );
    }
}

/// A version that the store could not make is not left in the database.
#[tokio::test]
async fn a_version_that_cannot_be_made_is_dropped() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    hosted.store.fail("create", Fault::Broken(When::After));
    let failed = hosted.post(&format!("{GARDEN}/versions"), None).await;
    failed.assert_problem(503, "storage-unavailable");
    hosted.keep_store().await;
    assert_eq!(meta(&hosted, GARDEN).await.get("version"), None);
    assert_eq!(hosted.store.drafts().await.unwrap(), Vec::<DraftId>::new());
    let _version = hosted.version(GARDEN, b"one").await;
}

/// Nobody knows whether a file is there when the disk failed: its room stays taken, until a start counts again.
#[tokio::test]
async fn a_file_on_a_broken_disk_counts_until_the_next_start() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.start(GARDEN).await;
    hosted.store.fail("put", Fault::Broken(When::Before));
    hosted
        .upload(&version, "a.html", b"abc")
        .await
        .assert_problem(503, "storage-unavailable");
    assert_eq!(hosted.counted(), 3);
    hosted
        .store
        .fail("put", Fault::Instead(|| StorageError::Full));
    let full = hosted.upload(&version, "a.html", b"abc").await;
    full.assert_problem(503, "storage-unavailable");
    assert!(full.text().contains("is full"), "{}", full.text());
    assert_eq!(hosted.counted(), 3);
    let updated = "SELECT updated_at FROM site_drafts";
    let before = hosted.number(updated);
    let hosted = hosted.restarted().await;
    assert_eq!(hosted.counted(), 0);
    // Counting is no use of the version.
    assert_eq!(hosted.number(updated), before);
}

#[tokio::test]
async fn an_untouched_version_and_an_unused_name_go() {
    let mut hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let old = hosted.version(GARDEN, b"two").await;
    let said = |hosted: &Hosted| hosted.logged("unused versions dropped");
    hosted.app.clock.advance(7 * DAY - 1);
    hosted.logins_again();
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(said(&hosted), 0);
    // Whoever sends a file still works on it.
    assert_eq!(hosted.upload(&old, "a.html", b"x").await.status, 201);
    hosted.app.clock.advance(7 * DAY - 1);
    hosted.logins_again();
    keep_time(&hosted.app.state).await.unwrap();
    assert!(meta(&hosted, GARDEN).await.get("version").is_some());
    hosted.app.clock.advance(1);
    keep_time(&hosted.app.state).await.unwrap();
    let garden = meta(&hosted, GARDEN).await;
    assert_eq!(
        (&garden["state"], garden.get("version")),
        (&json!("published"), None)
    );
    assert_eq!(said(&hosted), 1);
    hosted.keep_store().await;
    assert_eq!(hosted.unserved(), Vec::<String>::new());
    // T5: a site that was never more than a name has a week as well.
    hosted.create(MEADOW).await;
    hosted.app.clock.advance(7 * DAY - 1);
    hosted.logins_again();
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(hosted.get(MEADOW).await.status, 200);
    hosted.app.clock.advance(1);
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(said(&hosted), 2);
    hosted.get(MEADOW).await.assert_problem(404, "not-found");
    assert_eq!(hosted.get(GARDEN).await.status, 200);
}

/// After a kill the store may have versions that the database does not know. A few are what a crash leaves; many mean that
/// the database is an older copy.
#[tokio::test]
async fn a_few_unknown_versions_are_deleted_and_many_are_not() {
    for (unknown, left) in [(10_u8, 0), (11, 11)] {
        let hosted = Hosted::new().await;
        for number in 0..unknown {
            let draft = DraftId::from_bytes([number; 16]);
            hosted.store.create(&draft).await.unwrap();
        }
        let hosted = hosted.restarted().await;
        assert_eq!(hosted.store.drafts().await.unwrap().len(), left);
        assert!(hosted.app.state.hosting().opened().is_some());
    }
}

/// A disk that is not mounted looks like a store without sites. Whoever took it for one would delete every site from the
/// database, or fill the directory below the disk.
#[tokio::test]
async fn a_store_without_its_sites_is_not_used() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let Hosted {
        app, store, alice, ..
    } = hosted;
    drop(store);
    let away = app.dir.path().join("away");
    std::fs::rename(app.sites_dir(), &away).unwrap();
    std::fs::create_dir(app.sites_dir()).unwrap();
    let dir = app.sites_dir();
    let app = app.started_again().hosting(Hosting::new(Some(dir.clone())));
    for _ in 0..2 {
        assert!(!open_store(&app.state).await);
    }
    let headers = alice.read_headers();
    let refused = app
        .call(Method::GET, &format!("{GARDEN}/files"), &headers, None)
        .await;
    refused.assert_problem(503, "storage-unavailable");
    // The rest of the app is ready.
    assert_eq!(app.get("/readyz").await.status, 200);
    let metrics = app.get("/metrics").await.text();
    assert!(
        metrics.contains("\nstuffcloud_site_storage_closed 1\n"),
        "{metrics}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::rename(&away, &dir).unwrap();
    keep_store(&app.state, true, &mut Vec::new()).await.unwrap();
    let listed = app
        .call(Method::GET, &format!("{GARDEN}/files"), &headers, None)
        .await;
    assert_eq!(
        listed.json(),
        json!({"files": [{"path": "index.html", "size": 3}]})
    );
    let metrics = app.get("/metrics").await.text();
    assert!(
        metrics.contains("\nstuffcloud_site_storage_closed 0\n"),
        "{metrics}"
    );
}

/// A directory that is not there at the start is opened as soon as it is, and only one process has it.
#[tokio::test]
async fn a_store_that_comes_later_is_opened_later() {
    let (log, _capture) = Log::captured();
    let app = TestApp::frozen(Policy::Production);
    put_zone(&app, "example.org", &open_zone());
    let dir = app.sites_dir();
    let app = app.hosting(Hosting::new(Some(dir.clone())));
    assert!(!open_store(&app.state).await);
    std::fs::create_dir(&dir).unwrap();
    assert!(open_store(&app.state).await);
    assert!(open_store(&app.state).await);
    // The operator is told when a file system cannot replace a site in one step, and only then.
    let probe = tempfile::tempdir().unwrap();
    let one_step = FsStorage::open(probe.path(), Duration::ZERO)
        .await
        .unwrap()
        .replaces_in_one_step();
    let warned = log.text().contains("cannot swap two directories");
    assert_eq!(warned, !one_step);
    let other = TestApp::frozen(Policy::Production).hosting(Hosting::new(Some(dir)));
    assert!(!open_store(&other.state).await);
}

/// `docs/security/hosting.md`: which site somebody has and what is in it is nobody else's business, so the log and the
/// metrics have numbers. The publishes that need the operator are the exception, because he has to find the directory.
#[tokio::test]
async fn the_log_and_the_metrics_name_no_site_and_no_file() {
    let site = "/api/v1/sites/example.org/quiet-corner";
    let hosted = Hosted::new().await;
    hosted.create(site).await;
    let version = hosted.start(site).await;
    let send = |file: &'static str, fault: Option<Fault>| {
        if let Some(fault) = fault {
            hosted.store.fail("put", fault);
        }
        hosted.upload(&version, file, b"x")
    };
    assert_eq!(send("private-diary.html", None).await.status, 201);
    send("Private-diary.html", None)
        .await
        .assert_problem(409, "conflict");
    // What a client can bring about is no failure of the storage.
    assert_eq!(hosted.logged("storing a file"), 0);
    send("private-photo.png", Some(Fault::Broken(When::Before)))
        .await
        .assert_problem(503, "storage-unavailable");
    assert_eq!(hosted.logged("storing a file"), 1);
    assert_eq!(send("index.html", None).await.status, 201);
    hosted.store.fail("publish", Fault::Broken(When::Before));
    publish(&hosted, &version)
        .await
        .assert_problem(503, "storage-unavailable");
    hosted.keep_store().await;
    assert_eq!(
        hosted
            .ask(&hosted.alice, Method::DELETE, site, None)
            .await
            .status,
        200
    );
    hosted.store.fail(
        "remove",
        Fault::Instead(|| StorageError::Foreign {
            path: "quiet-corner".to_owned(),
        }),
    );
    hosted.keep_store().await;
    keep_time(&hosted.app.state).await.unwrap();
    let metrics = hosted.app.get("/metrics").await.text();
    let log = hosted.log.text();
    assert!(log.contains("the storage of the sites failed"), "{log}");
    for name in ["quiet-corner", "private-", "Private-", "/secret/path"] {
        assert!(!log.contains(name), "in the log: {name}");
        assert!(!metrics.contains(name), "in the metrics: {name}");
    }
}

/// ADR 0049: a publish that can be neither undone nor finished waits for the operator. He reads it once, and the app stays
/// ready.
#[tokio::test]
async fn a_publish_that_needs_the_operator_is_said_once() {
    let hosted = Hosted::new().await;
    let mut said = Vec::new();
    let count = |hosted: &Hosted, line: &str| {
        (
            hosted.log.text().matches(line).count(),
            hosted.store.calls().len(),
        )
    };
    hosted.store.unsettled(&["stuck-one"]);
    // Without a sweep the list is not newer than before.
    keep_store(&hosted.app.state, false, &mut said)
        .await
        .unwrap();
    assert_eq!(count(&hosted, "stuck-one").0, 0);
    for _ in 0..3 {
        keep_store(&hosted.app.state, true, &mut said)
            .await
            .unwrap();
    }
    assert_eq!(count(&hosted, "stuck-one").0, 1);
    hosted.store.unsettled(&["stuck-one", "stuck-two"]);
    keep_store(&hosted.app.state, true, &mut said)
        .await
        .unwrap();
    assert_eq!(
        (count(&hosted, "stuck-one").0, count(&hosted, "stuck-two").0),
        (2, 1)
    );
    let metrics = hosted.app.get("/metrics").await.text();
    assert!(
        metrics.contains("\nstuffcloud_site_storage_unsettled 2\n"),
        "{metrics}"
    );
    let ready = hosted.app.get("/readyz").await;
    assert_eq!(ready.status, 200);
    assert!(!ready.text().contains("stuck"), "{}", ready.text());
    // A sweep that fails is said, and the pass goes on.
    hosted.store.fail("sweep", Fault::Broken(When::Before));
    keep_store(&hosted.app.state, true, &mut said)
        .await
        .unwrap();
    assert!(
        hosted.log.text().contains("cleaning up"),
        "{}",
        hosted.log.text()
    );
}

/// The two tasks of a running app do all of it: nobody has to call anything.
#[tokio::test]
async fn the_keepers_work_by_themselves() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let state = &hosted.app.state;
    let quick = Duration::from_millis(10);
    let time = stuffcloud_app::site_work::spawn_time_keeper(state.clone(), quick);
    // The other one is woken by whoever deletes something, long before its next pass.
    let store =
        stuffcloud_app::site_work::spawn_store_keeper(state.clone(), Duration::from_hours(1))
            .unwrap();
    hosted.app.clock.advance(30 * DAY);
    eventually(|| hosted.routes().is_empty()).await;
    assert_eq!(
        hosted
            .ask(
                &hosted.app.session_for(hosted.alice.session.user.id),
                Method::DELETE,
                GARDEN,
                None
            )
            .await
            .status,
        200
    );
    eventually(|| hosted.served().is_empty()).await;
    time.abort();
    store.abort();
    let off = TestApp::frozen(Policy::Production);
    assert!(stuffcloud_app::site_work::spawn_store_keeper(off.state.clone(), quick).is_none());
}

/// Whoever makes files useless wakes the store keeper, which else comes once a minute.
#[tokio::test]
async fn the_store_keeper_is_woken() {
    let mut hosted = Hosted::new().await;
    let keeper = stuffcloud_app::site_work::spawn_store_keeper(
        hosted.app.state.clone(),
        Duration::from_hours(1),
    )
    .unwrap();
    eventually(|| hosted.store.calls().contains(&"sweep")).await;
    // An admin deletes a site.
    hosted.publish(GARDEN, b"one").await;
    let id = hosted.number("SELECT id FROM sites");
    let site = format!("/api/v1/admin/sites/{id}");
    let deleted = hosted.ask(&hosted.root, Method::DELETE, &site, None).await;
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    eventually(|| hosted.served().is_empty()).await;
    // Once for each time: what fails waits for the next pass.
    hosted
        .publish("/api/v1/sites/example.org/stays", b"one")
        .await;
    let _before = hosted.store.calls();
    hosted.store.fail("remove", Fault::Broken(When::Before));
    let deleted = hosted.ask(
        &hosted.alice,
        Method::DELETE,
        "/api/v1/sites/example.org/stays",
        None,
    );
    assert_eq!(deleted.await.status, 200);
    eventually(|| hosted.logged("deleting files") == 1).await;
    // Nor does the time keeper wake it when it has done nothing.
    keep_time(&hosted.app.state).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(hosted.store.calls(), ["remove"]);
    assert_eq!(hosted.served(), ["example.org/stays/index.html"]);
    // Its owner drops a version.
    hosted.create(MEADOW).await;
    let version = hosted.version(MEADOW, b"one").await;
    let dropped = hosted.ask(&hosted.alice, Method::DELETE, &version, None);
    assert_eq!(dropped.await.status, 200);
    eventually(|| hosted.unserved().is_empty() && hosted.served().is_empty()).await;
    // Nobody touched a version for long.
    let _old = hosted.version(MEADOW, b"two").await;
    hosted.app.clock.advance(7 * DAY);
    keep_time(&hosted.app.state).await.unwrap();
    eventually(|| hosted.unserved().is_empty()).await;
    // A site is over.
    hosted.logins_again();
    let over = "/api/v1/sites/example.org/over";
    hosted.publish(over, b"three").await;
    hosted.app.clock.advance(30 * DAY);
    for _ in 0..1000 {
        if !hosted.db_has_site() {
            break;
        }
        keep_time(&hosted.app.state).await.unwrap();
        hosted.app.clock.advance(HOUR);
    }
    eventually(|| hosted.served().is_empty()).await;
    keeper.abort();
}

/// #517: a dry run deletes nothing, so it starts no pass either. Files that could not be deleted show one: it tries again.
#[tokio::test]
async fn a_dry_run_does_not_wake_the_store_keeper() {
    let hosted = Hosted::new().await;
    let keeper = stuffcloud_app::site_work::spawn_store_keeper(
        hosted.app.state.clone(),
        Duration::from_hours(1),
    )
    .unwrap();
    eventually(|| hosted.store.calls().contains(&"sweep")).await;
    hosted.publish(GARDEN, b"one").await;
    let id = hosted.number("SELECT id FROM sites");
    let version = hosted.version(GARDEN, b"two").await;
    hosted.publish(MEADOW, b"one").await;
    hosted.store.fail("remove", Fault::Broken(When::Before));
    let deleted = hosted.ask(&hosted.alice, Method::DELETE, MEADOW, None);
    assert_eq!(deleted.await.status, 200);
    eventually(|| hosted.logged("deleting files") == 1).await;
    let _before = hosted.store.calls();
    let admin = format!("/api/v1/admin/sites/{id}");
    for (who, path) in [
        (&hosted.alice, GARDEN),
        (&hosted.alice, &version),
        (&hosted.root, &admin),
    ] {
        let path = format!("{path}?dry_run=true");
        let reply = hosted.ask(who, Method::DELETE, &path, None).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(hosted.store.calls(), Vec::<&str>::new(), "{path}");
    }
    let dropped = hosted.ask(&hosted.alice, Method::DELETE, &version, None);
    assert_eq!(dropped.await.status, 200);
    eventually(|| hosted.store.calls().contains(&"remove")).await;
    keeper.abort();
}

/// #517: more names than a step takes cannot be read, and the one after them becomes free all the same.
#[tokio::test]
async fn names_become_free_behind_many_that_cannot_be_read() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    many(&hosted, "draft");
    hosted.tamper("DELETE FROM site_drafts; UPDATE sites SET visibility = 'x'");
    let body = json!({"visibility": "internal"});
    let made = hosted.ask(&hosted.bob, Method::PUT, MEADOW, Some(body));
    assert_eq!(made.await.status, 201);
    assert_eq!(hosted.number("SELECT count(*) FROM sites"), 102);
    hosted.app.clock.advance(7 * DAY);
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(hosted.number("SELECT count(*) FROM sites"), 101);
    assert_eq!(
        hosted.number("SELECT count(*) FROM sites WHERE id = 102"),
        0
    );
}

/// #517: a database that takes no writes, as on a full disk, keeps the store from opening neither when nothing changed nor when
/// something did. Whatever can be written is.
#[tokio::test]
async fn the_store_opens_when_the_count_cannot_be_written() {
    let hosted = Hosted::new().await;
    for site in [GARDEN, MEADOW] {
        hosted.create(site).await;
        let _version = hosted.version(site, b"one").await;
    }
    let bytes = |id: i64| format!("SELECT bytes FROM site_drafts WHERE site_id = {id}");
    let said = |hosted: &Hosted| hosted.log.text().contains("broken");
    hosted.tamper(
        "CREATE TRIGGER broken BEFORE UPDATE ON site_drafts BEGIN SELECT RAISE(ABORT, 'broken'); END",
    );
    // Nothing changed, so nothing is written.
    let hosted = hosted.restarted().await;
    assert!(hosted.app.state.hosting().opened().is_some());
    assert!(!said(&hosted));
    hosted.tamper(
        "DROP TRIGGER broken; UPDATE site_drafts SET bytes = 9;
         CREATE TRIGGER broken BEFORE UPDATE ON site_drafts WHEN NEW.site_id = 1
         BEGIN SELECT RAISE(ABORT, 'broken'); END",
    );
    let hosted = hosted.restarted().await;
    assert!(hosted.app.state.hosting().opened().is_some());
    assert!(said(&hosted));
    assert_eq!((hosted.number(&bytes(1)), hosted.number(&bytes(2))), (9, 3));
}

/// #517: a version that nobody knows and that cannot be deleted ends neither the comparison nor the deletion of the others.
#[tokio::test]
async fn the_store_opens_when_an_unknown_version_cannot_be_deleted() {
    let hosted = Hosted::new().await;
    for number in 0..3 {
        let draft = DraftId::from_bytes([number; 16]);
        hosted.store.create(&draft).await.unwrap();
    }
    let _before = hosted.store.calls();
    let Hosted {
        app,
        store,
        log,
        capture: _capture,
        ..
    } = hosted;
    let app = app
        .started_again()
        .hosting(Hosting::new(Some(std::path::PathBuf::from("sites"))));
    store.fail("discard", Fault::Broken(When::Before));
    let again = Store::new(std::sync::Arc::new(store.clone()), Vec::new);
    assert!(take_into_use(&app.state, again).await);
    assert_eq!(store.drafts().await.unwrap().len(), 1);
    assert_eq!(log.text().matches("deleting an unknown version").count(), 1);
}

/// #517: the same for versions whose files are gone.
#[tokio::test]
async fn the_store_opens_when_a_version_cannot_be_dropped() {
    let hosted = Hosted::new().await;
    for site in [GARDEN, MEADOW] {
        hosted.create(site).await;
        let _version = hosted.version(site, b"one").await;
    }
    for draft in hosted.store.drafts().await.unwrap() {
        hosted.store.discard(&draft).await.unwrap();
    }
    hosted.tamper(
        "CREATE TRIGGER broken BEFORE DELETE ON site_drafts WHEN OLD.site_id = 1
         BEGIN SELECT RAISE(ABORT, 'broken'); END",
    );
    let hosted = hosted.restarted().await;
    assert!(hosted.app.state.hosting().opened().is_some());
    assert_eq!(hosted.number("SELECT sum(site_id) FROM site_drafts"), 1);
}

/// A row that cannot be read is said with its id, and nothing is said without one.
#[tokio::test]
async fn a_site_that_cannot_be_read_is_reported() {
    let mut hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let said = |hosted: &Hosted| hosted.logged("cannot be read");
    hosted.app.clock.advance(30 * DAY - 1);
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(said(&hosted), 0);
    hosted.app.clock.advance(1);
    hosted.tamper("UPDATE sites SET state = 'later'");
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(said(&hosted), 1);
    // For its owner it is no site that is free, nor one that somebody else has.
    hosted.logins_again();
    let body = json!({"visibility": "public"});
    let put = hosted.ask(&hosted.alice, Method::PUT, GARDEN, Some(body));
    assert_eq!(put.await.status, 500);
}

/// #503: every pass that has to leave such a site alone names it, and does the rest.
#[tokio::test]
async fn every_pass_names_the_sites_it_cannot_read() {
    let hosted = Hosted::new().await;
    for site in [GARDEN, MEADOW] {
        hosted.create(site).await;
        let _version = hosted.version(site, b"one").await;
    }
    hosted.tamper(
        "UPDATE sites SET state = 'later' WHERE id = 1; UPDATE site_drafts SET state = 'publishing'",
    );
    let said = |doing: &str| {
        let line = |line: &&str| line.contains(doing) && line.contains("[1]");
        hosted.log.text().lines().filter(line).count()
    };
    assert_eq!(said("finishing publishes"), 0);
    hosted.keep_store().await;
    assert_eq!(said("finishing publishes"), 1);
    assert_eq!(hosted.served(), ["example.org/meadow/index.html"]);
    hosted.tamper("UPDATE site_drafts SET state = 'draft'");
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(said("dropping unused versions"), 1);
    assert_eq!(said("deleting unused names"), 0);
    let hosted = hosted.restarted().await;
    let said = |doing: &str| hosted.logged(doing);
    assert_eq!(said("counting versions"), 1);
    hosted.tamper("DELETE FROM site_drafts; UPDATE sites SET updated_at = 0");
    // Only one that is an unused name for sure is looked at there.
    hosted.tamper("UPDATE sites SET state = 'draft', visibility = 'x' WHERE id = 1");
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(said("deleting unused names"), 1);
    assert_eq!(hosted.number("SELECT count(*) FROM sites WHERE id = 1"), 1);
}

/// Two processes on one database: what one of them has ended the other one does not end again.
#[tokio::test]
async fn two_processes_end_a_site_once() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    hosted.app.clock.advance(30 * DAY);
    let now = hosted.app.state.now_millis();
    let passes = [(), ()].map(|()| {
        let path = hosted.app.dir.path().join("test.sqlite3");
        std::thread::spawn(move || {
            let db = Database::open(&path).unwrap();
            db.settle_sites(now, NonZeroU32::MIN).unwrap().ended
        })
    });
    let ended: usize = passes.into_iter().map(|pass| pass.join().unwrap()).sum();
    assert_eq!(ended, 1);
}

/// The wrapper that the tests above rely on really is the store.
#[tokio::test]
async fn the_store_of_the_tests_counts_its_calls() {
    let hosted = Hosted::new().await;
    let store: &Flaky = &hosted.store;
    assert_eq!(
        store.calls(),
        [
            "sites",
            "id",
            "is_handed_over",
            "drafts",
            "set_id",
            "drafts"
        ]
    );
    assert_eq!(store.calls(), Vec::<&str>::new());
}

/// Gives the database 101 sites like `garden`, one more than a step of a pass takes, each with a version in this state that
/// the store does not have.
fn many(hosted: &Hosted, version: &str) {
    for id in 2..=101 {
        hosted.app.sql(&format!(
            "CREATE TEMP TABLE one AS SELECT * FROM sites WHERE id = 1;
             UPDATE one SET id = {id}, name = 'many-{id}';
             INSERT INTO sites SELECT * FROM one;"
        ));
    }
    hosted.app.sql(&format!(
        "INSERT INTO site_drafts (site_id, draft, state, created_at, updated_at)
         SELECT id, printf('%032x', id), '{version}', created_at, created_at FROM sites"
    ));
}

/// No pass stops after its first hundred.
#[tokio::test]
async fn a_pass_goes_through_everything() {
    const VERSIONS: &str = "SELECT count(*) FROM site_drafts";
    const REMOVALS: &str = "SELECT count(*) FROM site_removals";
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    // Publishes that were cut off and whose files are nowhere, and the removals that follow.
    many(&hosted, "publishing");
    assert_eq!(hosted.number(VERSIONS), 101);
    hosted.keep_store().await;
    assert_eq!((hosted.number(VERSIONS), hosted.number(REMOVALS)), (0, 0));

    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    many(&hosted, "draft");
    hosted.app.clock.advance(30 * DAY);
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(
        hosted.number("SELECT count(*) FROM sites WHERE state <> 'expired'"),
        0
    );
    assert_eq!((hosted.number(VERSIONS), hosted.number(REMOVALS)), (0, 101));
    hosted.keep_store().await;
    assert_eq!(hosted.number(REMOVALS), 0);

    // At a start the versions without files go.
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    many(&hosted, "draft");
    let hosted = hosted.restarted().await;
    assert_eq!(hosted.number(VERSIONS), 0);
}
