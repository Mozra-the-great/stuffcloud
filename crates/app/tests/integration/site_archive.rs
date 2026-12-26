//! A site from one archive (#52, ADR 0065), end to end. What has to hold whatever comes:
//!
//! - the version is there with all of the archive, or it is not there;
//! - nothing that was unpacked stays, on the disk or in what the account is said to use;
//! - what is published is served as before until somebody publishes the version.
//!
//! What the format allows is tested where it is read (`crates/core/tests/zip_reader.rs`).

use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::hosting::{FILE_PACE, UploadLimits};
use stuffcloud_core::session::Role;
use stuffcloud_core::throttle::Pace;
use stuffcloud_storage::StorageError;
use tokio::io::AsyncWriteExt;

use crate::common::{Browser, Reply, bearer};
use crate::crafted::{Entry, LINK, archive, field, site};
use crate::hosted::{
    Fault, GARDEN, HOUR, Hosted, MEADOW, Piece, Script, When, eventually, killed, runtime, send,
};

static ZEROS: [u8; 1_000_000] = [0; 1_000_000];

/// The request of `who` for a version of the site at `path` with this archive.
pub(crate) fn request(who: &Browser, path: &str, archive: &[u8]) -> Request<Body> {
    let length = archive.len().to_string();
    let body = Body::from(archive.to_vec());
    let mut request = Hosted::upload_request(who, path, Some(&length), body);
    *request.method_mut() = Method::POST;
    let zip = "application/zip".parse().unwrap();
    let _none = request.headers_mut().insert("content-type", zip);
    request
}

/// `alice` sends an archive for `garden`.
async fn unpack(hosted: &Hosted, archive: &[u8]) -> Reply {
    let path = format!("{GARDEN}/archive");
    hosted
        .app
        .send(request(&hosted.alice, &path, archive))
        .await
}

/// The path of the version in an answer.
fn version_in(reply: &Reply) -> String {
    assert_eq!(reply.status, 201, "{}", reply.text());
    let id = reply.json()["resource"]["meta"]["version"]["id"].clone();
    format!("{GARDEN}/versions/{}", id.as_str().unwrap())
}

async fn publish(hosted: &Hosted, version: &str) -> Reply {
    let path = format!("{version}/publish");
    hosted.post(&path, Some(json!({}))).await
}

async fn meta(hosted: &Hosted, site: &str) -> Value {
    hosted.get(site).await.json()["meta"].clone()
}

async fn put_quotas(hosted: &Hosted, [files, folders, site, all]: [u32; 4]) {
    let document = json!({
        "sites_per_account": 5,
        "site_megabytes": site,
        "site_files": files,
        "site_folders": folders,
        "storage_megabytes": all,
    });
    let path = "/api/v1/settings/quotas";
    let reply = hosted
        .ask(&hosted.root, Method::PUT, path, Some(document))
        .await;
    assert!(reply.status.is_success(), "{}", reply.text());
}

/// Nothing is left of an archive for `garden`, whose published version is `one`.
async fn nothing_is_left(hosted: &Hosted, what: &str) {
    let meta = meta(hosted, GARDEN).await;
    assert_eq!(meta.get("version"), None, "{what}");
    assert_eq!(meta["state"], "published", "{what}");
    assert_eq!(hosted.served(), ["example.org/garden/index.html"], "{what}");
    assert_eq!(hosted.counted(), 3, "{what}");
    hosted.keep_store().await;
    assert_eq!(hosted.unserved(), Vec::<String>::new(), "{what}");
}

async fn with_a_site() -> Hosted {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    hosted
}

#[tokio::test]
async fn an_archive_becomes_a_version() {
    let hosted = with_a_site().await;
    let long = vec![b'l'; 300_000];
    let reply = unpack(
        &hosted,
        &site([
            Entry::folder("img/"),
            Entry::packed("img/long.txt", &long),
            Entry::stored("img/empty.txt", b""),
            Entry::stored("img/.DS_Store", b"rubbish"),
            // An archive in the archive is a file like any other.
            Entry::stored("more.zip", &site([Entry::stored("../x", b"x")])),
        ]),
    )
    .await;
    let version = version_in(&reply);
    let document = reply.json();
    assert_eq!(document["result"], "updated");
    assert_eq!(document["dry_run"], false);
    let version_meta = &document["resource"]["meta"]["version"];
    assert_eq!(version_meta["state"], "draft");
    assert_eq!(version_meta["usage"], document["archive"]["usage"]);
    assert_eq!(document["archive"]["usage"]["files"], 4);
    assert_eq!(document["archive"]["usage"]["folders"], 1);
    assert_eq!(document["archive"].get("folder"), None);
    assert_eq!(
        document["archive"]["left_out"],
        json!({"count": 1, "names": ["img/.DS_Store"]})
    );
    assert_eq!(
        reply.header("etag"),
        document["resource"]["meta"]["etag"].as_str()
    );
    // It counts, and is not online.
    let bytes = document["archive"]["usage"]["bytes"].as_i64().unwrap();
    assert_eq!(hosted.counted(), 3 + bytes);
    assert_eq!(hosted.served(), ["example.org/garden/index.html"]);
    // It is a version like any other now.
    let more = hosted.upload(&version, "about.html", b"x").await;
    assert_eq!(more.status, 201, "{}", more.text());
    let done = publish(&hosted, &version).await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(
        hosted.served(),
        [
            "about.html",
            "img/empty.txt",
            "img/long.txt",
            "index.html",
            "more.zip"
        ]
        .map(|file| format!("example.org/garden/{file}"))
    );
    let served = hosted.app.sites_dir().join("example.org/garden");
    assert_eq!(std::fs::read(served.join("img/long.txt")).unwrap(), long);
    assert_eq!(
        std::fs::read(served.join("index.html")).unwrap(),
        b"<p>hi</p>"
    );
    assert_eq!(hosted.counted(), bytes + 1);
}

/// #52: `index.html` is a rule for archives. A version of single files needs none, and one from an archive that somebody changed is
/// one of single files.
#[tokio::test]
async fn a_version_that_was_changed_afterwards_needs_no_index() {
    let hosted = with_a_site().await;
    let without = archive(&[Entry::stored("a.txt", b"x"), Entry::stored("b.txt", b"x")]);
    let path = format!("{GARDEN}/archive");
    let refused = hosted
        .app
        .send(request(&hosted.alice, &path, &without))
        .await;
    let problem = refused.problem(422, "archive-refused");
    assert!(
        problem["detail"].as_str().unwrap().contains("index.html"),
        "{problem}"
    );

    let reply = unpack(&hosted, &site([Entry::stored("a.txt", b"x")])).await;
    let version = version_in(&reply);
    let index = format!("{version}/files/index.html");
    let deleted = hosted
        .ask(&hosted.alice, Method::DELETE, &index, None)
        .await;
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    let done = publish(&hosted, &version).await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(hosted.served(), ["example.org/garden/a.txt"]);
}

