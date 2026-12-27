//! The password of a site through the API (H-04, #53, ADR 0063): the rule, who may, what `edge` and the web server are told, and that
//! nobody is shown a password or its hash.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::Role;
use stuffcloud_edge_db::{Contents, ProtectedSite, read};

use crate::common::{Browser, LISTED_PASSWORD, Reply, bearer};
use crate::hosted::{GARDEN, Hosted, MEADOW, open_zone, put_zone};

const PASSWORD: &str = "tomatoes in may";
const REPLACE: &str = "/api/v1/admin/pass-keys/replace";

fn path(site: &str) -> String {
    format!("{site}/password")
}

fn body(password: &str) -> Value {
    json!({ "password": password })
}

fn told(hosted: &Hosted) -> Contents {
    read(&hosted.app.edge_dir()).unwrap()
}

fn password_of(site: &ProtectedSite) -> &stuffcloud_edge_db::Password {
    site.password.as_ref().unwrap()
}

fn sites(hosted: &Hosted) -> Vec<ProtectedSite> {
    told(hosted).sites
}

async fn set(hosted: &Hosted, site: &str, password: &str) -> Reply {
    hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            &path(site),
            Some(body(password)),
        )
        .await
}

async fn remove(hosted: &Hosted, site: &str) -> Reply {
    hosted
        .ask(&hosted.alice, Method::DELETE, &path(site), None)
        .await
}

fn has_password(reply: &Reply) -> Value {
    assert_eq!(reply.status, 200, "{}", reply.text());
    reply.json()["resource"]["meta"]["has_password"].clone()
}

#[tokio::test]
async fn a_password_is_set_changed_and_removed() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    assert_eq!(hosted.routes(), ["example.org/garden.internal-account"]);
    let etag = |reply: &Reply| reply.json()["resource"]["meta"]["etag"].clone();

    let tried = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            &format!("{}?dry_run=true", path(GARDEN)),
            Some(body(PASSWORD)),
        )
        .await;
    assert_eq!(has_password(&tried), true);
    assert_eq!(
        tried.json()["diff"],
        json!([{"pointer": "/meta/has_password", "before": false, "after": true}])
    );
    assert_eq!(tried.json()["dry_run"], true);
    assert_eq!(hosted.routes(), ["example.org/garden.internal-account"]);
    assert!(
        !hosted.get(GARDEN).await.json()["meta"]["has_password"]
            .as_bool()
            .unwrap()
    );

    let first = set(&hosted, GARDEN, PASSWORD).await;
    assert_eq!(has_password(&first), true);
    assert_eq!(first.json()["result"], "updated");
    let one = sites(&hosted);
    assert_eq!(one.len(), 1);
    assert_eq!(
        (one[0].host.as_str(), one[0].public),
        ("garden.example.org", false)
    );
    assert!(password_of(&one[0]).hash.starts_with("$argon2id$"));
    let protected = ["example.org/garden.internal-account-protected"];
    assert_eq!(hosted.routes(), protected);

    // Another one, and the same again: each ends what the last one let in.
    let mut last = (one[0].clone(), etag(&first));
    for password in ["tomatoes in june", "tomatoes in june"] {
        let next = set(&hosted, GARDEN, password).await;
        assert_eq!(next.json()["result"], "updated");
        let now = (sites(&hosted).remove(0), etag(&next));
        assert_ne!(password_of(&now.0).version, password_of(&last.0).version);
        assert_ne!(password_of(&now.0).hash, password_of(&last.0).hash);
        assert_ne!(now.1, last.1);
        last = now;
    }

    // It stays through whatever else happens to the site.
    let version = hosted.version(GARDEN, b"two").await;
    let next = hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await;
    assert_eq!(has_password(&next), true);
    let public = Some(json!({"visibility": "public"}));
    let seen = hosted.ask(&hosted.alice, Method::PUT, GARDEN, public).await;
    assert_eq!(seen.status, 200, "{}", seen.text());
    assert_eq!(
        hosted.routes(),
        ["example.org/garden.public-account-protected"]
    );
    let now = sites(&hosted).remove(0);
    assert!(now.public && password_of(&now).version == password_of(&last.0).version);

    // Offline, `edge` forgets it, and knows it again when it is back.
    let down = hosted.post(&format!("{GARDEN}/take-down"), None).await;
    assert_eq!(has_password(&down), true);
    assert_eq!((sites(&hosted), hosted.routes().len()), (vec![], 0));
    let up = hosted.post(&format!("{GARDEN}/put-up"), None).await;
    assert_eq!(has_password(&up), true);
    assert_eq!(sites(&hosted), [now]);

    let gone = remove(&hosted, GARDEN).await;
    assert_eq!(has_password(&gone), false);
    assert_eq!(sites(&hosted), []);
    assert_eq!(hosted.routes(), ["example.org/garden.public-account"]);
    let again = remove(&hosted, GARDEN).await;
    assert_eq!(again.json()["result"], "unchanged");
    assert_eq!(
        hosted.actors("site.password_set").len(),
        3,
        "the dry run is not in the log"
    );
    assert_eq!(hosted.actors("site.password_removed").len(), 1);
}

