//! Hosted sites through the API with a real store (H-05, ADR 0057): what an owner, somebody else, an admin and a service
//! account get, what then lies on the disk, and which sites the web server is told about.

use std::sync::Arc;

use axum::body::Body;
use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::hosting::Hosting;
use stuffcloud_app::server::router;
use stuffcloud_app::site_work::keep_time;
use stuffcloud_core::Subdomain;
use stuffcloud_core::session::Role;
use stuffcloud_core::throttle::Pace;
use stuffcloud_core::zone::Zone;
use tower::ServiceExt;

use crate::common::{Policy, Reply, TestApp, bearer};
use crate::hosted::{DAY, Fault, GARDEN, HOUR, Hosted, When, open_zone, put_zone};

const MEADOW: &str = "/api/v1/sites/example.org/meadow";

fn quotas(
    site_files: u32,
    site_folders: u32,
    site_megabytes: u32,
    storage_megabytes: u32,
) -> Value {
    json!({
        "sites_per_account": 5,
        "site_megabytes": site_megabytes,
        "site_files": site_files,
        "site_folders": site_folders,
        "storage_megabytes": storage_megabytes,
    })
}

async fn put_quotas(hosted: &Hosted, document: Value) {
    let reply = hosted
        .ask(
            &hosted.root,
            Method::PUT,
            "/api/v1/settings/quotas",
            Some(document),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.text());
}

fn state(reply: &Reply) -> Value {
    reply.json()["resource"]["meta"]["state"].clone()
}

#[tokio::test]
async fn a_site_from_its_first_file_to_its_end() {
    let mut hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"<h1>one</h1>").await;
    let logo = hosted.upload(&version, "img/logo.svg", b"<svg/>").await;
    assert_eq!(logo.status, 201);
    assert_eq!(
        logo.json(),
        json!({
            "result": "created",
            "file": {"path": "img/logo.svg", "size": 6},
            "usage": {"bytes": 18, "files": 2, "folders": 1},
        })
    );
    let listed = hosted.get(&format!("{version}/files")).await;
    assert_eq!(
        listed.json(),
        json!({"files": [{"path": "img/logo.svg", "size": 6}, {"path": "index.html", "size": 12}]})
    );
    // Nobody sees it yet.
    assert_eq!(hosted.served(), Vec::<String>::new());
    assert_eq!(hosted.routes(), Vec::<String>::new());
    assert_eq!(
        hosted.get(&format!("{GARDEN}/files")).await.json(),
        json!({"files": []})
    );

    let publish = format!("{version}/publish");
    let tried = hosted
        .post(
            &format!("{publish}?dry_run=true"),
            Some(json!({"lifetime": "1d"})),
        )
        .await;
    assert_eq!(
        (tried.status.as_u16(), &tried.json()["dry_run"]),
        (200, &json!(true))
    );
    assert_eq!(hosted.served(), Vec::<String>::new());
    let online = hosted.post(&publish, Some(json!({"lifetime": "1d"}))).await;
    assert_eq!(
        (online.status.as_u16(), state(&online)),
        (200, json!("published"))
    );
    let meta = &online.json()["resource"]["meta"];
    assert_eq!(
        meta["usage"],
        json!({"bytes": 18, "files": 2, "folders": 1})
    );
    assert_eq!(meta["address"], "garden.example.org");
    assert_eq!(meta.get("version"), None);
    let on_disk = [
        "example.org/garden/img/logo.svg",
        "example.org/garden/index.html",
    ];
    assert_eq!(hosted.served(), on_disk);
    assert_eq!(hosted.unserved(), Vec::<String>::new());
    assert_eq!(hosted.routes().len(), 1);
    assert_eq!(
        hosted.get(&format!("{GARDEN}/files")).await.json(),
        listed.json()
    );

    // One pass after its end it is offline, and its files are kept for the grace.
    hosted.app.clock.advance(DAY - 1);
    hosted.logins_again();
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(hosted.routes().len(), 1);
    hosted.app.clock.advance(1);
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(hosted.routes(), Vec::<String>::new());
    assert_eq!(hosted.get(GARDEN).await.json()["meta"]["state"], "expired");
    hosted.keep_store().await;
    assert_eq!(hosted.served(), on_disk);

    // A new end brings it back; after the grace of the second one the app deletes it by itself.
    let longer = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            &format!("{GARDEN}/lifetime"),
            Some(json!({"lifetime": "1d"})),
        )
        .await;
    assert_eq!(
        (longer.status.as_u16(), state(&longer)),
        (200, json!("published"))
    );
    assert_eq!(hosted.routes().len(), 1);
    hosted.app.clock.advance(DAY);
    // Its first end, its second one, and its deletion are in the log.
    let said = |hosted: &Hosted| hosted.logged("sites whose time was over");
    assert_eq!(said(&hosted), 1);
    let mut hours = 0;
    while hosted.db_has_site() {
        keep_time(&hosted.app.state).await.unwrap();
        hosted.app.clock.advance(HOUR);
        hours += 1;
        assert!(hours < 1000, "the site stays for ever");
    }
    assert!(hours > 24, "{hours}");
    assert_eq!(said(&hosted), 3);
    assert_eq!(hosted.served(), on_disk);
    hosted.keep_store().await;
    assert_eq!(hosted.served(), Vec::<String>::new());
    assert_eq!(hosted.unserved(), Vec::<String>::new());
    assert_eq!(hosted.counted(), 0);
}

/// What a write changed: here the state, the end and the version, not the visibility.
#[tokio::test]
async fn a_write_says_what_it_changed() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"one").await;
    let publish = format!("{version}/publish");
    let diff = hosted.post(&publish, Some(json!({}))).await.json()["diff"].clone();
    assert_eq!(
        diff[0],
        json!({"pointer": "/meta/state", "before": "draft", "after": "published"})
    );
    assert_eq!(diff[1]["pointer"], "/meta/expires_at");
    assert_eq!(diff[2]["pointer"], "/meta/version/id");
    assert_eq!(diff.as_array().unwrap().len(), 3);
}

/// Review of #500: a list of files is as bounded as every other one, however many there are.
#[tokio::test]
async fn files_are_listed_in_pages() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.start(GARDEN).await;
    for name in ["b/a.txt", "a.txt", "index.html", "Z.txt"] {
        assert_eq!(hosted.upload(&version, name, b"x").await.status, 201);
    }
    let file = |path: &str| json!({"path": path, "size": 1});
    let all = ["Z.txt", "a.txt", "b/a.txt", "index.html"].map(file);
    let trees = [format!("{version}/files"), format!("{GARDEN}/files")];
    for (index, files) in trees.iter().enumerate() {
        if index == 1 {
            let publish = format!("{version}/publish");
            let done = hosted.post(&publish, Some(json!({}))).await;
            assert_eq!(done.status, 200);
        }
        let page = async |query: &str| hosted.get(&format!("{files}?{query}")).await.json();
        assert_eq!(
            page("limit=2").await,
            json!({"files": all[..2], "next": "a.txt"})
        );
        // The last page says so, also when it is full, and the file it continues after may be gone.
        assert_eq!(
            page("limit=2&after=a.txt").await,
            json!({"files": all[2..]})
        );
        assert_eq!(
            page("after=a.zip&limit=200").await,
            json!({"files": all[2..]})
        );
        assert_eq!(page("after=index.html").await, json!({"files": []}));
        assert_eq!(page("").await, json!({"files": all}));
        for refused in ["limit=0", "limit=201", "path=a", "after=%"] {
            hosted
                .get(&format!("{files}?{refused}"))
                .await
                .assert_problem(400, "bad-request");
        }
    }
}

