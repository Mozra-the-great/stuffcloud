//! The accounts of persons as an admin manages them (A-09, ADR 0033):
//!
//! - the list: search, filters, pages, the strict query; never a password hash in an answer;
//! - role and state: `If-Match`, dry runs, what ended, the audit rows with the value before and after;
//! - who may: a session that just proved the password, never an API token;
//! - a disabled account answers a login exactly like a wrong password, and no reset link, token
//!   or session lets it in; enabling gives none of them back;
//! - the last usable admin stays, also when two admins remove each other at once, and nobody
//!   changes their own account.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::Role;

use crate::accounts::{account, login};
use crate::common::{Browser, Policy, Reply, TestApp, bearer, csrf_headers};

const USERS: &str = "/api/v1/admin/users";
const PASSPHRASE: &str = "a long passphrase";

async fn person(app: &TestApp, name: &str, role: Role) -> i64 {
    account(app, name, &format!("{name}@example.com"), role, PASSPHRASE)
        .await
        .id
}

/// The admin `root`, freshly logged in.
async fn root(app: &TestApp) -> Browser {
    let id = person(app, "root", Role::Admin).await;
    app.session_for(id)
}

async fn get(app: &TestApp, browser: &Browser, path: &str) -> Reply {
    app.call(Method::GET, path, &browser.read_headers(), None)
        .await
}

async fn put(app: &TestApp, browser: &Browser, path: &str, role: &str, state: &str) -> Reply {
    app.call(
        Method::PUT,
        &format!("{USERS}/{path}"),
        &browser.write_headers(),
        Some(&json!({"role": role, "state": state})),
    )
    .await
}