/// The folder that everything lies in is not part of the paths, and what was reserved for it is given back.
#[tokio::test]
async fn the_folder_around_everything_is_taken_away() {
    let hosted = with_a_site().await;
    let around = archive(&[
        Entry::folder("garden/"),
        Entry::stored("garden/index.html", b"new"),
        Entry::stored("garden/garden/a.txt", b"x"),
        Entry::stored("__MACOSX/garden/._index.html", b"rubbish"),
        Entry::stored(".nojekyll", b""),
        Entry::stored("garden/.gitignore", b"*.log"),
        // A folder with nothing else in it does not become one of the site.
        Entry::stored("garden/empty/.gitkeep", b""),
    ]);
    let reply = unpack(&hosted, &around).await;
    let version = version_in(&reply);
    let archive = &reply.json()["archive"];
    assert_eq!(archive["folder"], "garden");
    assert_eq!(
        archive["usage"],
        json!({"bytes": 4, "files": 2, "folders": 1})
    );
    assert_eq!(
        archive["left_out"],
        json!({"count": 4, "names": ["__MACOSX/garden/._index.html", ".nojekyll", "garden/.gitignore", "garden/empty/.gitkeep"]})
    );
    assert_eq!(
        meta(&hosted, GARDEN).await["version"]["usage"],
        archive["usage"]
    );
    assert_eq!(publish(&hosted, &version).await.status, 200);
    assert_eq!(
        hosted.served(),
        [
            "example.org/garden/garden/a.txt",
            "example.org/garden/index.html"
        ]
    );
}

#[tokio::test]
async fn a_dry_run_reads_and_stores_nothing() {
    let hosted = with_a_site().await;
    put_quotas(&hosted, [3, 3, 1, 2]).await;
    let path = format!("{GARDEN}/archive?dry_run=true");
    let _earlier = hosted.store.calls();
    let good = archive(&[
        Entry::stored("x/index.html", b"new"),
        Entry::stored("x/._index.html", b"y"),
    ]);
    let reply = hosted.app.send(request(&hosted.alice, &path, &good)).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let document = reply.json();
    assert_eq!(document["dry_run"], true);
    assert_eq!(
        document["archive"],
        json!({
            "usage": {"bytes": 3, "files": 1, "folders": 0},
            "folder": "x",
            "left_out": {"count": 1, "names": ["x/._index.html"]},
        })
    );
    // It says the same as the real one about what is wrong.
    let bad = site([Entry::stored("a/../b", b"")]);
    let refused = hosted.app.send(request(&hosted.alice, &path, &bad)).await;
    let problem = refused.problem(422, "archive-refused");
    assert_eq!(
        (&problem["entry"], &problem["reason"]),
        (&json!("a/../b"), &json!("name"))
    );
    // Also about the room of the account: a site has a megabyte, and all together two.
    let large: Vec<u8> = vec![0; 990_000];
    let large = site([Entry::packed("large.bin", &large)]);
    let fits = hosted.app.send(request(&hosted.alice, &path, &large)).await;
    assert_eq!(fits.status, 200, "{}", fits.text());
    assert_eq!(hosted.store.calls(), Vec::<&str>::new());
    hosted.create(MEADOW).await;
    let other = hosted.start(MEADOW).await;
    assert_eq!(
        hosted
            .upload(&other, "a.bin", &ZEROS[..995_000])
            .await
            .status,
        201
    );
    let full = hosted.app.send(request(&hosted.alice, &path, &large)).await;
    full.assert_problem(409, "limit-reached");
    assert!(
        full.text().contains("2000000 bytes together"),
        "{}",
        full.text()
    );
    let _dropped = hosted
        .ask(&hosted.alice, Method::DELETE, MEADOW, None)
        .await;
    nothing_is_left(&hosted, "dry run").await;
}

/// The dry run counts to the byte as the real one does: what is there, and 4096 bytes on top of each file.
#[tokio::test]
async fn a_dry_run_knows_what_fits() {
    let hosted = with_a_site().await;
    put_quotas(&hosted, [3, 3, 1, 1]).await;
    let path = format!("{GARDEN}/archive?dry_run=true");
    // The published page has 3 bytes, the new one 9.
    let left = 1_000_000 - (3 + 4096) - (9 + 4096) - 4096;
    for (size, status) in [(left, 200), (left + 1, 409)] {
        let archive = site([Entry::packed("a.bin", &ZEROS[..size])]);
        let reply = hosted
            .app
            .send(request(&hosted.alice, &path, &archive))
            .await;
        assert_eq!(reply.status, status, "{}", reply.text());
    }
    let fits = site([Entry::packed("a.bin", &ZEROS[..left])]);
    let _version = version_in(&unpack(&hosted, &fits).await);
}

/// The folder that everything lies in needs its room until all files are there, whether they are stored or not.
#[tokio::test]
async fn a_dry_run_counts_the_folder_that_goes() {
    let hosted = with_a_site().await;
    put_quotas(&hosted, [3, 3, 1, 1]).await;
    let left = 1_000_000 - (3 + 4096) - 3 * 4096;
    for (size, dry, real) in [(left + 1, 409, 409), (left, 200, 201)] {
        let archive = archive(&[
            Entry::stored("garden/index.html", b""),
            Entry::packed("garden/a.bin", &ZEROS[..size]),
        ]);
        for (path, status) in [("archive?dry_run=true", dry), ("archive", real)] {
            let path = format!("{GARDEN}/{path}");
            let reply = hosted
                .app
                .send(request(&hosted.alice, &path, &archive))
                .await;
            assert_eq!(reply.status, status, "{size} {path}: {}", reply.text());
        }
    }
}

/// Everything that is refused says which entry it was, and leaves nothing.
#[tokio::test]
async fn a_bad_archive_leaves_nothing() {
    let hosted = with_a_site().await;
    let whole = site([Entry::stored("a.txt", b"abc")]);
    let cut = whole.get(..whole.len() - 5).unwrap().to_vec();
    let bomb: Vec<u8> = vec![0; 40_000_000];
    let link = Entry::stored("link", b"/etc/passwd").with(|entry| entry.mode = LINK);
    // What Info-ZIP writes for a hard link: the name of the other file.
    let hard = Entry::stored("hard", b"").both(|said| {
        said.extra = field(0x000d, b"0000000000000000index.html");
    });
    let encrypted = Entry::stored("secret", b"x").both(|said| said.flags |= 1);
    let cases = [
        ("slip", site([Entry::stored("../x", b"x")]), Some("../x")),
        (
            "root",
            site([Entry::stored("/etc/x", b"x")]),
            Some("/etc/x"),
        ),
        (
            "backslash",
            site([Entry::stored("a\\x", b"x")]),
            Some("a\\x"),
        ),
        ("link", site([link]), Some("link")),
        ("hard link", site([hard]), Some("hard")),
        ("encrypted", site([encrypted]), Some("secret")),
        (
            "twice",
            site([Entry::stored("a.txt", b"x"), Entry::stored("a.txt", b"y")]),
            Some("a.txt"),
        ),
        (
            "case",
            site([Entry::stored("a.txt", b"x"), Entry::stored("A.txt", b"y")]),
            Some("A.txt"),
        ),
        (
            "script",
            site([Entry::stored("run.php", b"x")]),
            Some("run.php"),
        ),
        (
            "bomb",
            site([Entry::packed("zero.bin", &bomb)]),
            Some("zero.bin"),
        ),
        ("no page", archive(&[Entry::stored("a.html", b"x")]), None),
        ("cut off", cut, None),
        ("nothing", Vec::new(), None),
        ("tar", vec![b'a'; 1024], None),
    ];
    for (what, archive, entry) in cases {
        let reply = unpack(&hosted, &archive).await;
        let problem = reply.problem(422, "archive-refused");
        assert_eq!(
            problem.get("entry"),
            entry.map(Value::from).as_ref(),
            "{what}"
        );
        nothing_is_left(&hosted, what).await;
    }
    // Only the published version is in the audit log: nothing else happened.
    assert_eq!(hosted.actors("site.published").len(), 1);
    // After all of them a good one works.
    let version = version_in(&unpack(&hosted, &whole).await);
    assert_eq!(publish(&hosted, &version).await.status, 200);
}

