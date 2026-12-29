//! Sites whose owner may not host them any more (#525, ADR 0078), through the API: what admins and owners are told, and until
//! when the web server has a route.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::resource::rfc3339;
use stuffcloud_app::site_work::{CLOCK_SET_MS, keep_time};

use crate::common::{EPOCH, Reply};
use crate::hosted::{DAY, GARDEN, Hosted};

const ZONE: &str = "/api/v1/zones/example.org";
const ALICE: &str = "/api/v1/admin/users/alice";
const PERIOD: i64 = 604_800_000;

fn time(millis: i64) -> String {
    rfc3339(millis).unwrap()
}

/// The zone of the tests, with these roles.
fn zone(roles: &[&str]) -> Value {
    json!({
        "enabled": true,
        "sub_level": null,
        "hosting_roles": roles,
        "hosting_accounts": null,
        "anonymous_hosting": false,
        "public_sites": true,
        "interstitial": false,
        "reserved_names": [],
        "dns_provider": null,
    })
}

async fn put(hosted: &Hosted, path: &str, body: Value) -> Reply {
    let reply = hosted
        .ask(&hosted.root, Method::PUT, path, Some(body))
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    reply
}

/// The names of the sites that the list at `path` has.
async fn names(hosted: &Hosted, path: &str) -> Vec<String> {
    let reply = hosted.ask(&hosted.root, Method::GET, path, None).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let document = reply.json();
    let sites = document["sites"].as_array().unwrap();
    sites
        .iter()
        .map(|site| site["meta"]["name"].as_str().unwrap().to_owned())
        .collect()
}

/// It ends for good: published for good, so that only the lost right takes it offline.
async fn permanent(hosted: &Hosted) {
    hosted.publish(GARDEN, b"hello").await;
    let path = format!("{GARDEN}/lifetime");
    let body = json!({"lifetime": "permanent"});
    let reply = hosted
        .ask(&hosted.alice, Method::PUT, &path, Some(body))
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
}

#[tokio::test]
async fn a_zone_that_takes_the_right_away_says_how_many_sites_go_and_when() {
    let mut hosted = Hosted::new().await;
    permanent(&hosted).await;
    let staff = zone(&["moderator", "admin"]);
    let expected = json!({
        "sites": 1,
        "accounts": 1,
        "first_until": time(EPOCH + PERIOD),
        "last_until": time(EPOCH + PERIOD),
    });
    let dry = put(&hosted, &format!("{ZONE}?dry_run=true"), staff.clone()).await;
    assert_eq!(dry.json()["hosting_lost"], expected);
    assert_eq!(dry.json().get("hosting_returned"), None);
    let site = hosted.get(GARDEN).await.json();
    assert_eq!(site["meta"].get("hosting_lost"), None);

    let done = put(&hosted, ZONE, staff.clone()).await;
    assert_eq!(done.json()["hosting_lost"], expected);
    let again = put(&hosted, ZONE, staff).await;
    assert_eq!(again.json().get("hosting_lost"), None);
    let lost = |over: bool| {
        json!({
            "reason": "zone",
            "since": time(EPOCH),
            "until": time(EPOCH + PERIOD),
            "over": over,
        })
    };
    let told = hosted.get(GARDEN).await.json();
    assert_eq!(told["meta"]["hosting_lost"], lost(false));
    assert_ne!(told["meta"]["etag"], site["meta"]["etag"]);

    // Its owner changes nothing in it any more, but can still take it offline.
    let version = hosted.post(&format!("{GARDEN}/versions"), None).await;
    version.assert_problem(403, "forbidden");
    let down = format!("{GARDEN}/take-down?dry_run=true");
    assert_eq!(hosted.post(&down, None).await.status, 200);

    hosted.app.clock.advance(PERIOD - 1);
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(hosted.routes().len(), 1);
    let line = "sites whose owners may not host them any more, or may again";
    assert_eq!(hosted.logged(line), 0);
    hosted.app.clock.advance(1);
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(hosted.routes(), Vec::<String>::new());
    assert_eq!(hosted.logged(line), 1);
    hosted.logins_again();
    let told = hosted.get(GARDEN).await.json();
    assert_eq!(told["meta"]["hosting_lost"], lost(true));
    assert_eq!(told["meta"]["state"], "published");
    // The files stay.
    hosted.keep_store().await;
    assert_eq!(hosted.served(), ["example.org/garden/index.html"]);

    let back = put(&hosted, ZONE, zone(&["user", "moderator", "admin"])).await;
    assert_eq!(
        back.json()["hosting_returned"],
        json!({"sites": 1, "accounts": 1})
    );
    assert_eq!(back.json().get("hosting_lost"), None);
    assert_eq!(hosted.routes().len(), 1);
    assert_eq!(hosted.actors("site.hosting_ended").len(), 1);
}