fn logins(page: &Value) -> Vec<&str> {
    page["users"]
        .as_array()
        .unwrap()
        .iter()
        .map(|user| user["meta"]["login"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn an_admin_lists_searches_and_pages() {
    let app = TestApp::new(Policy::Production);
    let admin = root(&app).await;
    let _alice = person(&app, "alice", Role::User).await;
    let _bob = person(&app, "bob", Role::Moderator).await;
    let _robot = app.service_token("robot", Role::User, &["sites:read"]);
    let _off = put(&app, &admin, "alice", "user", "disabled").await;
    let all = get(&app, &admin, USERS).await;
    assert_eq!(all.status.as_u16(), 200, "{}", all.text());
    assert_eq!(logins(&all.json()), ["alice", "bob", "root"]);
    assert!(all.json().get("next").is_none());
    for (query, expected) in [
        ("?search=BOB%40example", vec!["bob"]),
        ("?search=%25", vec![]),
        ("?role=moderator", vec!["bob"]),
        ("?state=disabled", vec!["alice"]),
        ("?role=user&state=active", vec![]),
        ("?after=bob", vec!["root"]),
    ] {
        let page = get(&app, &admin, &format!("{USERS}{query}")).await.json();
        assert_eq!(logins(&page), expected, "{query}");
    }
    let first = get(&app, &admin, &format!("{USERS}?limit=2")).await.json();
    assert_eq!(first["next"], "bob");
    let problem = get(&app, &admin, &format!("{USERS}?rolle=admin"))
        .await
        .problem(400, "bad-request");
    assert_eq!(problem["detail"], "unknown query parameter \"rolle\"");
}

#[tokio::test]
async fn an_account_shows_everything_but_secrets() {
    let app = TestApp::new(Policy::Production);
    let admin = root(&app).await;
    let id = person(&app, "alice", Role::User).await;
    let reply = get(&app, &admin, &format!("{USERS}/alice")).await;
    assert_eq!(reply.status.as_u16(), 200, "{}", reply.text());
    let document = reply.json();
    assert_eq!(
        reply.header("etag"),
        Some(document["meta"]["etag"].as_str().unwrap())
    );
    assert_eq!(document["role"], "user");
    assert_eq!(document["state"], "active");
    assert_eq!(document["meta"]["id"], id);
    assert_eq!(document["meta"]["login"], "alice");
    assert_eq!(document["meta"]["email"], "alice@example.com");
    assert_eq!(document["meta"]["has_password"], true);
    assert_eq!(document["meta"]["second_factor"], false);
    assert_eq!(document["meta"]["second_factor_overdue"], false);
    assert!(document["meta"].get("disabled_at").is_none());
    assert_eq!(
        document["meta"]["created_at"],
        document["meta"]["updated_at"]
    );
    assert_eq!(document["meta"].as_object().unwrap().len(), 9);
    let list = get(&app, &admin, USERS).await;
    let argon = ["argon2", "$"]
        .iter()
        .any(|part| list.text().contains(part) || reply.text().contains(part));
    assert!(!argon, "a hash in an answer");
    // Neither a service account nor an unknown or impossible name is a person.
    let _robot = app.service_token("robot", Role::User, &["sites:read"]);
    for name in ["robot", "nobody", "NOT%20A%20LOGIN"] {
        get(&app, &admin, &format!("{USERS}/{name}"))
            .await
            .assert_problem(404, "not-found");
        put(&app, &admin, name, "user", "active")
            .await
            .assert_problem(404, "not-found");
    }
}

#[tokio::test]
async fn role_and_state_follow_the_resource_conventions() {
    let app = TestApp::new(Policy::Production);
    let admin = root(&app).await;
    let id = person(&app, "alice", Role::User).await;
    let _session = app.session_for(id);
    let _token = app.token_for(id, "laptop", &["account:read"], None);
    let before = get(&app, &admin, &format!("{USERS}/alice")).await;
    let etag = before.header("etag").unwrap().to_owned();

    let dry = put(&app, &admin, "alice?dry_run=true", "moderator", "disabled").await;
    assert_eq!(dry.status.as_u16(), 200, "{}", dry.text());
    let dry = dry.json();
    assert_eq!(dry["result"], "updated");
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["resource"]["state"], "disabled");
    assert_eq!(
        dry["ended"],
        json!({"sessions": 1, "tokens": 1, "invitations": 0, "reset_links": 0})
    );
    assert_eq!(dry["diff"].as_array().unwrap().len(), 2);
    // Which tokens that are, with the owner and what they may do.
    let tokens = dry["affected_tokens"].as_array().unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0]["meta"]["owner"], "alice");
    assert_eq!(tokens[0]["meta"]["name"], "laptop");
    assert_eq!(tokens[0]["scopes"], json!(["account:read"]));
    let unchanged = get(&app, &admin, &format!("{USERS}/alice")).await;
    assert_eq!(unchanged.header("etag"), Some(etag.as_str()));

    let mut headers = admin.write_headers();
    headers.push(("if-match".to_owned(), etag));
    let body = json!({"role": "moderator", "state": "disabled"});
    let path = format!("{USERS}/alice");
    let written = app.call(Method::PUT, &path, &headers, Some(&body)).await;
    assert_eq!(written.status.as_u16(), 200, "{}", written.text());
    assert_eq!(written.json()["result"], "updated");
    assert_eq!(written.json()["affected_tokens"], dry["affected_tokens"]);
    assert_eq!(
        written.header("etag"),
        written.json()["resource"]["meta"]["etag"].as_str()
    );
    assert!(written.json()["resource"]["meta"]["disabled_at"].is_string());
    // The tag is stale now.
    app.call(Method::PUT, &path, &headers, Some(&body))
        .await
        .assert_problem(412, "precondition-failed");
    // The document of a GET may be sent back as it is.
    let document = get(&app, &admin, &path).await.json();
    let same = app
        .call(Method::PUT, &path, &admin.write_headers(), Some(&document))
        .await;
    assert_eq!(same.json()["result"], "unchanged", "{}", same.text());
    assert!(same.json().get("affected_tokens").is_none());
    assert_eq!(same.json()["diff"], json!([]));

    app.call(
        Method::PUT,
        &path,
        &admin.write_headers(),
        Some(&json!({"role": "root"})),
    )
    .await
    .assert_problem(422, "validation-failed");
    app.call(Method::PUT, &path, &admin.write_headers(), None)
        .await
        .assert_problem(415, "unsupported-media-type");

    let rows: Vec<_> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| ["user.role_changed", "user.disabled"].contains(&entry.action.as_str()))
        .map(|entry| (entry.actor, entry.key, entry.before, entry.after))
        .collect();
    let who = Some(format!("user:{}/session", admin.session.user.id));
    let text = |value: &str| Some(value.to_owned());
    assert_eq!(
        rows,
        [
            (who.clone(), id.to_string(), text("user"), text("moderator")),
            (who, id.to_string(), text("active"), text("disabled")),
        ]
    );
}