/// The room of the account is asked for as the files come out, whatever the archive says about their sizes.
#[tokio::test]
async fn an_archive_that_is_too_much_ends_in_the_middle() {
    let hosted = with_a_site().await;
    put_quotas(&hosted, [10, 10, 1, 2]).await;
    let half: Vec<u8> = vec![0; 500_000];
    let files = |number: usize| {
        site((0..number).map(|index| Entry::packed(&format!("{index}.bin"), &half).later()))
    };
    // More than a site can have, and the account has room.
    let reply = unpack(&hosted, &files(3)).await;
    let problem = reply.problem(409, "limit-reached");
    assert_eq!(problem["entry"], "1.bin");
    nothing_is_left(&hosted, "site").await;
    put_quotas(&hosted, [10, 10, 1, 1]).await;
    // Not more, but the account has another one.
    hosted.create(MEADOW).await;
    let other = hosted.start(MEADOW).await;
    assert_eq!(
        hosted
            .upload(&other, "a.bin", &ZEROS[..400_000])
            .await
            .status,
        201
    );
    let _earlier = hosted.store.calls();
    let nearly = site([
        Entry::packed("0.bin", &half),
        Entry::packed("1.bin", &half[..300_000]),
    ]);
    let reply = unpack(&hosted, &nearly).await;
    reply.assert_problem(409, "limit-reached");
    assert!(
        reply.text().contains("1000000 bytes together"),
        "{}",
        reply.text()
    );
    // It began, and ended before the last file was stored.
    let calls = hosted.store.calls();
    assert!(
        calls.contains(&"put") && !calls.contains(&"usage"),
        "{calls:?}"
    );
    let _dropped = hosted
        .ask(&hosted.alice, Method::DELETE, MEADOW, None)
        .await;
    nothing_is_left(&hosted, "account").await;
    // Too many files, and too many directories.
    let many = site((0..10).map(|index| Entry::stored(&format!("{index}.txt"), b"")));
    let problem = unpack(&hosted, &many).await.problem(409, "limit-reached");
    assert_eq!(problem["entry"], "9.txt");
    nothing_is_left(&hosted, "files").await;
    // A site can have this much: what was reserved ahead does not stand in the way.
    let version = version_in(&unpack(&hosted, &files(1)).await);
    assert_eq!(publish(&hosted, &version).await.status, 200);
    assert_eq!(hosted.counted(), 500_009);
}

/// More than is reserved at once, in bytes, files and directories.
#[tokio::test]
async fn a_large_folder_is_reserved_in_parts() {
    let hosted = with_a_site().await;
    let large: Vec<u8> = (0..9_000_000_u32)
        .map(|index| index.wrapping_mul(2_654_435_761).to_le_bytes()[3])
        .collect();
    let small = (0..700).map(|index| Entry::stored(&format!("d{index}/a.txt"), b"x"));
    let all = site(small.chain([Entry::stored("large.bin", &large)]));
    let reply = unpack(&hosted, &all).await;
    let version = version_in(&reply);
    let usage = json!({"bytes": 9_000_709, "files": 702, "folders": 700});
    assert_eq!(reply.json()["archive"]["usage"], usage);
    // Exactly what it takes is counted in the end.
    assert_eq!(meta(&hosted, GARDEN).await["version"]["usage"], usage);
    assert_eq!(hosted.counted(), 9_000_712);
    assert_eq!(publish(&hosted, &version).await.status, 200);
    let stored = hosted.app.sites_dir().join("example.org/garden/large.bin");
    // Without nine million numbers when it is not.
    let same = std::fs::read(stored).unwrap() == large;
    assert!(same);
}

const AROUND: [(&str, &[u8]); 2] = [("x/index.html", b"new"), ("x/a.txt", b"abc")];

/// An archive whose version goes through every step: one folder with two files.
fn around() -> Vec<u8> {
    archive(&AROUND.map(|(name, content)| Entry::stored(name, content)))
}

/// Killed at every step, there is no version after the next start, and what is served stays.
#[test]
fn a_kill_at_every_step_leaves_no_version() {
    for operation in ["create", "put", "lift", "usage"] {
        for when in [When::Before, When::After] {
            let step = format!("{operation} {when:?}");
            let hosted = killed(async {
                let hosted = with_a_site().await;
                let gate = hosted.store.hold(operation, when);
                let path = format!("{GARDEN}/archive");
                let _running = send(&hosted, request(&hosted.alice, &path, &around()));
                gate.arrived().await;
                let state = meta(&hosted, GARDEN).await["version"]["state"].clone();
                assert_eq!(state, "receiving", "{step}");
                hosted
            });
            runtime().block_on(async {
                let hosted = hosted.restarted().await;
                nothing_is_left(&hosted, &step).await;
                let version = version_in(&unpack(&hosted, &around()).await);
                assert_eq!(publish(&hosted, &version).await.status, 200, "{step}");
                assert_eq!(hosted.counted(), 6, "{step}");
            });
        }
    }
}

/// The same when the disk fails: the client gets an answer, and no path of the server.
#[tokio::test]
async fn a_broken_disk_leaves_no_version() {
    for operation in ["create", "put", "lift", "usage"] {
        for when in [When::Before, When::After] {
            let step = format!("{operation} {when:?}");
            let hosted = with_a_site().await;
            hosted.store.fail(operation, Fault::Broken(when));
            let reply = unpack(&hosted, &around()).await;
            reply.assert_problem(503, "storage-unavailable");
            assert!(!reply.text().contains("/secret/path"), "{step}");
            assert_eq!(hosted.logged("unpacking an archive"), 1, "{step}");
            nothing_is_left(&hosted, &step).await;
        }
    }
}

/// The version is dropped although the database cannot say so: nobody can publish it, and the next start drops it.
#[tokio::test]
async fn a_version_that_cannot_be_dropped_is_dropped_at_the_next_start() {
    let hosted = with_a_site().await;
    hosted.app.sql(
        "CREATE TRIGGER broken BEFORE INSERT ON site_removals BEGIN SELECT RAISE(ABORT, 'broken'); END",
    );
    let refused = unpack(&hosted, &site([Entry::stored("../x", b"")])).await;
    refused.assert_problem(422, "archive-refused");
    let version = meta(&hosted, GARDEN).await["version"].clone();
    assert_eq!(version["state"], "receiving");
    let version = format!("{GARDEN}/versions/{}", version["id"].as_str().unwrap());
    publish(&hosted, &version)
        .await
        .assert_problem(409, "conflict");
    hosted.app.sql("DROP TRIGGER broken");
    let hosted = hosted.restarted().await;
    nothing_is_left(&hosted, "restarted").await;
}

