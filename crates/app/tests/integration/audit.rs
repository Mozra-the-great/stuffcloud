//! The audit log for an admin (A-09, ADR 0035): filters and pages, the strict query, who may read it,
//! that nothing about a person but internal ids is in it, and that no route removes a row.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::Role;

use crate::accounts::{account, login};
use crate::common::{Policy, TestApp, bearer};

const AUDIT: &str = "/api/v1/admin/audit";
const PASSPHRASE: &str = "a long passphrase";

fn actions(page: &Value) -> Vec<&str> {
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["action"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn an_admin_reads_filters_and_pages() {
    let app = TestApp::new(Policy::Production);
    let alice = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let admin = app.login("root", Role::Admin);
    let read = async |query: &str| {
        app.call(
            Method::GET,
            &format!("{AUDIT}{query}"),
            &admin.read_headers(),
            None,
        )
        .await
    };
    let _in = login(&app, "alice", PASSPHRASE).await;
    let change = json!({"role": "moderator", "state": "active"});
    let changed = app
        .call(
            Method::PUT,
            "/api/v1/admin/users/alice",
            &admin.write_headers(),
            Some(&change),
        )
        .await;
    assert_eq!(changed.status.as_u16(), 200, "{}", changed.text());

    let one = read(&format!("?action=user.role_changed&key={}", alice.id)).await;
    assert_eq!(one.status.as_u16(), 200, "{}", one.text());
    let entry = &one.json()["entries"][0];
    assert_eq!(
        entry["actor"],
        format!("user:{}/session", admin.session.user.id)
    );
    assert_eq!(
        (&entry["before"], &entry["after"]),
        (&json!("user"), &json!("moderator"))
    );
    assert_eq!(entry["category"], "security");
    assert!(entry["at"].as_str().unwrap().ends_with('Z'));
    let by_alice = read(&format!("?actor=user:{}", alice.id)).await.json();
    assert!(actions(&by_alice).contains(&"session.created"));
    assert!(!actions(&by_alice).contains(&"user.role_changed"));

    // Page by page it is the same as at once, also when rows are added in between.
    let all = read("?limit=200").await;
    let whole = all.json();
    assert!(whole.get("next").is_none());
    let mut paged = Vec::new();
    let mut query = "?limit=2".to_owned();
    let mut ended = false;
    for _page in 0..=whole["entries"].as_array().unwrap().len() {
        let page = read(&query).await.json();
        paged.extend(page["entries"].as_array().unwrap().clone());
        let Some(next) = page.get("next") else {
            ended = true;
            break;
        };
        query = format!("?limit=2&after={next}");
        let _more = login(&app, "alice", "a wrong passphrase").await;
    }
    assert!(ended, "the pages do not end");
    assert_eq!(Value::Array(paged), whole["entries"]);
    // Ids and fixed names only.
    for private in ["alice", "example.com", "root", "argon2"] {
        assert!(!all.text().contains(private), "{private}");
    }

    let problem = read("?user=alice").await.problem(400, "bad-request");
    assert_eq!(problem["detail"], "unknown query parameter \"user\"");
}

#[tokio::test]
async fn only_an_admin_or_a_token_with_the_scope_reads_it_and_nobody_writes() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let id = admin.session.user.id;
    let moderator = app.login("mod", Role::Moderator);
    app.call(Method::GET, AUDIT, &moderator.read_headers(), None)
        .await
        .assert_problem(403, "forbidden");
    app.get(AUDIT).await.assert_problem(401, "unauthenticated");
    let others = app.token_for(id, "others", &["admin:users:write"], None);
    app.call(Method::GET, AUDIT, &[bearer(&others)], None)
        .await
        .assert_problem(403, "forbidden");
    let reader = app.token_for(id, "reader", &["admin:audit:read"], None);
    let read = app.call(Method::GET, AUDIT, &[bearer(&reader)], None).await;
    assert_eq!(read.status.as_u16(), 200, "{}", read.text());
    let rows = app.db.audit_log().unwrap().len();
    for method in [Method::DELETE, Method::PUT, Method::POST] {
        app.call(method, AUDIT, &admin.write_headers(), None)
            .await
            .assert_problem(405, "method-not-allowed");
    }
    assert_eq!(app.db.audit_log().unwrap().len(), rows);
}