/// HT-12: the audit log says who published, a person or a token.
#[tokio::test]
async fn the_audit_log_names_who_published() {
    let hosted = Hosted::new().await;
    let alice = hosted.alice.session.user.id;
    hosted.publish(GARDEN, b"one").await;
    let secret = hosted
        .app
        .token_for(alice, "deploy", &["sites:read", "sites:write"], None);
    let token = hosted.number("SELECT id FROM api_tokens");
    let version = hosted.version(GARDEN, b"two").await;
    let published = hosted
        .app
        .call(
            Method::POST,
            &format!("{version}/publish"),
            &[bearer(&secret)],
            Some(&json!({})),
        )
        .await;
    assert_eq!(published.status, 200, "{}", published.text());
    assert_eq!(
        hosted.actors("site.published"),
        [
            format!("user:{alice}/session"),
            format!("user:{alice}/token:{token}")
        ]
    );
}

#[tokio::test]
async fn a_new_version_replaces_the_old_one_whole() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.start(GARDEN).await;
    // What is published stays while the next one is filled.
    assert_eq!(
        hosted.upload(&version, "new.html", b"two").await.status,
        201
    );
    // #52: whoever opens the site has to find a page.
    let publish = format!("{version}/publish");
    let without = hosted.post(&publish, Some(json!({}))).await;
    without.assert_problem(409, "conflict");
    assert!(
        without.text().contains("no index.html"),
        "{}",
        without.text()
    );
    let below = hosted.upload(&version, "new/index.html", b"x").await;
    assert_eq!(below.status, 201);
    let without = hosted.post(&publish, Some(json!({}))).await;
    without.assert_problem(409, "conflict");
    assert_eq!(
        hosted.upload(&version, "index.html", b"two").await.status,
        201
    );
    assert_eq!(hosted.served(), ["example.org/garden/index.html"]);
    let second = hosted.post(&format!("{GARDEN}/versions"), None).await;
    second.assert_problem(409, "conflict");
    let done = hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(
        hosted.served(),
        ["index.html", "new.html", "new/index.html"]
            .map(|file| format!("example.org/garden/{file}"))
    );
    // It is over with the version.
    hosted
        .get(&format!("{version}/files"))
        .await
        .assert_problem(404, "not-found");
    hosted
        .upload(&version, "late.html", b"x")
        .await
        .assert_problem(404, "not-found");
    hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await
        .assert_problem(404, "not-found");
}

#[tokio::test]
async fn files_are_replaced_and_removed() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"one").await;
    let again = hosted.upload(&version, "index.html", b"longer").await;
    assert_eq!(
        (again.status.as_u16(), &again.json()["result"]),
        (200, &json!("updated"))
    );
    assert_eq!(
        again.json()["usage"],
        json!({"bytes": 6, "files": 1, "folders": 0})
    );
    assert_eq!(hosted.counted(), 6);
    let file = format!("{version}/files/index.html");
    let gone = hosted.ask(&hosted.alice, Method::DELETE, &file, None).await;
    assert_eq!(
        (gone.status.as_u16(), gone.json()),
        (
            200,
            json!({
                "result": "deleted",
                "file": {"path": "index.html", "size": 6},
                "usage": {"bytes": 0, "files": 0, "folders": 0},
            })
        )
    );
    assert_eq!(hosted.counted(), 0);
    hosted
        .ask(&hosted.alice, Method::DELETE, &file, None)
        .await
        .assert_problem(404, "not-found");
    // An empty version would take the site away without saying so.
    let empty = hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await;
    empty.assert_problem(409, "conflict");
    assert!(empty.text().contains("has no files"));
    // An empty file is a file.
    assert_eq!(hosted.upload(&version, "empty.txt", b"").await.status, 201);
    // Dropping the version takes its files.
    let dropped = hosted
        .ask(&hosted.alice, Method::DELETE, &version, None)
        .await;
    assert_eq!(dropped.status, 200, "{}", dropped.text());
    hosted.keep_store().await;
    assert_eq!(hosted.unserved(), Vec::<String>::new());
    hosted
        .ask(&hosted.alice, Method::DELETE, &version, None)
        .await
        .assert_problem(404, "not-found");
}

#[tokio::test]
async fn the_name_of_a_deleted_site_is_free_or_held() {
    for (age, held) in [(DAY - 1, false), (DAY, true)] {
        let mut hosted = Hosted::new().await;
        hosted.publish(GARDEN, b"one").await;
        hosted.app.clock.advance(age);
        hosted.logins_again();
        let tried = hosted
            .ask(
                &hosted.alice,
                Method::DELETE,
                &format!("{GARDEN}?dry_run=true"),
                None,
            )
            .await;
        assert_eq!(tried.json().get("name_held_until").is_some(), held, "{age}");
        assert_eq!(tried.json()["dry_run"], true);
        assert_eq!(hosted.get(GARDEN).await.status, 200);
        let deleted = hosted
            .ask(&hosted.alice, Method::DELETE, GARDEN, None)
            .await;
        assert_eq!(deleted.json()["result"], "deleted");
        assert_eq!(
            deleted.json()["name_held_until"],
            tried.json()["name_held_until"]
        );
        assert_eq!(hosted.routes(), Vec::<String>::new());
        let wanted = Some(json!({"visibility": "internal"}));
        // Nobody gets the name while the old files are there, also not its last owner.
        for browser in [&hosted.alice, &hosted.bob] {
            hosted
                .ask(browser, Method::PUT, GARDEN, wanted.clone())
                .await
                .assert_problem(409, "name-taken");
        }
        hosted.keep_store().await;
        assert_eq!(hosted.served(), Vec::<String>::new());
        let other = hosted
            .ask(&hosted.bob, Method::PUT, GARDEN, wanted.clone())
            .await;
        if held {
            other.assert_problem(409, "name-taken");
            let own = hosted.ask(&hosted.alice, Method::PUT, GARDEN, wanted).await;
            assert_eq!(own.status, 201, "{}", own.text());
        } else {
            assert_eq!(other.status, 201, "{}", other.text());
        }
    }
}

#[tokio::test]
async fn a_site_goes_offline_and_comes_back() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    // There is nothing to put up yet.
    hosted
        .post(&format!("{GARDEN}/put-up"), None)
        .await
        .assert_problem(409, "conflict");
    let version = hosted.version(GARDEN, b"one").await;
    assert_eq!(
        hosted
            .post(&format!("{version}/publish"), Some(json!({})))
            .await
            .status,
        200
    );
    let down = hosted.post(&format!("{GARDEN}/take-down"), None).await;
    assert_eq!(
        (down.status.as_u16(), state(&down)),
        (200, json!("unpublished"))
    );
    assert_eq!(hosted.routes(), Vec::<String>::new());
    // Only the route goes; the files stay where they are.
    assert_eq!(hosted.served(), ["example.org/garden/index.html"]);
    let up = hosted.post(&format!("{GARDEN}/put-up"), None).await;
    assert_eq!((up.status.as_u16(), state(&up)), (200, json!("published")));
    assert_eq!(hosted.routes().len(), 1);
}

