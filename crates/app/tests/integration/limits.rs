//! The limits of single accounts (SF53, ADR 0053): the resource of an admin with its entity tag and dry run,
//! for persons and service accounts, and what the owner of an account sees.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::{Role, UserKind};

use crate::common::{Browser, Policy, Reply, TestApp, bearer};

const ALICE: &str = "/api/v1/admin/users/alice/limits";
const OWN: &str = "/api/v1/account/limits";

/// What applies to an account without limits of its own.
fn instance() -> Value {
    json!({"sites": 100, "storage_bytes": 5_000_000_000_u64, "site_bytes": 200_000_000, "site_files": 5000, "site_folders": 5000})
}

/// The document with these fields; the others are `null`.
fn limits(fields: &Value) -> Value {
    let mut whole = json!({"sites": null, "storage_megabytes": null, "site_megabytes": null, "site_files": null, "site_folders": null});
    for (name, value) in fields.as_object().unwrap() {
        whole[name] = value.clone();
    }
    whole
}

struct Scene {
    app: TestApp,
    admin: Browser,
    alice: Browser,
}

impl Scene {
    fn new() -> Self {
        let app = TestApp::new(Policy::Production);
        let person = |login, role| {
            let user = app.db.create_user(login, UserKind::Person, role, None, 1);
            app.session_for(user.unwrap().id)
        };
        let (admin, alice) = (person("root", Role::Admin), person("alice", Role::User));
        Self { app, admin, alice }
    }

    async fn get(&self, browser: &Browser, path: &str) -> Reply {
        self.app
            .call(Method::GET, path, &browser.read_headers(), None)
            .await
    }

    async fn put(&self, path: &str, body: &Value, more: &[(&str, &str)]) -> Reply {
        let mut headers = self.admin.write_headers();
        headers.extend(
            more.iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
        );
        self.app.call(Method::PUT, path, &headers, Some(body)).await
    }
}

#[tokio::test]
async fn an_admin_sets_the_limits_of_one_account() {
    let scene = Scene::new();
    let first = scene.get(&scene.admin, ALICE).await;
    assert_eq!(first.status, 200, "{}", first.text());
    let etag = first.header("etag").unwrap().to_owned();
    let mut expected = limits(&json!({}));
    expected["meta"] = json!({
        "etag": etag,
        "login": "alice",
        "in_effect": instance(),
        "used": {"sites": 0, "storage_bytes": 0},
    });
    assert_eq!(first.json(), expected);

    let five = limits(&json!({"sites": 5, "site_files": 6}));
    let dry = scene
        .put(
            &format!("{ALICE}?dry_run=true"),
            &five,
            &[("if-match", &etag)],
        )
        .await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(dry.json()["dry_run"], true);
    assert_eq!(
        dry.json()["diff"],
        json!([
            {"pointer": "/sites", "before": null, "after": 5},
            {"pointer": "/site_files", "before": null, "after": 6},
        ])
    );
    assert_eq!(scene.get(&scene.admin, ALICE).await.json(), expected);

    let done = scene.put(ALICE, &five, &[("if-match", &etag)]).await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(done.json()["result"], "updated");
    assert_ne!(done.header("etag"), Some(etag.as_str()));
    let resource = &done.json()["resource"];
    let mut in_effect = instance();
    in_effect["sites"] = json!(5);
    in_effect["site_files"] = json!(6);
    assert_eq!(resource["meta"]["in_effect"], in_effect);
    assert!(resource["meta"]["updated_at"].is_string());
    assert_eq!(&scene.get(&scene.admin, ALICE).await.json(), resource);
    scene
        .put(ALICE, &five, &[("if-match", &etag)])
        .await
        .assert_problem(412, "precondition-failed");

    // The owner sees what applies, also after it was taken away again.
    let seen = scene.get(&scene.alice, OWN).await;
    assert_eq!(
        seen.json(),
        json!({"in_effect": in_effect, "used": {"sites": 0, "storage_bytes": 0}})
    );
    let back = scene.put(ALICE, &limits(&json!({})), &[]).await;
    assert_eq!(back.json()["resource"], expected);
    let seen = scene.get(&scene.alice, OWN).await;
    assert_eq!(seen.json()["in_effect"], instance());
}

#[tokio::test]
async fn refusals_change_nothing() {
    let scene = Scene::new();
    for wrong in [
        json!({"sites": 100_001}),
        json!({"storage_megabytes": 100_000_001}),
        json!({"site_megabytes": 0}),
        json!({"site_files": 0}),
        json!({"site_folders": 0}),
    ] {
        let refused = scene.put(ALICE, &limits(&wrong), &[]).await;
        refused.assert_problem(422, "validation-failed");
        assert_eq!(refused.json()["errors"].as_array().unwrap().len(), 1);
    }
    scene
        .put(ALICE, &json!({}), &[])
        .await
        .assert_problem(422, "validation-failed");
    let nobody = "/api/v1/admin/users/nobody/limits";
    scene
        .put(nobody, &limits(&json!({"sites": 1})), &[])
        .await
        .assert_problem(404, "not-found");
    scene
        .get(&scene.admin, nobody)
        .await
        .assert_problem(404, "not-found");
    scene
        .get(&scene.alice, ALICE)
        .await
        .assert_problem(403, "forbidden");
    let after = scene.get(&scene.admin, ALICE).await.json();
    assert_eq!(after["meta"]["in_effect"], instance());
    assert_eq!(after["meta"].get("updated_at"), None);
}

/// A token with the scope manages the limits, as every resource that is configured from outside; a service account
/// has limits like a person.
#[tokio::test]
async fn a_program_manages_limits_and_has_its_own() {
    let scene = Scene::new();
    let secret = scene.app.service_token(
        "robot",
        Role::Admin,
        &["admin:users:read", "admin:users:write", "account:read"],
    );
    let headers = [bearer(&secret)];
    let path = "/api/v1/admin/users/robot/limits";
    let put = scene
        .app
        .call(
            Method::PUT,
            path,
            &headers,
            Some(&limits(&json!({"sites": 0}))),
        )
        .await;
    assert_eq!(put.status, 200, "{}", put.text());
    let own = scene.app.call(Method::GET, OWN, &headers, None).await;
    assert_eq!(own.json()["in_effect"]["sites"], 0);
}