#[tokio::test]
async fn only_a_session_that_just_proved_the_password_changes_an_account() {
    let app = TestApp::new(Policy::Production);
    let admin = root(&app).await;
    let _alice = person(&app, "alice", Role::User).await;
    let path = format!("{USERS}/alice");
    let promote = json!({"role": "admin", "state": "active"});
    // A token of an admin reads the accounts but makes nobody an admin, with whatever scope.
    let ops = app.token_for(admin.session.user.id, "ops", &["admin:users:write"], None);
    app.call(Method::PUT, &path, &[bearer(&ops)], Some(&promote))
        .await
        .assert_problem(403, "forbidden");
    let read = app.call(Method::GET, &path, &[bearer(&ops)], None).await;
    assert_eq!(read.json()["role"], "user", "{}", read.text());
    let moderator = app.login("mod", Role::Moderator);
    get(&app, &moderator, &path)
        .await
        .assert_problem(403, "forbidden");
    put(&app, &moderator, "alice", "admin", "active")
        .await
        .assert_problem(403, "forbidden");
    app.clock.advance(6 * 60_000);
    put(&app, &admin, "alice", "admin", "active")
        .await
        .assert_problem(403, "step-up-required");
    let still = get(&app, &admin, &path).await;
    assert_eq!(still.json()["role"], "user");
}

#[tokio::test]
async fn a_disabled_account_answers_like_a_wrong_password() {
    let app = TestApp::new(Policy::Production);
    let admin = root(&app).await;
    let id = person(&app, "alice", Role::User).await;
    let _bob = person(&app, "bob", Role::User).await;
    let browser = app.session_for(id);
    let laptop = app.token_for(id, "laptop", &["account:read"], None);
    let off = put(&app, &admin, "alice", "user", "disabled").await;
    assert_eq!(off.status.as_u16(), 200, "{}", off.text());

    // What was open is closed at once.
    get(&app, &browser, "/api/v1/account")
        .await
        .assert_problem(401, "unauthenticated");
    app.call(Method::GET, "/api/v1/account", &[bearer(&laptop)], None)
        .await
        .assert_problem(401, "unauthenticated");

    let checks = || app.state.accounts().passwords().verifications();
    let before = checks();
    let wrong = login(&app, "bob", "a wrong passphrase").await;
    let work = checks() - before;
    assert_eq!(work, 1);
    for name in ["alice", "alice@example.com"] {
        for password in [PASSPHRASE, "a wrong passphrase"] {
            let before = checks();
            let refused = login(&app, name, password).await;
            assert_eq!(checks() - before, work, "the same work");
            assert_eq!(refused.status, wrong.status);
            assert_eq!(refused.body, wrong.body);
            assert_eq!(refused.set_cookies(), wrong.set_cookies());
        }
    }

    let on = put(&app, &admin, "alice", "user", "active").await;
    assert_eq!(on.status.as_u16(), 200, "{}", on.text());
    get(&app, &browser, "/api/v1/account")
        .await
        .assert_problem(401, "unauthenticated");
    app.call(Method::GET, "/api/v1/account", &[bearer(&laptop)], None)
        .await
        .assert_problem(401, "unauthenticated");
    let back = login(&app, "alice", PASSPHRASE).await;
    assert_eq!(back.status.as_u16(), 200, "{}", back.text());
}

/// Whatever proves who the person is, the start of the session refuses, with the answer of a failed
/// login and without a line about an internal error.
#[tokio::test]
async fn no_other_way_starts_a_session_for_a_disabled_account() {
    let app = TestApp::new(Policy::Production);
    let admin = root(&app).await;
    let id = person(&app, "alice", Role::User).await;
    let _off = put(&app, &admin, "alice", "user", "disabled").await;
    let (parts, ()) = axum::http::Request::new(()).into_parts();
    let refused = stuffcloud_app::auth::start_session(&app.state, &parts, id).await;
    let problem = refused.map(|_started| ()).unwrap_err().body();
    assert_eq!(problem.status, 401);
    let wrong = login(&app, "root", "a wrong passphrase").await.json();
    assert_eq!(wrong["type"], problem.type_uri);
    assert_eq!(wrong["detail"], problem.detail.unwrap());
}

async fn issue(app: &TestApp, admin: &Browser) -> Reply {
    app.call(
        Method::POST,
        "/api/v1/admin/users/alice/password-reset",
        &admin.write_headers(),
        None,
    )
    .await
}

#[tokio::test]
async fn no_reset_link_reaches_a_disabled_account() {
    let app = TestApp::new(Policy::Production);
    let admin = root(&app).await;
    let _alice = person(&app, "alice", Role::User).await;
    let link = issue(&app, &admin).await;
    assert_eq!(link.status.as_u16(), 201, "{}", link.text());
    let _off = put(&app, &admin, "alice", "user", "disabled").await;
    let redeem = json!({
        "token": link.json()["token"],
        "password": "a brand new passphrase",
    });
    for state in ["disabled", "active"] {
        let refused = app
            .call(
                Method::POST,
                "/api/v1/auth/password-reset",
                &csrf_headers(),
                Some(&redeem),
            )
            .await
            .problem(422, "validation-failed");
        assert_eq!(refused["errors"][0]["pointer"], "/token");
        if state == "disabled" {
            let problem = issue(&app, &admin).await.problem(409, "conflict");
            assert_eq!(
                problem["detail"],
                "the account is disabled; enable it first"
            );
            let _on = put(&app, &admin, "alice", "user", "active").await;
        }
    }
}