#[tokio::test]
async fn the_server_draws_a_name() {
    let hosted = Hosted::new().await;
    let body = json!({"zone": "example.org", "visibility": "public"});
    let tried = hosted
        .post("/api/v1/sites?dry_run=true", Some(body.clone()))
        .await;
    assert_eq!(
        (tried.status.as_u16(), &tried.json()["dry_run"]),
        (200, &json!(true))
    );
    assert_eq!(hosted.get("/api/v1/sites").await.json()["sites"], json!([]));
    let made = hosted.post("/api/v1/sites", Some(body)).await;
    assert_eq!(made.status, 201, "{}", made.text());
    let site = made.json()["resource"].clone();
    assert_eq!(
        (&site["visibility"], &site["meta"]["name_chosen"]),
        (&json!("public"), &json!(false))
    );
    let name = site["meta"]["name"].as_str().unwrap();
    assert!(name.len() == 10 && Subdomain::parse(name).is_ok(), "{name}");
    let listed = hosted.get("/api/v1/sites").await.json();
    assert_eq!(listed["sites"][0]["meta"]["name"], name);
    let nowhere = json!({"zone": "example.net", "visibility": "public"});
    hosted
        .post("/api/v1/sites", Some(nowhere))
        .await
        .assert_problem(404, "not-found");
}

/// Nobody gets the address of the app, and an answer about a site names the one that was asked for.
#[tokio::test]
async fn the_address_of_the_app_is_no_site() {
    let hosted = Hosted::new().await;
    let unknown = hosted.get(GARDEN).await;
    unknown.assert_problem(404, "not-found");
    assert!(
        unknown.text().contains("example.org/garden"),
        "{}",
        unknown.text()
    );
    let app = TestApp::at("https://garden.example.org")
        .with_hosting()
        .await;
    put_zone(&app, "example.org", &open_zone());
    let secret = app.service_token("robot", Role::User, &["sites:read", "sites:write"]);
    for (site, status) in [(GARDEN, 409), (MEADOW, 201)] {
        let body = json!({"visibility": "internal"});
        let headers = [bearer(&secret)];
        let made = app.call(Method::PUT, site, &headers, Some(&body)).await;
        assert_eq!(made.status, status, "{}", made.text());
    }
}

/// Every route of an owner, with a body that is right.
fn owner_routes(site: &str) -> Vec<(Method, String, Option<Value>)> {
    let version = format!("{site}/versions/{}", "0".repeat(32));
    vec![
        (Method::GET, site.to_owned(), None),
        (Method::DELETE, site.to_owned(), None),
        (
            Method::PUT,
            format!("{site}/lifetime"),
            Some(json!({"lifetime": "1d"})),
        ),
        (
            Method::PUT,
            format!("{site}/password"),
            Some(json!({"password": "tomatoes in may"})),
        ),
        (Method::DELETE, format!("{site}/password"), None),
        (Method::POST, format!("{site}/take-down"), None),
        (Method::POST, format!("{site}/put-up"), None),
        (Method::GET, format!("{site}/files"), None),
        (Method::POST, format!("{site}/versions"), None),
        (Method::DELETE, version.clone(), None),
        (Method::POST, format!("{version}/publish"), Some(json!({}))),
        (Method::GET, format!("{version}/files"), None),
        (Method::DELETE, format!("{version}/files/index.html"), None),
    ]
}

/// The answer does not tell a stranger that the site exists.
#[tokio::test]
async fn the_site_of_somebody_else_is_an_unknown_one() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.version(GARDEN, b"two").await;
    let zeros = "0".repeat(32);
    let id = version.rsplit('/').next().unwrap();
    for ((method, theirs, body), (_, unknown, _)) in
        owner_routes(GARDEN).into_iter().zip(owner_routes(MEADOW))
    {
        let theirs = theirs.replace(&zeros, id);
        let theirs = hosted
            .ask(&hosted.bob, method.clone(), &theirs, body.clone())
            .await;
        let unknown = hosted
            .ask(&hosted.bob, method.clone(), &unknown, body)
            .await;
        theirs.assert_problem(404, "not-found");
        let same = |reply: &Reply| {
            let mut text = reply.json();
            // The path that was asked for is the client's own.
            text["instance"] = Value::Null;
            text.to_string()
                .replace("garden", "meadow")
                .replace(id, &zeros)
        };
        assert_eq!(same(&theirs), same(&unknown), "{method}");
    }
    let mine = hosted.get(GARDEN).await.json();
    assert_eq!(mine["meta"]["state"], "published");
    // The same for a file, where the size is announced.
    for site in [version.clone(), MEADOW.to_owned() + "/versions/" + &zeros] {
        let path = format!("{site}/files/x.html");
        let request = Hosted::upload_request(&hosted.bob, &path, Some("1"), Body::from("x"));
        hosted
            .app
            .send(request)
            .await
            .assert_problem(404, "not-found");
    }
    assert_eq!(
        hosted.get("/api/v1/sites").await.json()["sites"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let none = hosted
        .ask(&hosted.bob, Method::GET, "/api/v1/sites", None)
        .await;
    assert_eq!(none.json(), json!({"sites": []}));
}

/// SPEC 5.2: the zone decides when a site is made, when it becomes public, and again when it is published.
#[tokio::test]
async fn the_zone_decides_each_time() {
    let hosted = Hosted::new().await;
    let zone = |change: fn(&mut Zone)| {
        let mut zone = open_zone();
        change(&mut zone);
        put_zone(&hosted.app, "example.org", &zone);
    };
    let public = Some(json!({"visibility": "public"}));
    let internal = Some(json!({"visibility": "internal"}));
    zone(|zone| zone.public_sites = false);
    let put = |body: &Option<Value>| hosted.ask(&hosted.alice, Method::PUT, GARDEN, body.clone());
    put(&public).await.assert_problem(403, "forbidden");
    assert_eq!(put(&internal).await.status, 201);
    put(&public).await.assert_problem(403, "forbidden");
    let version = hosted.version(GARDEN, b"one").await;
    let publish = format!("{version}/publish");
    let refusals: [fn(&mut Zone); 3] = [
        |zone| zone.hosting_roles = vec![Role::Admin],
        |zone| zone.hosting_accounts = Some(vec!["bob".to_owned()]),
        |zone| zone.enabled = false,
    ];
    for refusing in refusals {
        zone(refusing);
        hosted
            .post(&publish, Some(json!({})))
            .await
            .assert_problem(403, "forbidden");
        hosted
            .ask(&hosted.alice, Method::PUT, MEADOW, internal.clone())
            .await
            .assert_problem(403, "forbidden");
        let options = hosted.get("/api/v1/hosting").await.json();
        assert_eq!(options["zones"], json!([]));
    }
    assert_eq!(hosted.served(), Vec::<String>::new());
    zone(|_zone| {});
    assert_eq!(put(&public).await.status, 200);
    let done = hosted.post(&publish, Some(json!({}))).await;
    assert_eq!(done.status, 200, "{}", done.text());
}

#[tokio::test]
async fn an_account_learns_what_it_can_host() {
    let hosted = Hosted::new().await;
    let mut options = hosted.get("/api/v1/hosting").await.json();
    let zones = options["zones"].take();
    assert_eq!(zones.as_array().unwrap().len(), 1);
    assert_eq!(zones[0].as_object().unwrap().len(), 3);
    assert_eq!(zones.pointer("/0/domain"), Some(&json!("example.org")));
    assert_eq!(zones[0]["site_base"], "example.org");
    assert_eq!(zones[0]["public_sites"], true);
    assert_eq!(
        options,
        json!({
            "enabled": true,
            "zones": null,
            "default_lifetime": "30d",
            "max_days": 365,
            "grace_days": 7,
            "site_limits": {"bytes": 200_000_000, "files": 5000, "folders": 5000},
            "storage_bytes": 5_000_000_000_u64,
            "storage_used_bytes": 0,
            "entry_bytes": 4096,
            "site_passwords": true,
            "site_password_min_length": 8,
        })
    );
}

/// A version counts for the storage of its account until it is published or dropped, so its owner sees it and can drop it at any time,
/// also where the account cannot host any more.
#[tokio::test]
async fn a_version_can_be_seen_and_dropped_at_any_time() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.version(GARDEN, b"two and three").await;
    let mut zone = open_zone();
    zone.enabled = false;
    zone.hosting_roles = vec![Role::Admin];
    put_zone(&hosted.app, "example.org", &zone);
    let listed = hosted.get("/api/v1/sites").await.json();
    let shown = &listed["sites"][0]["meta"]["version"];
    assert_eq!(shown["state"], "draft");
    assert_eq!(shown["usage"]["bytes"], 13);
    assert!(version.ends_with(shown["id"].as_str().unwrap()));
    let drop = || hosted.ask(&hosted.alice, Method::DELETE, &version, None);
    assert_eq!(drop().await.status, 200);
    let site = hosted.get(GARDEN).await.json();
    assert_eq!(site["meta"].get("version"), None);
    assert_eq!(site["meta"]["usage"]["bytes"], 3);
    drop().await.assert_problem(404, "not-found");
}