/// The client goes away in the middle, on a real connection.
#[tokio::test]
async fn an_archive_that_is_cut_off_leaves_nothing() {
    let hosted = with_a_site().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = hosted.app.router.clone();
    let _server = tokio::spawn(async move { axum::serve(listener, router).await });
    let whole = site([Entry::stored("a.txt", b"abc")]);
    let mut head = format!(
        "POST {GARDEN}/archive HTTP/1.1\r\nhost: app.example.com\r\ncontent-type: application/zip\r\ncontent-length: {}\r\n",
        whole.len()
    );
    for (name, value) in hosted.alice.write_headers() {
        for part in [name.as_str(), ": ", &value, "\r\n"] {
            head.push_str(part);
        }
    }
    let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
    client
        .write_all(format!("{head}\r\n").as_bytes())
        .await
        .unwrap();
    client.write_all(&whole[..whole.len() / 2]).await.unwrap();
    eventually(|| !hosted.unserved().is_empty()).await;
    // While it comes there is a version, and what it takes counts.
    assert!(hosted.counted() > 3);
    assert_eq!(meta(&hosted, GARDEN).await["version"]["state"], "receiving");
    drop(client);
    eventually(|| hosted.counted() == 3).await;
    nothing_is_left(&hosted, "cut off").await;
}

#[tokio::test]
async fn an_archive_that_does_not_come_ends() {
    let limits = UploadLimits {
        idle: Duration::from_millis(50),
        ..UploadLimits::default()
    };
    let hosted = Hosted::with_uploads(limits).await;
    hosted.publish(GARDEN, b"one").await;
    let whole: &'static [u8] = Box::leak(site([]).into_boxed_slice());
    let (first, rest) = whole.split_at(40);
    let path = format!("{GARDEN}/archive");
    let sent = |announced: usize, pieces: Vec<Piece>| {
        let mut sent = request(&hosted.alice, &path, b"");
        let length = announced.to_string().parse().unwrap();
        let _old = sent.headers_mut().insert("content-length", length);
        *sent.body_mut() = Script::body(pieces);
        sent
    };
    let pause = || Piece::Pause(Duration::from_hours(1));
    let stalled = sent(
        whole.len(),
        vec![Piece::Data(first), pause(), Piece::Data(rest)],
    );
    let reply = hosted.app.send(stalled).await;
    reply.assert_problem(503, "timeout");
    nothing_is_left(&hosted, "stalled").await;
    // Less than announced, and more.
    let short = sent(whole.len() + 1, vec![Piece::Data(whole)]);
    let reply = hosted.app.send(short).await;
    reply.assert_problem(400, "bad-request");
    nothing_is_left(&hosted, "short").await;
    let long = sent(whole.len() - 1, vec![Piece::Data(whole)]);
    let reply = hosted.app.send(long).await;
    reply.assert_problem(400, "bad-request");
    nothing_is_left(&hosted, "long").await;
    // In two parts with little time between them it is fine.
    let slow = sent(
        whole.len(),
        vec![
            Piece::Data(first),
            Piece::Pause(Duration::from_millis(5)),
            Piece::Data(rest),
        ],
    );
    assert_eq!(hosted.app.send(slow).await.status, 201);
}

/// Before its first file is there too: the answer says why, and not that the version is empty.
#[tokio::test]
async fn a_version_that_has_no_file_yet_is_being_filled() {
    let hosted = with_a_site().await;
    let gate = hosted.store.hold("put", When::Before);
    let path = format!("{GARDEN}/archive");
    let running = send(&hosted, request(&hosted.alice, &path, &around()));
    gate.arrived().await;
    let id = meta(&hosted, GARDEN).await["version"]["id"].clone();
    let version = format!("{GARDEN}/versions/{}", id.as_str().unwrap());
    let early = publish(&hosted, &version).await;
    early.assert_problem(409, "conflict");
    assert!(early.text().contains("archive"), "{}", early.text());
    gate.open();
    assert_eq!(running.await.unwrap().status(), 201);
    assert_eq!(publish(&hosted, &version).await.status, 200);
}

/// Nobody else touches a version that is being filled, but its owner can end it. So this is how a client cancels.
#[tokio::test]
async fn a_version_that_is_being_filled_can_only_be_dropped() {
    let hosted = with_a_site().await;
    let gate = hosted.store.hold("put", When::After);
    let path = format!("{GARDEN}/archive");
    let running = send(&hosted, request(&hosted.alice, &path, &around()));
    gate.arrived().await;
    let version = meta(&hosted, GARDEN).await["version"].clone();
    assert_eq!(version["state"], "receiving");
    let version = format!("{GARDEN}/versions/{}", version["id"].as_str().unwrap());
    let file = hosted.upload(&version, "index.html", b"other").await;
    file.assert_problem(409, "conflict");
    assert!(file.text().contains("archive"), "{}", file.text());
    let file = format!("{version}/files/x/index.html");
    hosted
        .ask(&hosted.alice, Method::DELETE, &file, None)
        .await
        .assert_problem(409, "conflict");
    let early = publish(&hosted, &version).await;
    early.assert_problem(409, "conflict");
    assert!(early.text().contains("archive"), "{}", early.text());
    hosted
        .post(&format!("{GARDEN}/versions"), None)
        .await
        .assert_problem(409, "conflict");
    // One archive of an account at a time, for whatever site.
    hosted.create(MEADOW).await;
    let other = format!("{MEADOW}/archive");
    let second = hosted
        .app
        .send(request(&hosted.alice, &other, &around()))
        .await;
    second.assert_problem(429, "too-many-requests");
    // Somebody else is not in the way, and does not see it.
    hosted
        .ask(&hosted.bob, Method::DELETE, &version, None)
        .await
        .assert_problem(404, "not-found");

    let dropped = hosted
        .ask(&hosted.alice, Method::DELETE, &version, None)
        .await;
    assert_eq!(dropped.status, 200, "{}", dropped.text());
    // Its room is free at once, and nothing comes back.
    assert_eq!(hosted.counted(), 3);
    gate.open();
    assert_eq!(running.await.unwrap().status(), 409);
    nothing_is_left(&hosted, "dropped").await;
    // The place is free again.
    let again = hosted
        .app
        .send(request(&hosted.alice, &other, &around()))
        .await;
    assert_eq!(again.status, 201, "{}", again.text());
}

/// Dropped before its files have a place, and dropped when all of them are there.
#[tokio::test]
async fn a_version_that_is_dropped_at_any_step_stays_dropped() {
    for (operation, when) in [
        ("create", When::Before),
        ("create", When::After),
        ("lift", When::Before),
        ("lift", When::After),
        ("usage", When::After),
    ] {
        let step = format!("{operation} {when:?}");
        let hosted = with_a_site().await;
        let gate = hosted.store.hold(operation, when);
        let path = format!("{GARDEN}/archive");
        let running = send(&hosted, request(&hosted.alice, &path, &around()));
        gate.arrived().await;
        let id = meta(&hosted, GARDEN).await["version"]["id"].clone();
        let version = format!("{GARDEN}/versions/{}", id.as_str().unwrap());
        let dropped = hosted
            .ask(&hosted.alice, Method::DELETE, &version, None)
            .await;
        assert_eq!(dropped.status, 200, "{step}");
        hosted.keep_store().await;
        gate.open();
        assert_eq!(running.await.unwrap().status(), 409, "{step}");
        nothing_is_left(&hosted, &step).await;
    }
}