/// A site can have its password before anybody could see it.
#[tokio::test]
async fn a_site_with_a_password_is_never_open_not_even_at_its_first_publish() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    assert_eq!(has_password(&set(&hosted, GARDEN, PASSWORD).await), true);
    assert_eq!((sites(&hosted), hosted.routes().len()), (vec![], 0));
    let version = hosted.version(GARDEN, b"one").await;
    let online = hosted
        .post(&format!("{version}/publish"), Some(json!({})))
        .await;
    assert_eq!(has_password(&online), true);
    assert_eq!(
        hosted.routes(),
        ["example.org/garden.internal-account-protected"]
    );
    assert_eq!(sites(&hosted).len(), 1);
    // The end of the site, and of the account, is the end of its entry.
    let gone = hosted
        .ask(&hosted.alice, Method::DELETE, GARDEN, None)
        .await;
    assert_eq!(gone.status, 200);
    assert_eq!(sites(&hosted), []);
}

/// No answer, no log line, no row of the audit log and no copy of the account has the password or its hash.
#[tokio::test]
async fn nobody_is_shown_a_password() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let mut texts = vec![set(&hosted, GARDEN, PASSWORD).await.text()];
    texts.push(set(&hosted, GARDEN, "tomatoes\n").await.text());
    for (who, path) in [
        (&hosted.alice, GARDEN),
        (&hosted.alice, "/api/v1/sites"),
        (&hosted.root, "/api/v1/admin/sites"),
        (&hosted.root, "/api/v1/admin/sites/1"),
        (&hosted.root, "/api/v1/admin/audit"),
    ] {
        let reply = hosted.ask(who, Method::GET, path, None).await;
        assert_eq!(reply.status, 200, "{path}");
        texts.push(reply.text());
    }
    let copy = hosted.post("/api/v1/account/export", None).await;
    assert_eq!(copy.status, 200, "{}", copy.text());
    assert_eq!(copy.json()["sites"][0]["has_password"], true);
    texts.push(copy.text());
    texts.push(hosted.log.text());
    let hash = password_of(&sites(&hosted)[0]).hash.clone();
    for text in texts {
        assert!(!text.contains("tomatoes") && !text.contains("argon2"));
        assert!(!text.contains(&hash));
    }
}

#[tokio::test]
async fn the_rule_for_a_password() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    for wrong in [
        "",
        "tomatoe",
        "aaaaaaaaaaaa",
        "tomatoes\n",
        &"ab".repeat(129),
        "Garden.Example.org",
        LISTED_PASSWORD,
    ] {
        let refused = set(&hosted, GARDEN, wrong).await;
        refused.assert_problem(422, "validation-failed");
        assert_eq!(refused.json()["errors"][0]["pointer"], "/password");
    }
    for wrong in [
        json!({}),
        json!({"password": 12_345_678}),
        json!({"password": PASSWORD, "hint": "x"}),
    ] {
        let refused = hosted
            .ask(&hosted.alice, Method::PUT, &path(GARDEN), Some(wrong))
            .await;
        refused.assert_problem(422, "validation-failed");
    }
    // The name itself is too short here. A dry run says it too.
    let tried = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            &format!("{}?dry_run=true", path(GARDEN)),
            Some(body("garden.example.org")),
        )
        .await;
    tried.assert_problem(422, "validation-failed");
    assert_eq!(
        tried.json()["errors"][0]["detail"],
        "the password must not be the name or the address of the site"
    );
    assert_eq!(sites(&hosted), []);
    assert_eq!(has_password(&set(&hosted, GARDEN, "tomatoes").await), true);
    let hosting = hosted.get("/api/v1/hosting").await.json();
    assert_eq!(
        (
            &hosting["site_passwords"],
            &hosting["site_password_min_length"]
        ),
        (&json!(true), &json!(8))
    );
}