/// The limits of #50 that an upload needs, each with the last file that fits and the first that does not.
#[tokio::test]
async fn a_site_has_its_limits() {
    static MEGABYTE: [u8; 1_000_000] = [0; 1_000_000];
    let hosted = Hosted::new().await;
    put_quotas(&hosted, quotas(3, 1, 2, 4)).await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"").await;
    assert_eq!(
        hosted.upload(&version, "a/one.bin", &MEGABYTE).await.status,
        201
    );
    let folder = hosted.upload(&version, "b/two.bin", b"x").await;
    folder.assert_problem(409, "limit-reached");
    assert!(folder.text().contains("1 directories"), "{}", folder.text());
    let bytes = hosted.upload(&version, "a/two.bin", &MEGABYTE).await;
    assert_eq!(bytes.status, 201);
    let bytes = hosted.upload(&version, "index.html", b"x").await;
    bytes.assert_problem(409, "limit-reached");
    assert!(bytes.text().contains("2000000 bytes"), "{}", bytes.text());
    let files = hosted.upload(&version, "a/four.bin", b"").await;
    files.assert_problem(409, "limit-reached");
    assert!(files.text().contains("3 files"), "{}", files.text());
    assert_eq!(hosted.counted(), 2_000_000);

    // All sites together, versions that are not published included.
    hosted.create(MEADOW).await;
    let other = hosted.start(MEADOW).await;
    assert_eq!(hosted.upload(&other, "a.bin", &MEGABYTE).await.status, 201);
    // Three million bytes in four files and a directory, each with 4096 more, and those of the new file.
    let left = 4_000_000 - 3_000_000 - 5 * 4096 - 4096;
    let full = hosted.upload(&other, "b.bin", &MEGABYTE[..=left]).await;
    full.assert_problem(409, "limit-reached");
    for said in ["4000000 bytes", "They take 3020480", "up to 979521 more"] {
        assert!(full.text().contains(said), "{}", full.text());
    }
    // The way out, which works for a smaller version of the same site too.
    let way_out = "drop a version that is not published, or delete a site";
    assert!(full.text().contains(way_out), "{}", full.text());
    let last = hosted.upload(&other, "b.bin", &MEGABYTE[..left]).await;
    assert_eq!(last.status, 201);
    // #503: a file without content takes room as well.
    let empty = hosted.upload(&other, "c.bin", b"").await;
    empty.assert_problem(409, "limit-reached");
    let used = hosted.get("/api/v1/hosting").await.json();
    assert_eq!(used["storage_used_bytes"], 4_000_000);
    assert_eq!(used["storage_bytes"], 4_000_000);
    // Files of a dropped version count for nobody, also before they are deleted.
    assert_eq!(
        hosted
            .ask(&hosted.alice, Method::DELETE, &version, None)
            .await
            .status,
        200
    );
    assert_eq!(hosted.upload(&other, "index.html", b"").await.status, 201);

    // A limit that is lowered meanwhile holds at the publish.
    put_quotas(&hosted, quotas(1, 1, 2, 4)).await;
    let late = hosted
        .post(&format!("{other}/publish"), Some(json!({})))
        .await;
    late.assert_problem(409, "limit-reached");
    let site = hosted.get(MEADOW).await.json();
    assert_eq!(site["meta"]["version"]["state"], "draft");
    assert_eq!(site["meta"]["state"], "draft");
}

/// The limits of `alice` alone, set by the admin while the app runs.
async fn put_limits(hosted: &Hosted, fields: Value) {
    let mut whole = json!({"sites": null, "storage_megabytes": null, "site_megabytes": null, "site_files": null, "site_folders": null});
    for (name, value) in fields.as_object().unwrap() {
        whole[name] = value.clone();
    }
    let path = "/api/v1/admin/users/alice/limits";
    let reply = hosted
        .ask(&hosted.root, Method::PUT, path, Some(whole))
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
}

/// The acceptance criterion of #50, first half: an upload over a limit fails and leaves no files, neither on the disk nor in
/// what the account uses, whichever limit it is and whoever set it.
#[tokio::test]
async fn uploads_exceeding_limits_fail_without_leaving_files() {
    static MEGABYTE: [u8; 1_000_001] = [0; 1_000_001];
    let generous = json!({"sites_per_account": 5, "site_megabytes": 9, "site_files": 9, "site_folders": 9, "storage_megabytes": 9});
    for own in [false, true] {
        for (field, value, file, content) in [
            ("site_megabytes", 1, "b.bin", &MEGABYTE[..]),
            ("site_files", 1, "b.bin", &MEGABYTE[..1]),
            ("site_folders", 1, "a/b/c.bin", &MEGABYTE[..1]),
            ("storage_megabytes", 1, "b.bin", &MEGABYTE[..1_000_000]),
        ] {
            let hosted = Hosted::new().await;
            put_quotas(&hosted, generous.clone()).await;
            hosted.create(GARDEN).await;
            let version = hosted.version(GARDEN, b"one").await;
            let before = (hosted.unserved(), hosted.counted());
            assert_eq!(before.0.len(), 1);
            // The limit changes at runtime, and the next upload has it.
            if own {
                put_limits(&hosted, json!({ field: value })).await;
            } else {
                let mut quotas = generous.clone();
                quotas[field] = json!(value);
                put_quotas(&hosted, quotas).await;
            }
            let refused = hosted.upload(&version, file, content).await;
            refused.assert_problem(409, "limit-reached");
            assert_eq!((hosted.unserved(), hosted.counted()), before, "{field}");
            let used = hosted.get("/api/v1/hosting").await.json();
            assert_eq!(used["storage_used_bytes"], 3 + 4096, "{field}");
            // The second half: the limit is raised again, and the same upload works without a restart.
            if own {
                put_limits(&hosted, json!({})).await;
            } else {
                put_quotas(&hosted, generous.clone()).await;
            }
            let done = hosted.upload(&version, file, content).await;
            assert_eq!(done.status, 201, "{field}: {}", done.text());
        }
    }
}