/// The request goes away and the archive is there: the work goes on.
#[tokio::test]
async fn an_archive_goes_on_without_its_request() {
    let hosted = with_a_site().await;
    let gate = hosted.store.hold("lift", When::Before);
    let path = format!("{GARDEN}/archive");
    let running = send(&hosted, request(&hosted.alice, &path, &around()));
    gate.arrived().await;
    running.abort();
    assert!(running.await.unwrap_err().is_cancelled());
    gate.open();
    // The draft is counted without the folder once it is over.
    eventually(|| {
        hosted.number("SELECT count(*) FROM instance_state WHERE name LIKE 'site_archive:%'") == 0
    })
    .await;
    let version = meta(&hosted, GARDEN).await["version"].clone();
    assert_eq!(version["state"], "draft");
    assert_eq!(
        version["usage"],
        json!({"bytes": 6, "files": 2, "folders": 0})
    );
}

/// The token is checked at every write, not only at the first.
#[tokio::test]
async fn a_token_that_is_revoked_meanwhile_ends_the_archive() {
    let hosted = with_a_site().await;
    let secret = hosted.app.token_for(
        hosted.alice.session.user.id,
        "deploy",
        &["sites:read", "sites:write"],
        None,
    );
    let with_token = |archive: &[u8]| {
        Request::post(format!("{GARDEN}/archive"))
            .header("authorization", bearer(&secret).1)
            .header("content-type", "application/zip")
            .header("content-length", archive.len())
            .body(Body::from(archive.to_vec()))
            .unwrap()
    };
    for (operation, files) in [("create", around()), ("usage", around())] {
        let gate = hosted.store.hold(operation, When::Before);
        let running = send(&hosted, with_token(&files));
        gate.arrived().await;
        hosted
            .app
            .sql("UPDATE api_tokens SET expires_at = 1 WHERE name = 'deploy'");
        gate.open();
        assert_eq!(running.await.unwrap().status(), 401, "{operation}");
        nothing_is_left(&hosted, operation).await;
        hosted
            .app
            .sql("UPDATE api_tokens SET expires_at = NULL WHERE name = 'deploy'");
    }
    let done = hosted.app.send(with_token(&around())).await;
    assert_eq!(done.status, 201, "{}", done.text());
}

#[tokio::test]
async fn what_the_request_lacks_is_said_first() {
    let hosted = with_a_site().await;
    let path = format!("{GARDEN}/archive");
    let good = around();
    let changed = |change: fn(&mut axum::http::HeaderMap)| {
        let mut request = request(&hosted.alice, &path, &good);
        change(request.headers_mut());
        request
    };
    for (request, status, slug) in [
        (
            changed(|headers| drop(headers.remove("content-length"))),
            411,
            "length-required",
        ),
        (
            changed(|headers| drop(headers.insert("content-length", "x".parse().unwrap()))),
            400,
            "bad-request",
        ),
        (
            changed(|headers| drop(headers.remove("content-type"))),
            415,
            "unsupported-media-type",
        ),
        (
            changed(|headers| {
                drop(headers.insert("content-type", "application/gzip".parse().unwrap()));
            }),
            415,
            "unsupported-media-type",
        ),
        (
            changed(|headers| drop(headers.insert("if-match", "\"old\"".parse().unwrap()))),
            412,
            "precondition-failed",
        ),
        (
            changed(|headers| drop(headers.remove("x-csrf-token"))),
            403,
            "csrf-rejected",
        ),
        (request(&hosted.bob, &path, &good), 404, "not-found"),
        (
            request(&hosted.alice, &format!("{path}?dry"), &good),
            400,
            "bad-request",
        ),
    ] {
        let reply = hosted.app.send(request).await;
        reply.assert_problem(status, slug);
        nothing_is_left(&hosted, slug).await;
    }
    // Twice a site and the records: more than that is no archive for one, whatever is in it.
    put_quotas(&hosted, [10, 10, 1, 1]).await;
    let announced = |bytes: u64| {
        let mut request = request(&hosted.alice, &path, &good);
        let length = bytes.to_string().parse().unwrap();
        let _old = request.headers_mut().insert("content-length", length);
        request
    };
    let most = 2_000_000 + 16_777_216;
    let reply = hosted.app.send(announced(most + 1)).await;
    reply.assert_problem(409, "limit-reached");
    assert!(
        reply.text().contains("18777216 bytes at most"),
        "{}",
        reply.text()
    );
    hosted
        .app
        .send(announced(most))
        .await
        .assert_problem(400, "bad-request");
    nothing_is_left(&hosted, "size").await;
    // The ETag of the site goes on with the version.
    let etag = hosted.get(GARDEN).await.header("etag").unwrap().to_owned();
    let mut matching = request(&hosted.alice, &path, &good);
    let _none = matching
        .headers_mut()
        .insert("if-match", etag.parse().unwrap());
    let made = hosted.app.send(matching).await;
    let _version = version_in(&made);
    assert_ne!(made.header("etag").unwrap(), etag);
    // There is a new version now.
    unpack(&hosted, &good).await.assert_problem(409, "conflict");
}

/// Whether the disk has room is asked for what comes out, and an uploader is told that it is the server's.
#[tokio::test]
async fn an_archive_leaves_room_on_the_disk() {
    let hosted = with_a_site().await;
    hosted.store.free_space(1_005_000_000, Some(1 << 40));
    let half: Vec<u8> = vec![0; 3_000_000];
    let reply = unpack(&hosted, &site([Entry::packed("a.bin", &half)])).await;
    reply.assert_problem(503, "storage-unavailable");
    nothing_is_left(&hosted, "full disk").await;
}

/// The copy of an account has the files that are there, also of a version that is being filled.
#[tokio::test]
async fn a_copy_of_the_account_goes_on_beside_it() {
    let hosted = with_a_site().await;
    let gate = hosted.store.hold("lift", When::Before);
    let path = format!("{GARDEN}/archive");
    let running = send(&hosted, request(&hosted.alice, &path, &around()));
    gate.arrived().await;
    let copy = "/api/v1/account/export?files=true";
    let copy = hosted.post(copy, None).await;
    assert_eq!(copy.status, 200, "{}", copy.text());
    let copy = crate::unzip::read(&copy.body).unwrap();
    let contents: Vec<&[u8]> = copy.files.values().map(|file| &file[..]).collect();
    assert!(contents.contains(&&b"one"[..]), "{:?}", copy.order);
    gate.open();
    assert_eq!(running.await.unwrap().status(), 201);
}