/// ADR 0063: a password closes, so whoever lost the right to host may still set one. Removing it opens, like putting a site up.
#[tokio::test]
async fn who_may_not_host_any_more_can_close_but_not_open() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let closed = stuffcloud_core::zone::Zone {
        hosting_roles: vec![Role::Admin],
        ..open_zone()
    };
    put_zone(&hosted.app, "example.org", &closed);
    assert_eq!(has_password(&set(&hosted, GARDEN, PASSWORD).await), true);
    remove(&hosted, GARDEN)
        .await
        .assert_problem(403, "forbidden");
    assert_eq!(sites(&hosted).len(), 1);
}

/// Without a place for the file of `edge` nobody gets a password that nobody would ask for.
#[tokio::test]
async fn an_instance_without_edge_takes_no_password() {
    let Hosted {
        app, alice, root, ..
    } = Hosted::new().await;
    let app = app.without_edge();
    let ask = async |who: &Browser, method, path: &str, body: Option<Value>| {
        app.call(method, path, &who.write_headers(), body.as_ref())
            .await
    };
    let site = Some(json!({"visibility": "internal"}));
    assert_eq!(ask(&alice, Method::PUT, GARDEN, site).await.status, 201);
    ask(&alice, Method::PUT, &path(GARDEN), Some(body(PASSWORD)))
        .await
        .assert_problem(409, "site-passwords-not-configured");
    ask(&root, Method::POST, REPLACE, None)
        .await
        .assert_problem(409, "site-passwords-not-configured");
    let gone = ask(&alice, Method::DELETE, &path(GARDEN), None).await;
    assert_eq!(gone.json()["result"], "unchanged");
    let hosting = ask(&alice, Method::GET, "/api/v1/hosting", None).await;
    assert_eq!(hosting.json()["site_passwords"], false);
}

#[tokio::test]
async fn an_admin_replaces_the_keys_at_once() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let _set = set(&hosted, GARDEN, PASSWORD).await;
    let before = told(&hosted);
    let ask = async |who, path: &str| hosted.ask(who, Method::POST, path, None).await;
    ask(&hosted.alice, REPLACE)
        .await
        .assert_problem(403, "forbidden");
    let dry = ask(&hosted.root, &format!("{REPLACE}?dry_run=true")).await;
    assert_eq!(
        (dry.status.as_u16(), dry.json()),
        (200, json!({"dry_run": true}))
    );
    assert_eq!(told(&hosted), before);
    let done = ask(&hosted.root, REPLACE).await;
    assert_eq!(
        (done.status.as_u16(), done.json()),
        (200, json!({"dry_run": false}))
    );
    let after = told(&hosted);
    assert_eq!(after.sites, before.sites);
    assert!(after.keys.len() == 1 && !before.keys.contains(&after.keys[0]));
    assert_eq!(hosted.actors("pass_keys.replaced").len(), 1);
}

/// #53: when the old file cannot go, the answer is no success: the old password may still count.
#[tokio::test]
async fn a_password_that_edge_does_not_learn_is_no_success() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let _set = set(&hosted, GARDEN, PASSWORD).await;
    let file = hosted.app.edge_dir().join("edge.sqlite3");
    // A directory with something in it can be neither replaced nor removed as a file.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    std::fs::write(file.join("x"), "").unwrap();
    let refused = set(&hosted, GARDEN, "tomatoes in june").await;
    refused.assert_problem(503, "still-served");
    std::fs::remove_dir_all(&file).unwrap();
    assert_eq!(
        has_password(&set(&hosted, GARDEN, "tomatoes in june").await),
        true
    );
    assert_eq!(sites(&hosted).len(), 1);
}

/// A service account does it like a person, with its token.
#[tokio::test]
async fn a_token_sets_a_password() {
    let hosted = Hosted::new().await;
    let secret = hosted
        .app
        .service_token("robot", Role::User, &["sites:read", "sites:write"]);
    let headers = [bearer(&secret)];
    let call = async |method, path: &str, body: Value| {
        hosted.app.call(method, path, &headers, Some(&body)).await
    };
    let made = call(Method::PUT, MEADOW, json!({"visibility": "internal"})).await;
    assert_eq!(made.status, 201, "{}", made.text());
    let done = call(Method::PUT, &path(MEADOW), body(PASSWORD)).await;
    assert_eq!(has_password(&done), true);
}