/// #50: a limit of one account counts at each step for this account alone, and one below what it has deletes nothing.
#[tokio::test]
async fn an_account_has_limits_of_its_own() {
    let hosted = Hosted::new().await;
    put_quotas(&hosted, quotas(1, 1, 1, 1)).await;
    put_limits(
        &hosted,
        json!({"storage_megabytes": 3, "site_megabytes": 2, "site_files": 4, "site_folders": 5}),
    )
    .await;
    let options = hosted.get("/api/v1/hosting").await.json();
    assert_eq!(
        options["site_limits"],
        json!({"bytes": 2_000_000, "files": 4, "folders": 5})
    );
    assert_eq!(options["storage_bytes"], 3_000_000);
    let bobs = hosted
        .ask(&hosted.bob, Method::GET, "/api/v1/hosting", None)
        .await
        .json();
    assert_eq!(
        bobs["site_limits"],
        json!({"bytes": 1_000_000, "files": 1, "folders": 1})
    );
    assert_eq!(bobs["storage_bytes"], 1_000_000);

    // Two files, which nobody else could publish.
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"one").await;
    let second = hosted.upload(&version, "a.txt", b"two").await;
    assert_eq!(second.status, 201, "{}", second.text());
    let publish = format!("{version}/publish");
    let done = hosted.post(&publish, Some(json!({}))).await;
    assert_eq!(done.status, 200, "{}", done.text());
    let served = hosted.served();
    assert_eq!(served.len(), 2);

    let version = hosted.version(GARDEN, b"new").await;
    put_limits(&hosted, json!({"storage_megabytes": 0, "sites": 0})).await;
    let full = hosted.upload(&version, "a.txt", b"").await;
    full.assert_problem(409, "limit-reached");
    let more = json!({"visibility": "internal"});
    hosted
        .ask(&hosted.alice, Method::PUT, MEADOW, Some(more))
        .await
        .assert_problem(409, "limit-reached");
    let path = "/api/v1/account/limits";
    let own = hosted.get(path).await.json();
    assert_eq!(own["in_effect"]["storage_bytes"], 0);
    assert_eq!(
        own["used"],
        json!({"sites": 1, "storage_bytes": 9 + 3 * 4096})
    );
    hosted.keep_store().await;
    assert_eq!(hosted.served(), served);
    // What it has already sent can go online: that needs no more room.
    let publish = format!("{version}/publish");
    let done = hosted.post(&publish, Some(json!({}))).await;
    assert_eq!(done.status, 200, "{}", done.text());
}

/// A publish has the limits of the owner, also when the app finishes it after a restart.
#[tokio::test]
async fn a_publish_has_the_limits_of_the_owner() {
    let hosted = Hosted::new().await;
    put_quotas(&hosted, quotas(1, 1, 1, 1)).await;
    put_limits(&hosted, json!({"site_files": 2})).await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"one").await;
    assert_eq!(hosted.upload(&version, "a.txt", b"two").await.status, 201);
    hosted.store.fail("publish", Fault::Broken(When::Before));
    let publish = format!("{version}/publish");
    let begun = hosted.post(&publish, Some(json!({}))).await;
    begun.assert_problem(503, "storage-unavailable");
    let hosted = hosted.restarted().await;
    hosted.keep_store().await;
    assert_eq!(hosted.served().len(), 2);

    let version = hosted.version(GARDEN, b"one").await;
    assert_eq!(hosted.upload(&version, "a.txt", b"two").await.status, 201);
    put_limits(&hosted, json!({})).await;
    let publish = format!("{version}/publish");
    let refused = hosted.post(&publish, Some(json!({}))).await;
    refused.assert_problem(409, "limit-reached");
    assert_eq!(hosted.served().len(), 2);
}

#[tokio::test]
async fn the_limits_are_set_by_an_admin() {
    let hosted = Hosted::new().await;
    for wrong in [
        quotas(0, 1, 1, 1),
        quotas(1, 0, 1, 1),
        quotas(1, 1, 0, 1),
        quotas(1, 1, 1, 0),
    ] {
        let reply = hosted
            .ask(
                &hosted.root,
                Method::PUT,
                "/api/v1/settings/quotas",
                Some(wrong),
            )
            .await;
        reply.assert_problem(422, "validation-failed");
    }
    let refused = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            "/api/v1/settings/quotas",
            Some(quotas(1, 1, 1, 1)),
        )
        .await;
    refused.assert_problem(403, "forbidden");
}

#[tokio::test]
async fn an_account_makes_sites_at_a_pace() {
    let hosted = Hosted::new().await;
    let body = json!({"zone": "example.org", "visibility": "internal"});
    let make = || hosted.post("/api/v1/sites?dry_run=true", Some(body.clone()));
    for _ in 0..20 {
        assert_eq!(make().await.status, 200);
    }
    let refused = make().await;
    refused.assert_problem(429, "too-many-requests");
    assert_eq!(refused.header("retry-after"), Some("60"));
    // With a chosen name it is the same pace, and for everybody else their own.
    let chosen = Some(json!({"visibility": "internal"}));
    hosted
        .ask(&hosted.alice, Method::PUT, GARDEN, chosen.clone())
        .await
        .assert_problem(429, "too-many-requests");
    assert_eq!(
        hosted
            .ask(&hosted.bob, Method::PUT, GARDEN, chosen)
            .await
            .status,
        201
    );
    hosted.app.clock.advance(59_999);
    make().await.assert_problem(429, "too-many-requests");
    hosted.app.clock.advance(1);
    assert_eq!(make().await.status, 200);
    make().await.assert_problem(429, "too-many-requests");
}