/// Neither a site nor a file of it is named to the operator.
#[tokio::test]
async fn the_log_names_no_entry() {
    let hosted = with_a_site().await;
    let private = [Entry::stored("private-diary.html", b"x")];
    hosted.store.fail("put", Fault::Broken(When::After));
    unpack(&hosted, &site(private.clone()))
        .await
        .assert_problem(503, "storage-unavailable");
    let twice = [private.clone(), private].concat();
    unpack(&hosted, &site(twice))
        .await
        .assert_problem(422, "archive-refused");
    hosted.store.fail(
        "put",
        Fault::Instead(|| StorageError::Foreign {
            path: "private-diary.html".to_owned(),
        }),
    );
    let foreign = unpack(&hosted, &site([])).await;
    foreign.assert_problem(503, "storage-unavailable");
    let metrics = hosted.app.get("/metrics").await.text();
    let log = hosted.log.text();
    assert!(log.contains("unpacking an archive"), "{log}");
    for name in ["private-", "garden", "/secret/path"] {
        assert!(!log.contains(name), "in the log: {name}");
        assert!(!metrics.contains(name), "in the metrics: {name}");
    }
}

/// Every place is taken by an account of its own, and one more waits.
#[tokio::test]
async fn only_so_many_archives_are_unpacked_at_once() {
    let hosted = Hosted::new().await;
    let mut held = Vec::new();
    for number in 0..9 {
        let who = hosted.app.login(&format!("guest-{number}"), Role::User);
        let path = format!("/api/v1/sites/example.org/site-{number}");
        let body = json!({"visibility": "internal"});
        let made = hosted.ask(&who, Method::PUT, &path, Some(body)).await;
        assert_eq!(made.status, 201, "{}", made.text());
        let request = request(&who, &format!("{path}/archive"), &around());
        if number == 8 {
            let refused = hosted.app.send(request).await;
            refused.assert_problem(429, "too-many-requests");
            assert!(refused.header("retry-after").is_some());
            continue;
        }
        let gate = hosted.store.hold("create", When::Before);
        let running = send(&hosted, request);
        gate.arrived().await;
        held.push((gate, running));
    }
    for (gate, running) in held {
        gate.open();
        assert_eq!(running.await.unwrap().status(), 201);
    }
}

/// The admin sets what archives may take.
async fn put_settings(hosted: &Hosted, [ratio, all, own]: [u32; 3]) {
    let document = json!({"ratio": ratio, "at_once": all, "at_once_per_account": own});
    let path = "/api/v1/settings/archives";
    let reply = hosted
        .ask(&hosted.root, Method::PUT, path, Some(document))
        .await;
    assert!(reply.status.is_success(), "{}", reply.text());
}

/// A dry run, an upload and what the account is told go by the same number, and an archive that has begun goes on as it began.
#[tokio::test]
async fn the_ratio_of_the_settings_counts_from_the_next_archive_on() {
    let hosted = with_a_site().await;
    let zeros = vec![0; 19_000_000];
    let packed = site([Entry::packed("zero.bin", &zeros)]);
    let path = format!("{GARDEN}/archive");
    let dry = format!("{path}?dry_run=true");
    let ratio = async || hosted.get("/api/v1/hosting").await.json()["archives"]["ratio"].clone();
    for (settings, said) in [(None, 100), (Some([20, 8, 1]), 20)] {
        if let Some(settings) = settings {
            put_settings(&hosted, settings).await;
        }
        assert_eq!(ratio().await, said);
        for path in [&dry, &path] {
            let request = request(&hosted.alice, path, &packed);
            let problem = hosted
                .app
                .send(request)
                .await
                .problem(422, "archive-refused");
            assert_eq!(problem["reason"], "ratio", "{problem}");
            let detail = problem["detail"].as_str().unwrap();
            assert!(
                detail.ends_with(&format!("it can be {said} times its size")),
                "{detail}"
            );
        }
        nothing_is_left(&hosted, "refused").await;
    }
    put_settings(&hosted, [1000, 8, 1]).await;
    assert_eq!(ratio().await, 1000);
    let tried = hosted.app.send(request(&hosted.alice, &dry, &packed)).await;
    assert_eq!(tried.status, 200, "{}", tried.text());
    let gate = hosted.store.hold("create", When::Before);
    let running = send(&hosted, request(&hosted.alice, &path, &packed));
    gate.arrived().await;
    put_settings(&hosted, [20, 1, 1]).await;
    gate.open();
    assert_eq!(running.await.unwrap().status(), 201);
}

/// Lower numbers take no place away. They count for whoever comes next.
#[tokio::test]
async fn places_for_archives_are_a_setting() {
    let hosted = with_a_site().await;
    hosted.create(MEADOW).await;
    let shed = "/api/v1/sites/example.org/shed";
    hosted.create(shed).await;
    let carol = hosted.app.login("carol", Role::User);
    let body = json!({"visibility": "internal"});
    let foreign = "/api/v1/sites/example.org/carols";
    let made = hosted.ask(&carol, Method::PUT, foreign, Some(body)).await;
    assert_eq!(made.status, 201, "{}", made.text());
    let refused = async |who: &Browser, site: &str| {
        let request = request(who, &format!("{site}/archive"), &around());
        let problem = hosted
            .app
            .send(request)
            .await
            .problem(429, "too-many-requests");
        problem["detail"].as_str().unwrap().to_owned()
    };

    put_settings(&hosted, [100, 2, 2]).await;
    assert_eq!(
        hosted.get("/api/v1/hosting").await.json()["archives"],
        json!({"ratio": 100, "free_bytes": 16_000_000, "at_once": 2})
    );
    let mut held = Vec::new();
    for site in [GARDEN, MEADOW] {
        let gate = hosted.store.hold("create", When::Before);
        let path = format!("{site}/archive");
        let running = send(&hosted, request(&hosted.alice, &path, &around()));
        gate.arrived().await;
        held.push((gate, running));
    }
    let detail = refused(&carol, foreign).await;
    assert!(
        detail.starts_with("2 archives are running, and the server takes 2 at once"),
        "{detail}"
    );
    put_settings(&hosted, [100, 1, 1]).await;
    let detail = refused(&hosted.alice, shed).await;
    assert!(
        detail.starts_with("2 archives of this account are running, and 1 can at once"),
        "{detail}"
    );
    let mut number = 2;
    for (gate, running) in held {
        assert!(
            refused(&carol, foreign)
                .await
                .starts_with(&number.to_string())
        );
        gate.open();
        assert_eq!(running.await.unwrap().status(), 201);
        number -= 1;
    }
    let done = hosted
        .app
        .send(request(&carol, &format!("{foreign}/archive"), &around()))
        .await;
    assert_eq!(done.status, 201, "{}", done.text());
}

/// Nobody guesses the limits: no archive is taken until an admin has written the group again. Everything else goes on.
#[tokio::test]
async fn settings_that_cannot_be_read_take_no_archive() {
    let hosted = with_a_site().await;
    put_settings(&hosted, [100, 8, 1]).await;
    hosted.tamper("UPDATE resources SET body = '{}' WHERE key = 'archives'");
    let path = format!("{GARDEN}/archive");
    for path in [&path, &format!("{path}?dry_run=true")] {
        let request = request(&hosted.alice, path, &around());
        let reply = hosted.app.send(request).await;
        assert_eq!(reply.status, 500, "{}", reply.text());
    }
    nothing_is_left(&hosted, "unreadable").await;
    let version = hosted.version(GARDEN, b"two").await;
    let dropped = hosted
        .ask(&hosted.alice, Method::DELETE, &version, None)
        .await;
    assert_eq!(dropped.status, 200, "{}", dropped.text());
    put_settings(&hosted, [100, 8, 1]).await;
    let _version = version_in(&unpack(&hosted, &around()).await);
}