/// After a restart it is over as well, also when nothing ran at the end.
#[tokio::test]
async fn a_restart_brings_nothing_back() {
    let hosted = Hosted::new().await;
    permanent(&hosted).await;
    let _done = put(&hosted, ZONE, zone(&["admin"])).await;
    hosted.app.clock.advance(PERIOD + DAY);
    let mut hosted = hosted.restarted().await;
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(hosted.routes(), Vec::<String>::new());
    hosted.logins_again();
    assert_eq!(
        hosted.get(GARDEN).await.json()["meta"]["hosting_lost"]["over"],
        true
    );
}

/// A change that nobody announced is not believed before the clock can have been set.
#[tokio::test]
async fn a_loss_that_is_found_counts_after_an_hour() {
    let mut hosted = Hosted::new().await;
    permanent(&hosted).await;
    hosted.tamper("UPDATE zones SET hosting_roles = 'admin';");
    let lost = "/api/v1/admin/sites?hosting=lost";
    let passed = hosted.app.state.steady_millis();
    hosted.app.clock.advance(CLOCK_SET_MS - 1 - passed);
    keep_time(&hosted.app.state).await.unwrap();
    hosted.logins_again();
    assert_eq!(names(&hosted, lost).await, Vec::<String>::new());
    hosted.app.clock.advance(1);
    keep_time(&hosted.app.state).await.unwrap();
    assert_eq!(names(&hosted, lost).await, ["garden"]);
}

#[tokio::test]
async fn a_role_that_takes_the_right_away_says_so_too() {
    let hosted = Hosted::new().await;
    permanent(&hosted).await;
    let role = |role: &str| json!({"role": role, "state": "active"});
    let _up = put(&hosted, ALICE, role("moderator")).await;
    let staff = zone(&["moderator", "admin"]);
    assert_eq!(
        put(&hosted, ZONE, staff).await.json().get("hosting_lost"),
        None
    );
    for path in [format!("{ALICE}?dry_run=true"), ALICE.to_owned()] {
        let reply = put(&hosted, &path, role("user")).await.json();
        assert_eq!(reply["hosting_lost"]["sites"], 1);
        assert_eq!(reply["hosting_lost"]["first_until"], time(EPOCH + PERIOD));
        assert_eq!(reply.get("sites_offline"), None);
    }
    let lost = "/api/v1/admin/sites?hosting=lost";
    assert_eq!(names(&hosted, lost).await, ["garden"]);
    let allowed = "/api/v1/admin/sites?hosting=allowed";
    assert_eq!(names(&hosted, allowed).await, Vec::<String>::new());
    let wrong = "/api/v1/admin/sites?hosting=maybe";
    hosted
        .ask(&hosted.root, Method::GET, wrong, None)
        .await
        .assert_problem(400, "bad-request");
    let back = put(&hosted, ALICE, role("admin")).await.json();
    assert_eq!(back["hosting_returned"], json!({"sites": 1, "accounts": 1}));
    assert_eq!(names(&hosted, lost).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_service_account_hears_the_same() {
    const DEPLOY: &str = "/api/v1/admin/service-accounts/deploy";
    let hosted = Hosted::new().await;
    let made = hosted
        .ask(
            &hosted.root,
            Method::PUT,
            DEPLOY,
            Some(json!({"role": "moderator"})),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.text());
    hosted.tamper(
        "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at, first_published_at, state)
         SELECT 1, 'pond', 1, id, 'internal', 1, 1, 1, 'published' FROM users WHERE login = 'deploy';",
    );
    let _staff = put(&hosted, ZONE, zone(&["moderator"])).await;
    let lower = put(&hosted, DEPLOY, json!({"role": "user"})).await.json();
    assert_eq!(lower["hosting_lost"]["sites"], 1);
    assert_eq!(lower.get("hosting_returned"), None);
    let higher = put(&hosted, DEPLOY, json!({"role": "moderator"}))
        .await
        .json();
    assert_eq!(
        higher["hosting_returned"],
        json!({"sites": 1, "accounts": 1})
    );
    assert_eq!(higher.get("hosting_lost"), None);
}