/// #503: every change of a site counts, whatever it is, whether it works and whether it is only tried. What makes something go
/// never waits.
#[tokio::test]
async fn an_account_changes_its_sites_at_a_pace() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.start(GARDEN).await;
    let unknown = format!("{MEADOW}/put-up?dry_run=true");
    // Creating, starting twice and publishing were four.
    for _ in 0..296 {
        let reply = hosted.post(&unknown, None).await;
        reply.assert_problem(404, "not-found");
    }
    let gone = |method: &Method, path: &str| {
        path.ends_with("/take-down")
            || (*method == Method::DELETE
                && !path.contains("/files/")
                && !path.ends_with("/password"))
    };
    let mut writes = owner_routes(MEADOW);
    writes.retain(|(method, _, _)| *method != Method::GET);
    let visibility = json!({"visibility": "internal"});
    writes.push((Method::PUT, MEADOW.to_owned(), Some(visibility)));
    let new = json!({"zone": "example.org", "visibility": "internal"});
    writes.push((Method::POST, "/api/v1/sites".to_owned(), Some(new)));
    let mut free = 0;
    for (method, path, body) in &writes {
        let reply = hosted
            .ask(&hosted.alice, method.clone(), path, body.clone())
            .await;
        if gone(method, path) || path.contains("/files/") {
            reply.assert_problem(404, "not-found");
            free += 1;
        } else {
            reply.assert_problem(429, "too-many-requests");
            assert_eq!(reply.header("retry-after"), Some("30"), "{method} {path}");
        }
    }
    assert_eq!((writes.len(), free), (12, 4));
    let take_down = format!("{GARDEN}/take-down");
    let drop = || hosted.ask(&hosted.alice, Method::DELETE, &version, None);
    let delete = || hosted.ask(&hosted.alice, Method::DELETE, GARDEN, None);
    // Each works, and again it changes nothing and leaves no trace.
    let rows = || hosted.app.db.audit_log().unwrap().len();
    let before = rows();
    for (repeated, taken, dropped) in [(false, "updated", 200), (true, "unchanged", 404)] {
        let reply = hosted.post(&take_down, None).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert_eq!(reply.json()["result"], taken, "{repeated}");
        assert_eq!(drop().await.status, dropped);
        assert_eq!(rows(), before + 2);
    }
    assert_eq!(delete().await.status, 200);
    delete().await.assert_problem(404, "not-found");
    assert_eq!(rows(), before + 3);
    // Reading does not count, and others have their own.
    hosted.get(MEADOW).await.assert_problem(404, "not-found");
    let change = |who| hosted.ask(who, Method::POST, &unknown, None);
    change(&hosted.bob).await.assert_problem(404, "not-found");
    hosted.app.clock.advance(29_999);
    change(&hosted.alice)
        .await
        .assert_problem(429, "too-many-requests");
    hosted.app.clock.advance(1);
    change(&hosted.alice).await.assert_problem(404, "not-found");
}

/// #503: sending and removing a file count for one pace, and a change of a site does not wait for it.
#[tokio::test]
async fn an_account_changes_its_files_at_a_pace() {
    let hosted = Hosted::new().await;
    let Hosted { app, alice, .. } = &hosted;
    let two = Pace {
        interval_ms: 100,
        burst: 2,
    };
    // There is no store, so what is let through ends with 503.
    let hosting = Hosting::new(Some(app.sites_dir())).with_file_pace(two);
    let state = app.state.clone().with_hosting(Arc::new(hosting));
    let router = router(state);
    let file = format!("{MEADOW}/versions/{}/files/a.html", "0".repeat(32));
    let ask = async |method: Method| {
        let mut request = Hosted::upload_request(alice, &file, Some("1"), Body::from("x"));
        *request.method_mut() = method;
        let answer = router.clone().oneshot(request).await.unwrap();
        answer.status().as_u16()
    };
    assert_eq!(ask(Method::PUT).await, 503);
    assert_eq!(ask(Method::DELETE).await, 503);
    assert_eq!(ask(Method::PUT).await, 429);
    assert_eq!(ask(Method::DELETE).await, 429);
    app.clock.advance(100);
    assert_eq!(ask(Method::PUT).await, 503);
    assert_eq!(ask(Method::DELETE).await, 429);
}

/// #503: somebody who cleans up what a spammer left must not wait.
#[tokio::test]
async fn an_admin_cleans_up_without_a_pace() {
    let hosted = Hosted::new().await;
    for _ in 0..301 {
        let path = "/api/v1/admin/sites/77";
        let reply = hosted.ask(&hosted.root, Method::DELETE, path, None).await;
        reply.assert_problem(404, "not-found");
    }
}

/// What only the owner of a file would notice: the size does not fit, or something was asked that files do not have.
#[tokio::test]
async fn an_upload_that_is_not_as_announced_changes_nothing() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.version(GARDEN, b"old").await;
    let path = format!("{version}/files/index.html");
    let send =
        |query: &str, length: Option<&'static str>, extra: Option<(&'static str, &'static str)>| {
            let mut request = Hosted::upload_request(
                &hosted.alice,
                &(path.clone() + query),
                length,
                Body::from("four"),
            );
            if let Some((name, value)) = extra {
                let _none = request.headers_mut().insert(name, value.parse().unwrap());
            }
            hosted.app.send(request)
        };
    send("", None, None)
        .await
        .assert_problem(411, "length-required");
    for (length, said) in [
        ("3", "larger"),
        ("5", "whole"),
        ("-1", "no size"),
        ("four", "no size"),
        ("", "no size"),
    ] {
        let reply = send("", Some(length), None).await;
        reply.assert_problem(400, "bad-request");
        assert!(reply.text().contains(said), "{length}: {}", reply.text());
    }
    send("?dry_run=true", Some("4"), None)
        .await
        .assert_problem(400, "bad-request");
    send("?colour=red", Some("4"), None)
        .await
        .assert_problem(400, "bad-request");
    for precondition in ["if-match", "if-none-match"] {
        send("", Some("4"), Some((precondition, "\"1\"")))
            .await
            .assert_problem(400, "bad-request");
    }
    // More than fits is refused before a byte of it is read.
    send("", Some("5000000000"), None)
        .await
        .assert_problem(409, "limit-reached");
    send("", Some("18446744073709551615"), None)
        .await
        .assert_problem(409, "limit-reached");
    assert_eq!(hosted.counted(), 3);
    let listed = hosted.get(&format!("{version}/files")).await.json();
    assert_eq!(
        listed,
        json!({"files": [{"path": "index.html", "size": 3}]})
    );
    assert_eq!(hosted.unserved().len(), 1, "a part of an upload is left");
    // The delete of a file has no conditions either.
    hosted
        .ask(
            &hosted.alice,
            Method::DELETE,
            &format!("{path}?dry_run=true"),
            None,
        )
        .await
        .assert_problem(400, "bad-request");
    assert_eq!(send("", Some("4"), None).await.status, 200);
}