/// The archives share a memory for their names. One that finds too little left of it ends like any other that is refused, and can come again.
#[tokio::test]
async fn an_archive_without_memory_leaves_nothing() {
    // Enough for one of these, and not for two.
    let hosted = Hosted::with_archive_memory(45_000).await;
    hosted.publish(GARDEN, b"one").await;
    let many =
        |number: usize| site((0..number).map(|index| Entry::stored(&format!("{index}.txt"), b"x")));
    let made = hosted
        .ask(
            &hosted.bob,
            Method::PUT,
            "/api/v1/sites/example.org/bobs",
            Some(json!({"visibility": "internal"})),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.text());
    // The names of a version are in the store until it is done with it.
    let gate = hosted.store.hold("usage", When::Before);
    let path = "/api/v1/sites/example.org/bobs/archive";
    let running = send(&hosted, request(&hosted.bob, path, &many(20)));
    gate.arrived().await;
    let (counted, served) = (hosted.counted(), hosted.served());
    let refused = unpack(&hosted, &many(20)).await;
    let problem = refused.problem(429, "too-many-requests");
    assert!(
        problem["detail"]
            .as_str()
            .unwrap()
            .contains("no memory left"),
        "{problem}"
    );
    // The other one is still there, and nothing of this one is.
    assert_eq!(meta(&hosted, GARDEN).await.get("version"), None);
    assert_eq!((hosted.counted(), hosted.served()), (counted, served));
    gate.open();
    assert_eq!(running.await.unwrap().status(), 201);
    let _version = version_in(&unpack(&hosted, &many(20)).await);
    // A dry run keeps the names too.
    let dry = format!("{GARDEN}/archive?dry_run=true");
    hosted.create(MEADOW).await;
    let dry = dry.replace("garden", "meadow");
    let reply = hosted
        .app
        .send(request(&hosted.alice, &dry, &many(60)))
        .await;
    reply.assert_problem(429, "too-many-requests");
}

/// The memory for the names is given back when the archive is over, so the store has to forget them before: after a success and after a
/// refusal.
#[tokio::test]
async fn the_store_forgets_the_names_before_the_archive_is_over() {
    let hosted = with_a_site().await;
    let path = format!("{GARDEN}/archive");
    let broken = site([Entry::stored("a/../b", b"x")]);
    for (archive, status) in [(broken, 422), (around(), 201)] {
        let gate = hosted.store.hold("forget", When::Before);
        let running = send(&hosted, request(&hosted.alice, &path, &archive));
        gate.arrived().await;
        assert!(!running.is_finished());
        gate.open();
        assert_eq!(running.await.unwrap().status(), status);
    }
    let id = meta(&hosted, GARDEN).await["version"]["id"].clone();
    let version = format!("{GARDEN}/versions/{}", id.as_str().unwrap());
    assert_eq!(publish(&hosted, &version).await.status, 200);
    // When that fails the version is there all the same, and the store forgets them later.
    hosted.store.fail("forget", Fault::Broken(When::Before));
    let version = version_in(&unpack(&hosted, &around()).await);
    assert_eq!(publish(&hosted, &version).await.status, 200);
}

/// Few files at once, and a second for each more.
fn slow(burst: i64) -> Pace {
    Pace {
        interval_ms: 1000,
        burst,
        overdraft: 1000,
    }
}

/// `number` files and the page.
fn files(number: usize) -> Vec<u8> {
    site((0..number).map(|index| Entry::stored(&format!("{index}.txt"), b"x")))
}

/// Archives, for real and as a dry run, wait for so many seconds, and nothing of them comes to the store.
async fn waits(hosted: &Hosted, seconds: &str) {
    let _before = hosted.store.calls();
    for query in ["", "?dry_run=true"] {
        let path = format!("{GARDEN}/archive{query}");
        let request = request(&hosted.alice, &path, &files(0));
        let reply = hosted.app.send(request).await;
        assert_eq!(reply.header("retry-after"), Some(seconds), "{query}");
        let problem = reply.problem(429, "too-many-requests");
        let detail = problem["detail"].as_str().unwrap();
        assert!(
            detail.contains("Nothing of this archive was unpacked"),
            "{detail}"
        );
    }
    assert_eq!(hosted.store.calls(), Vec::<&str>::new());
    assert_eq!(meta(hosted, GARDEN).await.get("version"), None);
}

/// #544: an archive goes through however many files it has when the account can send one more. Then everything waits until that is made up for.
#[tokio::test]
async fn an_archive_is_not_stopped_by_the_pace_of_files() {
    let hosted = Hosted::with_file_pace(slow(4)).await;
    hosted.publish(GARDEN, b"one").await;
    let path = format!("{GARDEN}/archive");
    // A dry run writes nothing, so it counts nothing.
    for _ in 0..3 {
        let dry = format!("{path}?dry_run=true");
        let reply = hosted
            .app
            .send(request(&hosted.alice, &dry, &files(20)))
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
    }
    let version = version_in(&unpack(&hosted, &files(20)).await);
    // The page before, and 21 files; four of them were free, and the next one needs a second of its own.
    let refused = hosted.upload(&version, "more.txt", b"x").await;
    assert_eq!(refused.header("retry-after"), Some("19"));
    refused.assert_problem(429, "too-many-requests");
    assert_eq!(publish(&hosted, &version).await.status, 200);
    waits(&hosted, "19").await;
    hosted.app.clock.advance(18_999);
    waits(&hosted, "1").await;
    hosted.app.clock.advance(1);
    let version = version_in(&unpack(&hosted, &files(1)).await);
    let dropped = hosted
        .ask(&hosted.alice, Method::DELETE, &version, None)
        .await;
    assert_eq!(dropped.status, 200, "{}", dropped.text());
    // What is dropped has been written all the same.
    waits(&hosted, "2").await;
    // Others do not wait for this account.
    let bobs = "/api/v1/sites/example.org/bobs";
    let body = json!({"visibility": "internal"});
    let made = hosted.ask(&hosted.bob, Method::PUT, bobs, Some(body)).await;
    assert_eq!(made.status, 201, "{}", made.text());
    let reply = hosted
        .app
        .send(request(&hosted.bob, &format!("{bobs}/archive"), &files(1)))
        .await;
    assert_eq!(reply.status, 201, "{}", reply.text());
}

/// #544: whoever lets archives fail in the middle, or drops them while they are unpacked, has made these files too.
#[tokio::test]
async fn an_archive_that_fails_has_counted() {
    let hosted = Hosted::with_file_pace(slow(1)).await;
    hosted.create(GARDEN).await;
    // The large file comes out in several parts, so what is before it is stored when the fault comes.
    let large = vec![7; 200_000];
    let broken = site([
        Entry::stored("a/b/small.txt", b"x"),
        Entry::stored("large.bin", &large),
        Entry::stored("a/../b", b"x"),
    ]);
    unpack(&hosted, &broken)
        .await
        .assert_problem(422, "archive-refused");
    // Three files and two directories.
    waits(&hosted, "5").await;
    hosted.app.clock.advance(5000);

    let gate = hosted.store.hold("put", When::Before);
    let path = format!("{GARDEN}/archive");
    let running = send(&hosted, request(&hosted.alice, &path, &files(9)));
    gate.arrived().await;
    let id = meta(&hosted, GARDEN).await["version"]["id"].clone();
    let version = format!("{GARDEN}/versions/{}", id.as_str().unwrap());
    let dropped = hosted
        .ask(&hosted.alice, Method::DELETE, &version, None)
        .await;
    assert_eq!(dropped.status, 200, "{}", dropped.text());
    hosted.keep_store().await;
    gate.open();
    assert_eq!(running.await.unwrap().status(), 409);
    waits(&hosted, "10").await;
}