#[tokio::test]
async fn the_last_usable_admin_and_the_own_account_are_refused() {
    let app = TestApp::new(Policy::Production);
    let admin = root(&app).await;
    for (role, state) in [("user", "active"), ("admin", "disabled")] {
        let problem = put(&app, &admin, "root", role, state)
            .await
            .problem(409, "last-admin");
        assert_eq!(
            problem["detail"],
            "\"root\" is the only active admin with a password; make another person an admin first"
        );
    }
    let _second = person(&app, "second", Role::Admin).await;
    for (role, state) in [("user", "active"), ("admin", "disabled")] {
        put(&app, &admin, "root", role, state)
            .await
            .assert_problem(409, "own-account");
    }
    let same = put(&app, &admin, "root", "admin", "active").await;
    assert_eq!(same.json()["result"], "unchanged", "{}", same.text());
    // Each refusal is counted; the audit log has one row a minute per account and rule (#367).
    let metrics = app.get("/metrics").await.text();
    for rule in ["last_admin", "own_account"] {
        let line = format!("stuffcloud_auth_rejections_total{{reason=\"{rule}\"}} 2");
        assert!(metrics.lines().any(|found| found == line), "{rule}");
    }
    let rows: Vec<_> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "access.denied")
        .map(|entry| (entry.actor, entry.kind, entry.key))
        .collect();
    let who = Some(format!("user:{}", admin.session.user.id));
    let row = |text: &str| (who.clone(), "admin:users".to_owned(), text.to_owned());
    assert_eq!(rows, [row("write:last_admin"), row("write:own_account")]);
}

/// Two admins who disable each other at the same moment: one of them is left, whoever was first.
#[tokio::test]
async fn admins_who_disable_each_other_at_once_leave_one() {
    for _round in 0..4 {
        let app = TestApp::new(Policy::Production);
        let one = root(&app).await;
        let second = person(&app, "second", Role::Admin).await;
        let two = app.session_for(second);
        let (first, other) = tokio::join!(
            put(&app, &one, "second", "admin", "disabled"),
            put(&app, &two, "root", "admin", "disabled"),
        );
        let mut answers = [first.status.as_u16(), other.status.as_u16()];
        answers.sort_unstable();
        // The loser's session has ended (401), or it was too late to count as an admin (409).
        assert_eq!(answers[0], 200);
        assert!([401, 409].contains(&answers[1]), "{answers:?}");
        let admins = app
            .db
            .persons(
                &stuffcloud_core::admin_account::AccountQuery::parse(Some(
                    "role=admin&state=active",
                ))
                .unwrap(),
            )
            .unwrap();
        assert_eq!(admins.accounts.len(), 1);
    }
}

/// #388: a reset link may not reach an admin account (#147), and lowering its role first is no way
/// round that, not later either. The link of the host still works.
#[tokio::test]
async fn a_demotion_opens_no_way_into_the_account_of_another_admin() {
    let app = TestApp::new(Policy::Production);
    let admin = root(&app).await;
    let alice = person(&app, "alice", Role::Admin).await;
    for role in ["user", "moderator", "user"] {
        let changed = put(&app, &admin, "alice", role, "active").await;
        assert_eq!(changed.status.as_u16(), 200, "{}", changed.text());
        let refused = issue(&app, &admin).await.problem(403, "forbidden");
        assert_eq!(
            refused["detail"],
            "this account was an admin, so its reset links are issued only on the host: stuffcloud-app reset-link <login>"
        );
    }
    let shown = get(&app, &admin, &format!("{USERS}/alice")).await.json();
    assert!(
        shown["meta"]["admin_until"]
            .as_str()
            .unwrap()
            .ends_with('Z')
    );
    let back = put(&app, &admin, "alice", "admin", "active").await;
    assert_eq!(back.status.as_u16(), 200, "{}", back.text());
    let issued = app
        .db
        .audit_log()
        .unwrap()
        .iter()
        .filter(|entry| entry.action == "password.reset_issued")
        .count();
    assert_eq!(issued, 0);
    let session = login(&app, "alice", PASSPHRASE).await;
    assert_eq!(
        session.status.as_u16(),
        200,
        "her password is the one she set"
    );
    assert_eq!(app.db.user(alice).unwrap().unwrap().role, Role::Admin);
}