/// Every one of these arrives through the router as a client sends it.
#[tokio::test]
async fn hostile_file_names_never_reach_the_store() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.start(GARDEN).await;
    let _setup = hosted.store.calls();
    for name in [
        "../index.html",
        "a/../../index.html",
        "%2e%2e/index.html",
        "..%2f..%2findex.html",
        "a/%2e%2e/%2e%2e/b.html",
        "%2fetc/passwd",
        "/etc/passwd",
        "a//b.html",
        "a%5c..%5cb.html",
        "a%00.html",
        "a%0a.html",
        "a%7f.html",
        "%ff.html",
        "%c0%ae%c0%ae/x.html",
        "a.",
        "a%20",
        "con",
        "nul.html",
        "c:x.html",
        ".htaccess",
        ".well-known/x",
        ".work/lock",
        "a/",
        "x.php",
    ] {
        for method in [Method::PUT, Method::DELETE] {
            let path = format!("{version}/files/{name}");
            let mut request =
                Hosted::upload_request(&hosted.alice, &path, Some("1"), Body::from("x"));
            *request.method_mut() = method.clone();
            let reply = hosted.app.send(request).await;
            // A type that no site can have is no name that is wrong: there is just nothing to remove.
            let expected: &[u16] = if name == "x.php" && method == Method::DELETE {
                &[404]
            } else {
                &[400]
            };
            assert!(
                expected.contains(&reply.status.as_u16()),
                "{method} {name}: {}",
                reply.text()
            );
        }
    }
    assert!(!hosted.store.calls().contains(&"put"));
    assert_eq!(hosted.unserved(), Vec::<String>::new());
    // Names of other scripts are fine, and the same name written another way is refused.
    assert_eq!(
        hosted
            .upload(&version, "bilder/%C3%BCber%20uns.html", b"x")
            .await
            .status,
        201
    );
    let collision = hosted.upload(&version, "Bilder/x.html", b"x").await;
    collision.assert_problem(409, "conflict");
    let inside = hosted.upload(&version, "bilder", b"x").await;
    inside.assert_problem(409, "conflict");
}

#[tokio::test]
async fn a_write_is_for_the_site_that_was_seen() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.version(GARDEN, b"two").await;
    let seen = hosted.get(GARDEN).await;
    let etag = seen.header("etag").unwrap().to_owned();
    assert_eq!(seen.json()["meta"]["etag"], etag);
    let requests = [
        (
            Method::PUT,
            GARDEN.to_owned(),
            Some(json!({"visibility": "public"})),
        ),
        (
            Method::PUT,
            format!("{GARDEN}/lifetime"),
            Some(json!({"lifetime": "1d"})),
        ),
        (
            Method::PUT,
            format!("{GARDEN}/password"),
            Some(json!({"password": "tomatoes in may"})),
        ),
        (Method::DELETE, format!("{GARDEN}/password"), None),
        (Method::POST, format!("{GARDEN}/take-down"), None),
        (Method::POST, format!("{GARDEN}/put-up"), None),
        (Method::POST, format!("{version}/publish"), Some(json!({}))),
        (Method::DELETE, version.clone(), None),
        (Method::DELETE, GARDEN.to_owned(), None),
        (Method::DELETE, "/api/v1/admin/sites/1".to_owned(), None),
        (
            Method::POST,
            "/api/v1/admin/sites/1/take-down".to_owned(),
            None,
        ),
    ];
    for (method, path, body) in &requests {
        let who = if path.contains("/admin/") {
            &hosted.root
        } else {
            &hosted.alice
        };
        let mut headers = who.write_headers();
        headers.push(("if-match".to_owned(), "\"other\"".to_owned()));
        let refused = hosted
            .app
            .call(method.clone(), path, &headers, body.as_ref())
            .await;
        refused.assert_problem(412, "precondition-failed");
    }
    assert_eq!(hosted.get(GARDEN).await.header("etag"), Some(etag.as_str()));
    // A site that is not there yet is made only when nothing is expected.
    let mut headers = hosted.alice.write_headers();
    headers.push(("if-match".to_owned(), etag.clone()));
    let body = json!({"visibility": "internal"});
    let missing = hosted
        .app
        .call(Method::PUT, MEADOW, &headers, Some(&body))
        .await;
    missing.assert_problem(412, "precondition-failed");
    let done = hosted
        .app
        .call(Method::DELETE, GARDEN, &headers, None)
        .await;
    assert_eq!(done.status, 200, "{}", done.text());
}

#[tokio::test]
async fn an_admin_cleans_up_what_others_have() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    hosted.create(MEADOW).await;
    let ask = |method: Method, path: &str| {
        let path = path.to_owned();
        let hosted = &hosted;
        async move { hosted.ask(&hosted.root, method, &path, None).await }
    };
    let first = ask(Method::GET, "/api/v1/admin/sites?limit=1").await.json();
    assert_eq!(first["sites"][0]["meta"]["owner"], "alice");
    assert_eq!(first["sites"][0]["meta"]["name"], "garden");
    let second = ask(
        Method::GET,
        &format!("/api/v1/admin/sites?limit=1&after={}", first["next"]),
    )
    .await
    .json();
    assert_eq!(second["sites"][0]["meta"]["name"], "meadow");
    assert_eq!(second.get("next"), None);
    ask(Method::GET, "/api/v1/admin/sites?limit=0")
        .await
        .assert_problem(400, "bad-request");
    let one = ask(Method::GET, "/api/v1/admin/sites/1").await;
    assert_eq!(one.json(), first["sites"][0]);
    for missing in ["3", "0", "-1", "x", "99999999999999999999"] {
        ask(Method::GET, &format!("/api/v1/admin/sites/{missing}"))
            .await
            .assert_problem(404, "not-found");
        ask(Method::DELETE, &format!("/api/v1/admin/sites/{missing}"))
            .await
            .assert_problem(404, "not-found");
    }
    let down = ask(Method::POST, "/api/v1/admin/sites/1/take-down").await;
    assert_eq!(
        (down.status.as_u16(), state(&down)),
        (200, json!("unpublished"))
    );
    assert_eq!(down.json()["resource"]["meta"]["owner"], "alice");
    assert_eq!(hosted.routes(), Vec::<String>::new());
    let tried = ask(Method::DELETE, "/api/v1/admin/sites/1?dry_run=true").await;
    assert_eq!(tried.json()["dry_run"], true);
    assert_eq!(hosted.get(GARDEN).await.status, 200);
    assert_eq!(
        ask(Method::DELETE, "/api/v1/admin/sites/1").await.status,
        200
    );
    hosted.get(GARDEN).await.assert_problem(404, "not-found");
    hosted.keep_store().await;
    assert_eq!(hosted.served(), Vec::<String>::new());
    // Its owner does not see who else has sites.
    hosted
        .get("/api/v1/admin/sites")
        .await
        .assert_problem(403, "forbidden");
}

/// A site that cannot be read is an error of the server. It is not taken for one that is missing and can be made.
#[tokio::test]
async fn a_site_that_cannot_be_read_is_not_a_missing_one() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    hosted.tamper("UPDATE sites SET state = 'later'");
    let mut headers = hosted.alice.write_headers();
    // For a missing one the answer would be 412.
    headers.push(("if-match".to_owned(), "\"other\"".to_owned()));
    let body = json!({"visibility": "internal"});
    let refused = hosted
        .app
        .call(Method::PUT, GARDEN, &headers, Some(&body))
        .await;
    assert_eq!(refused.status, 500, "{}", refused.text());
    assert_eq!(hosted.number("SELECT count(*) FROM sites"), 1);
}