/// #544: whoever has much to make up for can take a site offline, publish, drop a version and delete, however often archives were refused meanwhile.
#[tokio::test]
async fn what_has_no_pace_goes_on_while_files_are_made_up_for() {
    let hosted = Hosted::with_file_pace(slow(2)).await;
    hosted.publish(GARDEN, b"one").await;
    let version = version_in(&unpack(&hosted, &files(20)).await);
    // More often than an account can change its sites.
    for _ in 0..151 {
        let path = format!("{GARDEN}/archive");
        for query in ["", "?dry_run=true"] {
            let request = request(&hosted.alice, &format!("{path}{query}"), &files(0));
            let reply = hosted.app.send(request).await;
            assert_eq!(reply.header("retry-after"), Some("21"), "{}", reply.text());
        }
    }
    assert_eq!(publish(&hosted, &version).await.status, 200);
    let down = hosted.post(&format!("{GARDEN}/take-down"), None).await;
    assert_eq!(down.status, 200, "{}", down.text());
    let version = hosted.start(GARDEN).await;
    for path in [version.as_str(), GARDEN] {
        let gone = hosted.ask(&hosted.alice, Method::DELETE, path, None).await;
        assert_eq!(gone.status, 200, "{path}: {}", gone.text());
    }
    let refused = hosted.upload(&version, "more.txt", b"x").await;
    assert_eq!(refused.header("retry-after"), Some("21"));
}

/// #544: what an account has to make up for can take hours, so a clock that is set back must not make it more, nor one that is set forward less.
#[tokio::test]
async fn a_clock_that_is_set_changes_no_wait() {
    let mut hosted = Hosted::with_file_pace(Pace {
        burst: 1,
        ..FILE_PACE
    })
    .await;
    hosted.create(GARDEN).await;
    let version = version_in(&unpack(&hosted, &files(200)).await);
    // 201 files at ten a second. Nobody is logged in any more after such a change of the clock.
    for (back, passed, wait) in [
        (0, 0, Some("21")),
        (12 * HOUR, 0, Some("21")),
        (-36 * HOUR, 0, Some("21")),
        (0, 20_099, Some("1")),
        (12 * HOUR, 1, None),
    ] {
        hosted.app.clock.set_back(back);
        hosted.app.clock.advance(passed);
        hosted.logins_again();
        let sent = hosted.upload(&version, "more.txt", b"x").await;
        assert_eq!(sent.header("retry-after"), wait, "{back} {passed}");
        assert_eq!(sent.status, if wait.is_some() { 429 } else { 201 });
    }
}

/// #544: directories count for single files as they do in an archive, and only those that are made.
#[tokio::test]
async fn the_directories_of_a_file_count() {
    let hosted = Hosted::with_file_pace(slow(2)).await;
    hosted.create(GARDEN).await;
    let version = hosted.start(GARDEN).await;
    let send = async |file: &str, status: u16, wait: Option<&str>| {
        let reply = hosted.upload(&version, file, b"x").await;
        assert_eq!(reply.status, status, "{file}: {}", reply.text());
        assert_eq!(reply.header("retry-after"), wait, "{file}");
    };
    send("a/b/c/one.txt", 201, None).await;
    send("a/b/c/two.txt", 429, Some("3")).await;
    hosted.app.clock.advance(3000);
    // The directories are there already: this is one file, and one second makes room for the next.
    send("a/b/c/two.txt", 201, None).await;
    send("three.txt", 429, Some("1")).await;
    hosted.app.clock.advance(1000);
    // A name that the store refuses makes none.
    send("a/b/c/one.txt/d/e.txt", 409, None).await;
    send("three.txt", 429, Some("1")).await;
    hosted.app.clock.advance(1000);
    // Nobody knows how far a broken disk came, so all of them count.
    hosted.store.fail("put", Fault::Broken(When::Before));
    send("d/e/four.txt", 503, None).await;
    send("three.txt", 429, Some("3")).await;
    hosted.app.clock.advance(3000);
    // Neither when it became full on the way.
    let full = Fault::Instead(|| StorageError::Full);
    hosted.store.fail("put", full);
    send("f/g/five.txt", 503, None).await;
    send("three.txt", 429, Some("3")).await;
}

/// Whoever has to wait for the files hears that, also when there is no place: the refused archive never asked for one.
#[tokio::test]
async fn an_archive_that_has_to_wait_asks_for_no_place() {
    let hosted = Hosted::with_file_pace(slow(1)).await;
    put_settings(&hosted, [100, 8, 1]).await;
    hosted.create(MEADOW).await;
    let version = hosted.start(MEADOW).await;
    hosted.create(GARDEN).await;
    let gate = hosted.store.hold("create", When::Before);
    let path = format!("{GARDEN}/archive");
    let running = send(&hosted, request(&hosted.alice, &path, &files(1)));
    gate.arrived().await;
    let asked = async || {
        let refused = request(&hosted.alice, &path, &files(0));
        let refused = hosted.app.send(refused).await;
        refused.assert_problem(429, "too-many-requests");
        refused.header("retry-after").map(str::to_owned)
    };
    // The only place is taken.
    assert_eq!(asked().await.as_deref(), Some("5"));
    let sent = hosted.upload(&version, "a.txt", b"x").await;
    assert_eq!(sent.status, 201, "{}", sent.text());
    assert_eq!(asked().await.as_deref(), Some("1"));
    gate.open();
    assert_eq!(running.await.unwrap().status(), 201);
}

/// #544: the settings that hold when an archive begins hold for all of it, and two at once overdraw the pace once each.
#[tokio::test]
async fn archives_that_run_at_once_are_made_up_for_together() {
    let hosted = Hosted::with_file_pace(slow(1)).await;
    put_settings(&hosted, [100, 8, 2]).await;
    let mut running = Vec::new();
    for site in [GARDEN, MEADOW] {
        hosted.create(site).await;
        let gate = hosted.store.hold("create", When::Before);
        let path = format!("{site}/archive");
        let sent = send(&hosted, request(&hosted.alice, &path, &files(9)));
        gate.arrived().await;
        running.push((gate, sent));
    }
    put_settings(&hosted, [100, 8, 1]).await;
    put_quotas(&hosted, [1, 1, 1, 100]).await;
    for (gate, sent) in running {
        gate.open();
        assert_eq!(sent.await.unwrap().status(), 201);
    }
    let refused = hosted.app.send(request(
        &hosted.alice,
        &format!("{GARDEN}/archive"),
        &files(0),
    ));
    assert_eq!(refused.await.header("retry-after"), Some("20"));
}