/// #503: an admin sees the number of such a site in the list, cannot look at it, and can remove it with its files.
#[tokio::test]
async fn an_admin_removes_a_site_that_cannot_be_read() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    hosted.publish(MEADOW, b"two").await;
    // Its name is held until the first second of 2100.
    hosted.tamper("UPDATE sites SET state = 'later', name_held_until = 4102444800000 WHERE id = 1");
    let ask = |method, path: &'static str| hosted.ask(&hosted.root, method, path, None);
    let list = ask(Method::GET, "/api/v1/admin/sites").await.json();
    assert_eq!(list["unreadable"], json!([1]));
    for (method, path) in [
        (Method::GET, "/api/v1/admin/sites/1"),
        (Method::POST, "/api/v1/admin/sites/1/take-down"),
    ] {
        let refused = ask(method, path).await;
        refused.assert_problem(500, "unreadable-document");
        assert!(refused.text().contains("delete"), "{}", refused.text());
    }
    let dry = ask(Method::DELETE, "/api/v1/admin/sites/1?dry_run=true").await;
    assert_eq!(
        (dry.status.as_u16(), &dry.json()["dry_run"]),
        (200, &json!(true))
    );
    let held = json!("2100-01-01T00:00:00Z");
    assert_eq!(dry.json()["name_held_until"], held);
    assert_eq!(hosted.number("SELECT count(*) FROM sites"), 2);
    let deleted = ask(Method::DELETE, "/api/v1/admin/sites/1").await;
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    assert_eq!(deleted.json()["result"], "deleted");
    assert_eq!(deleted.json()["name_held_until"], held);
    ask(Method::DELETE, "/api/v1/admin/sites/1")
        .await
        .assert_problem(404, "not-found");
    hosted.keep_store().await;
    assert_eq!(hosted.served(), ["example.org/meadow/index.html"]);
}

/// #503: one zone that cannot be read must not keep everybody from hosting in the others.
#[tokio::test]
async fn a_zone_that_cannot_be_read_is_left_out() {
    let hosted = Hosted::new().await;
    put_zone(&hosted.app, "example.net", &open_zone());
    hosted.tamper("UPDATE zones SET hosting_roles = 'king' WHERE dns_name = 'example.net'");
    let line = "these zones cannot be read";
    for _ in 0..2 {
        let options = hosted.get("/api/v1/hosting").await;
        assert_eq!(options.status, 200, "{}", options.text());
        let zones = options.json()["zones"].clone();
        assert_eq!(zones.as_array().unwrap().len(), 1);
        assert_eq!(zones.pointer("/0/domain"), Some(&json!("example.org")));
        assert_eq!(hosted.logged(line), 1);
    }
}

/// SPEC 6.3: a service account may host as the zone allows, and only with the scope.
#[tokio::test]
async fn a_service_account_hosts_with_its_token() {
    let hosted = Hosted::new().await;
    let secret = hosted
        .app
        .service_token("robot", Role::User, &["sites:read", "sites:write"]);
    let call = |method: Method, path: String, body: Option<Value>| {
        let headers = [bearer(&secret)];
        let app = &hosted.app;
        async move { app.call(method, &path, &headers, body.as_ref()).await }
    };
    let made = call(
        Method::PUT,
        GARDEN.to_owned(),
        Some(json!({"visibility": "public"})),
    )
    .await;
    assert_eq!(made.status, 201, "{}", made.text());
    let started = call(Method::POST, format!("{GARDEN}/versions"), None)
        .await
        .json();
    let version = started["resource"]["meta"]["version"]["id"]
        .as_str()
        .unwrap();
    let version = format!("{GARDEN}/versions/{version}");
    let headers = [
        bearer(&secret),
        ("content-length".to_owned(), "2".to_owned()),
    ];
    let sent = hosted
        .app
        .call(
            Method::PUT,
            &format!("{version}/files/index.html"),
            &headers,
            Some(&json!({})),
        )
        .await;
    assert_eq!(sent.status, 201, "{}", sent.text());
    let done = call(
        Method::POST,
        format!("{version}/publish"),
        Some(json!({"lifetime": "permanent"})),
    )
    .await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(done.json()["resource"]["meta"].get("expires_at"), None);
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(hosted.routes().len(), 1);
    let reader = hosted
        .app
        .service_token("reader", Role::User, &["sites:read"]);
    let refused = hosted
        .app
        .call(
            Method::PUT,
            MEADOW,
            &[bearer(&reader)],
            Some(&json!({"visibility": "public"})),
        )
        .await;
    refused.assert_problem(403, "forbidden");
}

/// #54 is not here yet: whatever the zone says, a site needs an account.
#[tokio::test]
async fn nobody_hosts_without_an_account() {
    let hosted = Hosted::new().await;
    let zone = Zone {
        anonymous_hosting: true,
        ..open_zone()
    };
    put_zone(&hosted.app, "example.org", &zone);
    let headers = crate::common::csrf_headers();
    let body = json!({"zone": "example.org", "visibility": "internal"});
    let made = hosted
        .app
        .call(Method::POST, "/api/v1/sites", &headers, Some(&body))
        .await;
    made.assert_problem(401, "unauthenticated");
    let body = json!({"visibility": "internal"});
    let made = hosted
        .app
        .call(Method::PUT, GARDEN, &headers, Some(&body))
        .await;
    made.assert_problem(401, "unauthenticated");
}

/// Without the setting nothing can be made; what is there can still go.
#[tokio::test]
async fn hosting_that_is_off_says_so() {
    let mut hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let version = hosted.version(GARDEN, b"two").await;
    hosted.app = hosted.app.hosting(Hosting::new(None));
    assert_eq!(hosted.get("/api/v1/hosting").await.json()["enabled"], false);
    let internal = json!({"visibility": "internal"});
    for (method, path, body) in [
        (Method::PUT, MEADOW.to_owned(), Some(internal.clone())),
        (
            Method::POST,
            "/api/v1/sites".to_owned(),
            Some(json!({"zone": "example.org", "visibility": "internal"})),
        ),
        (Method::POST, format!("{GARDEN}/versions"), None),
        (Method::POST, format!("{version}/publish"), Some(json!({}))),
        (Method::GET, format!("{version}/files"), None),
        (Method::GET, format!("{GARDEN}/files"), None),
        (Method::DELETE, format!("{version}/files/index.html"), None),
    ] {
        let reply = hosted.ask(&hosted.alice, method.clone(), &path, body).await;
        reply.assert_problem(409, "hosting-not-configured");
        assert!(
            reply.text().contains("STUFFCLOUD_SITES_DIR"),
            "{method} {path}"
        );
    }
    hosted
        .upload(&version, "a.html", b"x")
        .await
        .assert_problem(409, "hosting-not-configured");
    assert_eq!(hosted.get(GARDEN).await.status, 200);
    assert_eq!(
        hosted
            .post(&format!("{GARDEN}/take-down"), None)
            .await
            .status,
        200
    );
    assert_eq!(
        hosted
            .ask(&hosted.alice, Method::DELETE, GARDEN, None)
            .await
            .status,
        200
    );
    keep_time(&hosted.app.state).await.unwrap();
    let ready = TestApp::frozen(Policy::Production).get("/readyz").await;
    assert_eq!(ready.status, 200);
}

/// The body of an upload is no JSON document of the API, so neither its size nor the time of other requests holds for it.
#[tokio::test]
async fn an_upload_may_be_larger_than_other_bodies() {
    static CONTENT: [u8; 3_000_000] = [7; 3_000_000];
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let version = hosted.start(GARDEN).await;
    let sent = hosted.upload(&version, "a.bin", &CONTENT).await;
    assert_eq!(sent.status, 201, "{}", sent.text());
    assert!(hosted.app.state.limits().max_body_bytes < CONTENT.len());
}
