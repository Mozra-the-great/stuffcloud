//! API tokens and service accounts end to end (A-08, ADR 0023): the secret once, step-up for
//! sessions, the subset rule, immediate refusal of revoked and expired tokens, the per-token
//! rate limit, service accounts and the `tokens` settings group. The provenance of a token and
//! the cascade of a revocation, a rotation and a narrowing, "revoke all tokens of an account"
//! and the credential in the audit log follow (#299); unknown tokens per client address and what
//! a failed write of the last use does are at the end (#300, #306). The matrix of every route and
//! caller is in `authz.rs`; the log redaction in `tests/logging.rs`.

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_core::api_token::{ApiSecret, DAY_MS, format_timestamp};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_db::{AuditEntry, User};

use crate::accounts::burst;
use crate::common::{Policy, Reply, TestApp, bearer, csrf_headers};

const TOKENS: &str = "/api/v1/tokens";
const SETTINGS: &str = "/api/v1/settings/tokens";

fn secret_in(reply: &Reply) -> ApiSecret {
    let json = reply.json();
    ApiSecret::parse(json["secret"].as_str().unwrap().as_bytes()).unwrap()
}

async fn get_with(app: &TestApp, path: &str, secret: &ApiSecret) -> Reply {
    app.call(Method::GET, path, &[bearer(secret)], None).await
}

#[tokio::test]
async fn a_person_issues_and_uses_a_token() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    // A dry run of the create: 200, no secret, nothing stored.
    let dry = app
        .call(
            Method::PUT,
            "/api/v1/tokens/laptop?dry_run=true",
            &alice.write_headers(),
            Some(&json!({"scopes": ["tokens:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(dry.status.as_u16(), 200, "{}", dry.text());
    assert_eq!(dry.json()["result"], "created");
    assert!(dry.json().get("secret").is_none());
    let made = app
        .call(
            Method::PUT,
            "/api/v1/tokens/laptop",
            &alice.write_headers(),
            Some(&json!({"scopes": ["tokens:read", "sites:write"], "expires_at": null})),
        )
        .await;
    assert_eq!(made.status.as_u16(), 201, "{}", made.text());
    let first = secret_in(&made);
    let document = made.json();
    assert_eq!(document["result"], "created");
    assert_eq!(
        document["resource"]["scopes"],
        json!(["sites:write", "tokens:read"])
    );
    assert_eq!(
        document["resource"]["meta"]["prefix"],
        first.visible_prefix()
    );
    assert_eq!(
        made.header("etag"),
        document["resource"]["meta"]["etag"].as_str()
    );
    // A change: 200, no secret, the same secret keeps working.
    let changed = app
        .call(
            Method::PUT,
            "/api/v1/tokens/laptop",
            &alice.write_headers(),
            Some(&json!({"scopes": ["tokens:read", "sites:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(changed.status.as_u16(), 200, "{}", changed.text());
    assert_eq!(changed.json()["result"], "updated");
    assert!(changed.json().get("secret").is_none());

    // Reading never shows the secret, only its prefix.
    let read = app
        .call(
            Method::GET,
            "/api/v1/tokens/laptop",
            &alice.read_headers(),
            None,
        )
        .await;
    assert_eq!(read.status.as_u16(), 200);
    assert!(read.json().get("secret").is_none());
    assert!(!read.text().contains(&first.expose()));
    assert_eq!(read.json()["meta"]["last_used_at"], Value::Null);

    // The token works for what it has, and its use is recorded.
    let listed = get_with(&app, TOKENS, &first).await;
    assert_eq!(listed.status.as_u16(), 200, "{}", listed.text());
    assert_eq!(listed.json()["tokens"].as_array().unwrap().len(), 1);
    assert!(!listed.text().contains(&first.expose()));
    let read = app
        .call(
            Method::GET,
            "/api/v1/tokens/laptop",
            &alice.read_headers(),
            None,
        )
        .await;
    assert!(read.json()["meta"]["last_used_at"].is_string());
    // ... and not for what it lacks (tokens:write).
    app.call(
        Method::PUT,
        "/api/v1/tokens/other",
        &[bearer(&first)],
        Some(&json!({"scopes": [], "expires_at": null})),
    )
    .await
    .assert_problem(403, "forbidden");
}

#[tokio::test]
async fn a_rotation_and_a_revocation_end_the_old_secret_at_once() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    let made = app
        .call(
            Method::PUT,
            "/api/v1/tokens/laptop",
            &alice.write_headers(),
            Some(&json!({"scopes": ["tokens:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(made.status.as_u16(), 201, "{}", made.text());
    let first = secret_in(&made);
    // A dry run of a rotation makes no secret; a rotation ends the old one at once.
    let dry = app
        .call(
            Method::POST,
            "/api/v1/tokens/laptop/rotate?dry_run=true",
            &alice.write_headers(),
            None,
        )
        .await;
    assert_eq!(dry.status.as_u16(), 200, "{}", dry.text());
    assert!(dry.json().get("secret").is_none());
    assert_eq!(get_with(&app, TOKENS, &first).await.status.as_u16(), 200);
    let rotated = app
        .call(
            Method::POST,
            "/api/v1/tokens/laptop/rotate",
            &alice.write_headers(),
            None,
        )
        .await;
    assert_eq!(rotated.status.as_u16(), 200, "{}", rotated.text());
    let second = secret_in(&rotated);
    assert_ne!(second, first);
    get_with(&app, TOKENS, &first)
        .await
        .assert_problem(401, "unauthenticated");
    assert_eq!(get_with(&app, TOKENS, &second).await.status.as_u16(), 200);

    // Revoking: refused from the next request on.
    let revoked = app
        .call(
            Method::DELETE,
            "/api/v1/tokens/laptop",
            &alice.write_headers(),
            None,
        )
        .await;
    assert_eq!(revoked.status.as_u16(), 200, "{}", revoked.text());
    assert_eq!(revoked.json()["result"], "deleted");
    get_with(&app, TOKENS, &second)
        .await
        .assert_problem(401, "unauthenticated");
    app.call(
        Method::GET,
        "/api/v1/tokens/laptop",
        &alice.read_headers(),
        None,
    )
    .await
    .assert_problem(404, "not-found");

    // The audit log names the events, never a secret.
    let actions = app.audit_actions();
    for action in ["token.created", "token.rotated", "token.revoked"] {
        assert!(actions.iter().any(|seen| seen == action), "{actions:?}");
    }
    let audit = format!("{:?}", app.db.audit_log().unwrap());
    for secret in [&first, &second] {
        let text = secret.expose();
        assert!(!audit.contains(&text));
        assert!(!audit.contains(text.strip_prefix("sct_").unwrap()));
    }
}

#[tokio::test]
async fn a_session_steps_up_to_issue_but_not_to_read_or_revoke() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    let kept = app.token_for(alice.session.user.id, "kept", &["sites:read"], None);
    // Six minutes later the login is no longer fresh.
    app.clock.advance(6 * 60_000);
    app.call(
        Method::PUT,
        "/api/v1/tokens/new",
        &alice.write_headers(),
        Some(&json!({"scopes": [], "expires_at": null})),
    )
    .await
    .assert_problem(403, "step-up-required");
    app.call(
        Method::POST,
        "/api/v1/tokens/kept/rotate",
        &alice.write_headers(),
        None,
    )
    .await
    .assert_problem(403, "step-up-required");
    let read = app
        .call(Method::GET, TOKENS, &alice.read_headers(), None)
        .await;
    assert_eq!(read.status.as_u16(), 200, "{}", read.text());
    let revoked = app
        .call(
            Method::DELETE,
            "/api/v1/tokens/kept",
            &alice.write_headers(),
            None,
        )
        .await;
    assert_eq!(revoked.status.as_u16(), 200, "{}", revoked.text());
    get_with(&app, TOKENS, &kept)
        .await
        .assert_problem(401, "unauthenticated");
}

#[tokio::test]
async fn a_token_issues_only_a_subset_of_itself() {
    let app = TestApp::new(Policy::Production);
    let parent = app.service_token("robot", Role::User, &["tokens:write", "sites:read"]);
    let wider = app
        .call(
            Method::PUT,
            "/api/v1/tokens/child",
            &[bearer(&parent)],
            Some(&json!({"scopes": ["sites:write"], "expires_at": null})),
        )
        .await
        .problem(403, "forbidden");
    assert_eq!(
        wider["detail"],
        "the issuer does not have sites:write itself; a token can only grant scopes it has"
    );
    // An admin scope is wider than the token too: 403 before any field rule.
    let admin_scope = app
        .call(
            Method::PUT,
            "/api/v1/tokens/child",
            &[bearer(&parent)],
            Some(&json!({"scopes": ["admin:users:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(admin_scope.status.as_u16(), 403, "{}", admin_scope.text());
    let child = app
        .call(
            Method::PUT,
            "/api/v1/tokens/child",
            &[bearer(&parent)],
            Some(&json!({"scopes": ["sites:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(child.status.as_u16(), 201, "{}", child.text());
    let child = secret_in(&child);
    assert_eq!(
        get_with(&app, "/api/v1/features", &child)
            .await
            .status
            .as_u16(),
        200
    );
    // A token rotates itself with what it has; the old secret ends at once.
    let rotated = app
        .call(
            Method::POST,
            "/api/v1/tokens/test/rotate",
            &[bearer(&parent)],
            None,
        )
        .await;
    assert_eq!(rotated.status.as_u16(), 200, "{}", rotated.text());
    app.call(
        Method::PUT,
        "/api/v1/tokens/again",
        &[bearer(&parent)],
        Some(&json!({"scopes": [], "expires_at": null})),
    )
    .await
    .assert_problem(401, "unauthenticated");
    // A token never stands in for a step-up.
    let fresh = secret_in(&rotated);
    let password = app
        .call(
            Method::POST,
            "/api/v1/account/password",
            &[bearer(&fresh)],
            Some(&json!({"current": "x", "new": "y"})),
        )
        .await;
    assert_eq!(password.status.as_u16(), 403, "{}", password.text());
}

#[tokio::test]
async fn an_expiring_token_issues_only_tokens_that_expire_no_later() {
    let app = TestApp::new(Policy::Production);
    let robot = app
        .db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    let ends = app.state.now_millis() + 2 * DAY_MS;
    let parent = app.token_for(
        robot.id,
        "parent",
        &["tokens:write", "sites:read"],
        Some(ends),
    );
    let reply = app
        .call(
            Method::PUT,
            "/api/v1/tokens/forever",
            &[bearer(&parent)],
            Some(&json!({"scopes": ["sites:read"], "expires_at": null})),
        )
        .await;
    let problem = reply.problem(422, "validation-failed");
    assert_eq!(problem["errors"][0]["pointer"], "/expires_at");
    let within = format_timestamp(ends - DAY_MS).unwrap();
    let reply = app
        .call(
            Method::PUT,
            "/api/v1/tokens/shorter",
            &[bearer(&parent)],
            Some(&json!({"scopes": ["sites:read"], "expires_at": within})),
        )
        .await;
    assert_eq!(reply.status.as_u16(), 201, "{}", reply.text());
}

#[tokio::test]
async fn an_expired_token_is_refused_at_once() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    let ends = app.state.now_millis() + 60_000;
    let short = app.token_for(alice.session.user.id, "short", &["tokens:read"], Some(ends));
    assert_eq!(get_with(&app, TOKENS, &short).await.status.as_u16(), 200);
    app.clock.advance(120_000);
    let problem = get_with(&app, TOKENS, &short)
        .await
        .problem(401, "unauthenticated");
    assert_eq!(
        problem["detail"],
        "the bearer token is not a valid API token (unknown, revoked or expired)"
    );
    // It is gone from the lists too.
    let listed = app
        .call(Method::GET, TOKENS, &alice.read_headers(), None)
        .await;
    assert_eq!(listed.json()["tokens"], json!([]));
}

#[tokio::test]
async fn a_token_beyond_its_pace_is_slowed_down() {
    let app = TestApp::frozen(Policy::Production);
    let busy = app.service_token("robot", Role::User, &["tokens:read"]);
    let calm = app.service_token("other", Role::User, &["tokens:read"]);
    let burst = stuffcloud_app::tokens::TOKEN_PACE.burst;
    for _ in 0..burst {
        assert_eq!(get_with(&app, TOKENS, &busy).await.status.as_u16(), 200);
    }
    let slowed = get_with(&app, TOKENS, &busy).await;
    let problem = slowed.problem(429, "too-many-requests");
    assert_eq!(
        problem["detail"],
        "this API token sent too many requests; try again in 1 second"
    );
    assert_eq!(slowed.header("retry-after"), Some("1"));
    // Another token has its own pace.
    assert_eq!(get_with(&app, TOKENS, &calm).await.status.as_u16(), 200);
    // After the interval one more request passes.
    app.clock
        .advance(stuffcloud_app::tokens::TOKEN_PACE.interval_ms);
    assert_eq!(get_with(&app, TOKENS, &busy).await.status.as_u16(), 200);
}

async fn put_role(app: &TestApp, headers: &[(String, String)], path: &str, role: &str) -> Reply {
    app.call(Method::PUT, path, headers, Some(&json!({ "role": role })))
        .await
}

#[tokio::test]
async fn a_service_account_put_answers_201_only_when_it_creates() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let headers = admin.write_headers();
    // A dry run of a creation creates nothing: 200, and the account is still unknown.
    let dry = put_role(
        &app,
        &headers,
        "/api/v1/admin/service-accounts/deployer?dry_run=true",
        "user",
    )
    .await;
    assert_eq!(dry.status.as_u16(), 200, "{}", dry.text());
    assert_eq!(dry.json()["result"], "created");
    assert_eq!(dry.json()["dry_run"], true);
    let unknown = app
        .call(
            Method::GET,
            "/api/v1/admin/service-accounts/deployer",
            &admin.read_headers(),
            None,
        )
        .await;
    assert_eq!(unknown.status.as_u16(), 404, "{}", unknown.text());
    let created = put_role(
        &app,
        &headers,
        "/api/v1/admin/service-accounts/deployer",
        "user",
    )
    .await;
    assert_eq!(created.status.as_u16(), 201, "{}", created.text());
    // A write that changes or keeps an account answers 200.
    let unchanged = put_role(
        &app,
        &headers,
        "/api/v1/admin/service-accounts/deployer",
        "user",
    )
    .await;
    assert_eq!(unchanged.status.as_u16(), 200, "{}", unchanged.text());
    assert_eq!(unchanged.json()["result"], "unchanged");
    let updated = put_role(
        &app,
        &headers,
        "/api/v1/admin/service-accounts/deployer",
        "moderator",
    )
    .await;
    assert_eq!(updated.status.as_u16(), 200, "{}", updated.text());
    assert_eq!(updated.json()["result"], "updated");
    assert_ne!(updated.header("etag"), created.header("etag"));
}

#[tokio::test]
async fn admins_manage_service_accounts_and_their_tokens() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let _alice = app.login("alice", Role::User);
    let created = app
        .call(
            Method::PUT,
            "/api/v1/admin/service-accounts/deployer",
            &admin.write_headers(),
            Some(&json!({"role": "user"})),
        )
        .await;
    assert_eq!(created.status.as_u16(), 201, "{}", created.text());
    assert_eq!(created.json()["resource"]["meta"]["login"], "deployer");
    let conflict = app
        .call(
            Method::PUT,
            "/api/v1/admin/service-accounts/alice",
            &admin.write_headers(),
            Some(&json!({"role": "user"})),
        )
        .await
        .problem(409, "conflict");
    assert_eq!(
        conflict["detail"],
        "\"alice\" is a person's account; a service account needs a login of its own"
    );
    let listed = app
        .call(
            Method::GET,
            "/api/v1/admin/service-accounts",
            &admin.read_headers(),
            None,
        )
        .await;
    assert_eq!(listed.json()["service_accounts"][0]["role"], "user");
    let account = app
        .call(
            Method::GET,
            "/api/v1/admin/service-accounts/deployer",
            &admin.read_headers(),
            None,
        )
        .await;
    assert_eq!(account.json()["role"], "user");
    assert_eq!(
        account.header("etag"),
        account.json()["meta"]["etag"].as_str()
    );

    // The admin issues the service account's token; a person's token is the person's.
    let issued = app
        .call(
            Method::PUT,
            "/api/v1/admin/users/deployer/tokens/ci",
            &admin.write_headers(),
            Some(&json!({"scopes": ["sites:write"], "expires_at": null})),
        )
        .await;
    assert_eq!(issued.status.as_u16(), 201, "{}", issued.text());
    let secret = secret_in(&issued);
    let problem = app
        .call(
            Method::PUT,
            "/api/v1/admin/users/alice/tokens/ci",
            &admin.write_headers(),
            Some(&json!({"scopes": [], "expires_at": null})),
        )
        .await
        .problem(403, "forbidden");
    assert_eq!(
        problem["detail"],
        "an admin issues tokens for service accounts only; a person's tokens are made by the person"
    );
    let all = app
        .call(
            Method::GET,
            "/api/v1/admin/tokens",
            &admin.read_headers(),
            None,
        )
        .await;
    assert_eq!(all.json()["tokens"][0]["meta"]["owner"], "deployer");
    assert!(!all.text().contains(&secret.expose()));
    // The service account acts through its token, within its role.
    get_with(&app, "/api/v1/admin/tokens", &secret)
        .await
        .assert_problem(403, "forbidden");
}

#[tokio::test]
async fn admins_read_rotate_and_revoke_any_accounts_tokens() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let created = app
        .call(
            Method::PUT,
            "/api/v1/admin/service-accounts/deployer",
            &admin.write_headers(),
            Some(&json!({"role": "user"})),
        )
        .await;
    assert_eq!(created.status.as_u16(), 201, "{}", created.text());
    let issued = app
        .call(
            Method::PUT,
            "/api/v1/admin/users/deployer/tokens/ci",
            &admin.write_headers(),
            Some(&json!({"scopes": ["sites:write"], "expires_at": null})),
        )
        .await;
    assert_eq!(issued.status.as_u16(), 201, "{}", issued.text());
    // Every account's tokens by login: list, read, rotate, revoke.
    let of_account = app
        .call(
            Method::GET,
            "/api/v1/admin/users/deployer/tokens",
            &admin.read_headers(),
            None,
        )
        .await;
    assert_eq!(of_account.json()["tokens"][0]["meta"]["name"], "ci");
    let one = app
        .call(
            Method::GET,
            "/api/v1/admin/users/deployer/tokens/ci",
            &admin.read_headers(),
            None,
        )
        .await;
    assert_eq!(one.status.as_u16(), 200, "{}", one.text());
    assert_eq!(one.header("etag"), one.json()["meta"]["etag"].as_str());
    let rotated = app
        .call(
            Method::POST,
            "/api/v1/admin/users/deployer/tokens/ci/rotate",
            &admin.write_headers(),
            None,
        )
        .await;
    assert_eq!(rotated.status.as_u16(), 200, "{}", rotated.text());
    let secret = secret_in(&rotated);
    assert_eq!(
        get_with(&app, "/api/v1/features", &secret)
            .await
            .status
            .as_u16(),
        200
    );
    let revoked = app
        .call(
            Method::DELETE,
            "/api/v1/admin/users/deployer/tokens/ci",
            &admin.write_headers(),
            None,
        )
        .await;
    assert_eq!(revoked.json()["result"], "deleted");
    get_with(&app, "/api/v1/features", &secret)
        .await
        .assert_problem(401, "unauthenticated");
    let secret = secret_in(
        &app.call(
            Method::PUT,
            "/api/v1/admin/users/deployer/tokens/ci",
            &admin.write_headers(),
            Some(&json!({"scopes": ["sites:write"], "expires_at": null})),
        )
        .await,
    );

    // Deleting the account revokes its tokens at once.
    let deleted = app
        .call(
            Method::DELETE,
            "/api/v1/admin/service-accounts/deployer",
            &admin.write_headers(),
            None,
        )
        .await;
    assert_eq!(deleted.status.as_u16(), 200, "{}", deleted.text());
    get_with(&app, "/api/v1/features", &secret)
        .await
        .assert_problem(401, "unauthenticated");
}

#[tokio::test]
async fn the_tokens_settings_group_bounds_admin_scopes() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let written = app
        .call(
            Method::PUT,
            SETTINGS,
            &admin.write_headers(),
            Some(&json!({"admin_max_days": 30})),
        )
        .await;
    assert!(written.status.is_success(), "{}", written.text());
    let read = app.get(SETTINGS).await;
    assert_eq!(read.status.as_u16(), 200);
    assert_eq!(read.json()["admin_max_days"], 30);
    let _robot = app
        .call(
            Method::PUT,
            "/api/v1/admin/service-accounts/ops",
            &admin.write_headers(),
            Some(&json!({"role": "admin"})),
        )
        .await;
    let now = app.state.now_millis();
    let at = |days: i64| format_timestamp(now + days * DAY_MS).unwrap();
    let too_long = app
        .call(
            Method::PUT,
            "/api/v1/admin/users/ops/tokens/zones",
            &admin.write_headers(),
            Some(&json!({"scopes": ["admin:zones:write"], "expires_at": at(31)})),
        )
        .await
        .problem(422, "validation-failed");
    assert_eq!(too_long["errors"][0]["pointer"], "/expires_at");
    let within = app
        .call(
            Method::PUT,
            "/api/v1/admin/users/ops/tokens/zones",
            &admin.write_headers(),
            Some(&json!({"scopes": ["admin:zones:write"], "expires_at": at(29)})),
        )
        .await;
    assert_eq!(within.status.as_u16(), 201, "{}", within.text());
    // Removing the group brings back the default (a read finds no group then).
    let removed = app
        .call(Method::DELETE, SETTINGS, &admin.write_headers(), None)
        .await;
    assert!(removed.status.is_success(), "{}", removed.text());
    app.get(SETTINGS).await.assert_problem(404, "not-found");
}

const ADMIN_TOKENS: &str = "/api/v1/admin/users";

/// A service account `robot` with a token `test` (`tokens:write`, `sites:read`).
fn robot_with_parent(app: &TestApp) -> (User, ApiSecret, i64) {
    let robot = app
        .db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    let parent = app.token_for(robot.id, "test", &["tokens:write", "sites:read"], None);
    let id = token_id(app, robot.id, "test");
    (robot, parent, id)
}

fn token_id(app: &TestApp, owner: i64, name: &str) -> i64 {
    app.db
        .token(owner, name, app.state.now_millis())
        .unwrap()
        .unwrap()
        .id
}

/// A child `name` made by `parent` (`sites:read`, no expiry).
/// Whether a secret is accepted (`/features` is public, so only the credential is judged).
async fn alive(app: &TestApp, secret: &ApiSecret) -> bool {
    get_with(app, "/api/v1/features", secret)
        .await
        .status
        .as_u16()
        == 200
}

fn user_id(app: &TestApp, login: &str) -> i64 {
    app.db
        .user_by_login(&stuffcloud_core::account::Login::parse(login).unwrap())
        .unwrap()
        .unwrap()
        .id
}

async fn make_child(app: &TestApp, parent: &ApiSecret, name: &str) -> ApiSecret {
    let made = app
        .call(
            Method::PUT,
            &format!("{TOKENS}/{name}"),
            &[bearer(parent)],
            Some(&json!({"scopes": ["sites:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(made.status.as_u16(), 201, "{}", made.text());
    secret_in(&made)
}

fn names_of(list: &Value) -> Vec<String> {
    let mut names: Vec<String> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|document| document["meta"]["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

fn audit_rows(app: &TestApp, action: &str) -> Vec<AuditEntry> {
    app.db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == action)
        .collect()
}

#[tokio::test]
async fn a_token_records_who_made_it_and_the_list_shows_it() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let (robot, parent, parent_id) = robot_with_parent(&app);
    let _child = make_child(&app, &parent, "child").await;
    let child_id = token_id(&app, robot.id, "child");
    let list = app
        .call(
            Method::GET,
            &format!("{ADMIN_TOKENS}/robot/tokens"),
            &admin.read_headers(),
            None,
        )
        .await
        .json();
    let tokens = list["tokens"].as_array().unwrap();
    let issued_by = |name: &str| {
        tokens
            .iter()
            .find(|document| document["meta"]["name"] == name)
            .unwrap()["meta"]["issued_by"]
            .clone()
    };
    assert_eq!(issued_by("child"), json!(parent_id));
    assert_eq!(issued_by("test"), Value::Null);
    // A session made the parent (here: the test fixture, no issuer): the field is `null`, not absent.
    assert!(tokens[0]["meta"].get("issued_by").is_some());
    // The audit row of the create names the credential: the account and the token.
    let created = audit_rows(&app, "token.created");
    let by_token = created
        .iter()
        .find(|entry| entry.key == child_id.to_string())
        .unwrap();
    assert_eq!(
        by_token.actor,
        Some(format!("user:{}/token:{parent_id}", robot.id))
    );
    // A change never changes who made it.
    let again = app
        .call(
            Method::PUT,
            &format!("{ADMIN_TOKENS}/robot/tokens/child"),
            &admin.write_headers(),
            Some(&json!({"scopes": ["sites:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(again.status.as_u16(), 200, "{}", again.text());
    assert_eq!(
        again.json()["resource"]["meta"]["issued_by"],
        json!(parent_id)
    );
}

#[tokio::test]
async fn revoking_a_token_revokes_what_it_made_and_names_it() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let (robot, parent, parent_id) = robot_with_parent(&app);
    let child = make_child(&app, &parent, "child").await;
    // A grandchild: the child needs `tokens:write` to make one.
    let _ = app.token_for(robot.id, "other", &["sites:read"], None);
    let wide = app
        .call(
            Method::PUT,
            &format!("{TOKENS}/wide"),
            &[bearer(&parent)],
            Some(&json!({"scopes": ["tokens:write", "sites:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(wide.status.as_u16(), 201, "{}", wide.text());
    let wide = secret_in(&wide);
    let grandchild = app
        .call(
            Method::PUT,
            &format!("{TOKENS}/grandchild"),
            &[bearer(&wide)],
            Some(&json!({"scopes": ["sites:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(grandchild.status.as_u16(), 201, "{}", grandchild.text());
    let grandchild = secret_in(&grandchild);
    let path = format!("{ADMIN_TOKENS}/robot/tokens/test");
    // A dry run lists what would go and keeps all of it.
    let would = app
        .call(
            Method::DELETE,
            &format!("{path}?dry_run=true"),
            &admin.write_headers(),
            None,
        )
        .await;
    assert_eq!(would.status.as_u16(), 200, "{}", would.text());
    assert_eq!(would.json()["dry_run"], true);
    assert_eq!(
        names_of(&would.json()["cascaded"]),
        ["child", "grandchild", "wide"]
    );
    assert!(alive(&app, &grandchild).await);
    // The real revocation takes the whole tree, and only it ("other" has no issuer).
    let revoked = app
        .call(Method::DELETE, &path, &admin.write_headers(), None)
        .await;
    assert_eq!(revoked.status.as_u16(), 200, "{}", revoked.text());
    let body = revoked.json();
    assert_eq!(body["result"], "deleted");
    assert_eq!(names_of(&body["cascaded"]), ["child", "grandchild", "wide"]);
    for secret in [&parent, &child, &wide, &grandchild] {
        get_with(&app, TOKENS, secret)
            .await
            .assert_problem(401, "unauthenticated");
    }
    let rest = app
        .call(
            Method::GET,
            &format!("{ADMIN_TOKENS}/robot/tokens"),
            &admin.read_headers(),
            None,
        )
        .await
        .json();
    assert_eq!(names_of(&rest["tokens"]), ["other"]);
    // Each is audited as revoked by the admin's session; the parent is not among the children.
    let rows = audit_rows(&app, "token.revoked");
    assert_eq!(rows.len(), 4);
    let expected = Some(format!("user:{}/session", admin.session.user.id));
    assert!(rows.iter().all(|row| row.actor == expected), "{rows:?}");
    assert!(rows.iter().any(|row| row.key == parent_id.to_string()));
}

#[tokio::test]
async fn rotating_a_token_revokes_what_it_made_and_keeps_it() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let (_robot, parent, _id) = robot_with_parent(&app);
    let child = make_child(&app, &parent, "child").await;
    let rotated = app
        .call(
            Method::POST,
            &format!("{ADMIN_TOKENS}/robot/tokens/test/rotate"),
            &admin.write_headers(),
            None,
        )
        .await;
    assert_eq!(rotated.status.as_u16(), 200, "{}", rotated.text());
    let body = rotated.json();
    assert_eq!(names_of(&body["cascaded"]), ["child"]);
    let fresh = secret_in(&rotated);
    get_with(&app, TOKENS, &child)
        .await
        .assert_problem(401, "unauthenticated");
    get_with(&app, TOKENS, &parent)
        .await
        .assert_problem(401, "unauthenticated");
    assert!(alive(&app, &fresh).await);
    // Nothing made: no `cascaded` field at all.
    let plain = app
        .call(
            Method::POST,
            &format!("{ADMIN_TOKENS}/robot/tokens/test/rotate"),
            &admin.write_headers(),
            None,
        )
        .await;
    assert!(plain.json().get("cascaded").is_none());
}

#[tokio::test]
async fn narrowing_a_token_revokes_the_children_it_no_longer_covers() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let (_robot, parent, _id) = robot_with_parent(&app);
    let child = make_child(&app, &parent, "child").await;
    let path = format!("{ADMIN_TOKENS}/robot/tokens/test");
    // Unchanged: nothing goes.
    let same = app
        .call(
            Method::PUT,
            &path,
            &admin.write_headers(),
            Some(&json!({"scopes": ["tokens:write", "sites:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(same.json()["result"], "unchanged");
    assert!(same.json().get("cascaded").is_none());
    assert!(alive(&app, &child).await);
    // Narrower than the child: a dry run says so, the real change does it.
    let narrower = json!({"scopes": ["tokens:write"], "expires_at": null});
    let would = app
        .call(
            Method::PUT,
            &format!("{path}?dry_run=true"),
            &admin.write_headers(),
            Some(&narrower),
        )
        .await;
    assert_eq!(names_of(&would.json()["cascaded"]), ["child"]);
    assert!(alive(&app, &child).await);
    let changed = app
        .call(Method::PUT, &path, &admin.write_headers(), Some(&narrower))
        .await;
    assert_eq!(changed.json()["result"], "updated");
    assert_eq!(names_of(&changed.json()["cascaded"]), ["child"]);
    get_with(&app, TOKENS, &child)
        .await
        .assert_problem(401, "unauthenticated");
    assert!(alive(&app, &parent).await);
}

/// #348: a create deletes the account's expired tokens with what they made. A child whose expiry was
/// lifted still worked, and nothing said that it was gone.
#[tokio::test]
async fn a_create_names_the_live_tokens_that_go_with_an_expired_one() {
    let app = TestApp::frozen(Policy::Production);
    let maker = app.service_token("robot", Role::User, &["tokens:write", "sites:read"]);
    let robot = user_id(&app, "robot");
    let ends = app.state.now_millis() + 10_000;
    let parent = app.token_for(robot, "parent", &["tokens:write", "sites:read"], Some(ends));
    let short = app
        .call(
            Method::PUT,
            &format!("{TOKENS}/child"),
            &[bearer(&parent)],
            Some(&json!({
                "scopes": ["sites:read"],
                "expires_at": format_timestamp(ends - 5_000).unwrap(),
            })),
        )
        .await;
    assert_eq!(short.status.as_u16(), 201, "{}", short.text());
    // Lifted by somebody whom the parent's limit does not bind.
    let _same = app.token_for(robot, "child", &["sites:read"], None);
    app.clock.advance(10_000);
    let body = json!({"scopes": ["sites:read"], "expires_at": null});
    let would = app
        .call(
            Method::PUT,
            &format!("{TOKENS}/new?dry_run=true"),
            &[bearer(&maker)],
            Some(&body),
        )
        .await;
    assert_eq!(names_of(&would.json()["cascaded"]), ["child"]);
    let made = app
        .call(
            Method::PUT,
            &format!("{TOKENS}/new"),
            &[bearer(&maker)],
            Some(&body),
        )
        .await;
    assert_eq!(made.status.as_u16(), 201, "{}", made.text());
    assert_eq!(names_of(&made.json()["cascaded"]), ["child"]);
    let left = app.db.tokens_of(robot, app.state.now_millis()).unwrap();
    assert!(left.iter().all(|token| token.name != "child"));
}

#[tokio::test]
async fn an_earlier_expiry_revokes_the_children_that_would_outlive_it() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let robot = app
        .db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    let now = app.state.now_millis();
    let parent = app.token_for(
        robot.id,
        "test",
        &["tokens:write", "sites:read"],
        Some(now + 10 * DAY_MS),
    );
    let late = format_timestamp(now + 9 * DAY_MS).unwrap();
    let early = format_timestamp(now + 3 * DAY_MS).unwrap();
    let make = |name: &'static str, expires: String| {
        let app = &app;
        let parent = &parent;
        async move {
            app.call(
                Method::PUT,
                &format!("{TOKENS}/{name}"),
                &[bearer(parent)],
                Some(&json!({"scopes": ["sites:read"], "expires_at": expires})),
            )
            .await
        }
    };
    assert_eq!(make("late", late).await.status.as_u16(), 201);
    assert_eq!(make("early", early).await.status.as_u16(), 201);
    let shorter = format_timestamp(now + 5 * DAY_MS).unwrap();
    let changed = app
        .call(
            Method::PUT,
            &format!("{ADMIN_TOKENS}/robot/tokens/test"),
            &admin.write_headers(),
            Some(&json!({"scopes": ["tokens:write", "sites:read"], "expires_at": shorter})),
        )
        .await;
    assert_eq!(changed.status.as_u16(), 200, "{}", changed.text());
    assert_eq!(names_of(&changed.json()["cascaded"]), ["late"]);
}

#[tokio::test]
async fn a_person_revokes_all_their_tokens_and_what_they_made() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    let bob = app.login("bob", Role::User);
    let id = alice.session.user.id;
    let first = app.token_for(id, "first", &["tokens:write", "sites:read"], None);
    let _second = app.token_for(id, "second", &["tokens:read"], None);
    let kept = app.token_for(bob.session.user.id, "kept", &["tokens:read"], None);
    let kid = make_child(&app, &first, "kid").await;
    // A dry run changes nothing.
    let would = app
        .call(
            Method::DELETE,
            &format!("{TOKENS}?dry_run=true"),
            &alice.write_headers(),
            None,
        )
        .await;
    assert_eq!(would.status.as_u16(), 200, "{}", would.text());
    assert_eq!(would.json()["dry_run"], true);
    assert_eq!(would.json()["revoked"], 3);
    assert!(alive(&app, &first).await);
    // The real one: a count, the documents without secrets, and bob's token is untouched.
    let done = app
        .call(Method::DELETE, TOKENS, &alice.write_headers(), None)
        .await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    let body = done.json();
    assert_eq!(body["revoked"], 3);
    assert_eq!(names_of(&body["tokens"]), ["first", "kid", "second"]);
    assert!(!done.text().contains(&first.expose()));
    for secret in [&first, &kid] {
        get_with(&app, TOKENS, secret)
            .await
            .assert_problem(401, "unauthenticated");
    }
    assert!(alive(&app, &kept).await);
    // Idempotent: nothing left is an empty list, not an error.
    let again = app
        .call(Method::DELETE, TOKENS, &alice.write_headers(), None)
        .await;
    assert_eq!(again.status.as_u16(), 200);
    assert_eq!(again.json()["revoked"], 0);
    assert_eq!(again.json()["tokens"], json!([]));
    // The audit rows name the session.
    let rows = audit_rows(&app, "token.revoked");
    assert_eq!(rows.len(), 3);
    let expected = Some(format!("user:{id}/session"));
    assert!(rows.iter().all(|row| row.actor == expected), "{rows:?}");
}

#[tokio::test]
async fn a_token_may_revoke_all_tokens_of_its_account_itself() {
    let app = TestApp::new(Policy::Production);
    let alice = app.login("alice", Role::User);
    let id = alice.session.user.id;
    let writer = app.token_for(id, "writer", &["tokens:write"], None);
    let reader = app.token_for(id, "reader", &["tokens:read"], None);
    let writer_id = token_id(&app, id, "writer");
    // A token without `tokens:write` is refused and changes nothing.
    app.call(Method::DELETE, TOKENS, &[bearer(&reader)], None)
        .await
        .assert_problem(403, "forbidden");
    assert!(alive(&app, &reader).await);
    // One with it revokes everything, itself included: its secret is refused from then on.
    let done = app
        .call(Method::DELETE, TOKENS, &[bearer(&writer)], None)
        .await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    assert_eq!(done.json()["revoked"], 2);
    get_with(&app, TOKENS, &writer)
        .await
        .assert_problem(401, "unauthenticated");
    get_with(&app, TOKENS, &reader)
        .await
        .assert_problem(401, "unauthenticated");
    // Audited with the token that did it.
    let rows = audit_rows(&app, "token.revoked");
    assert_eq!(rows.len(), 2);
    let expected = Some(format!("user:{id}/token:{writer_id}"));
    assert!(rows.iter().all(|row| row.actor == expected), "{rows:?}");
    // A revoked and an expired token are refused, a request without credentials too.
    app.call(Method::DELETE, TOKENS, &[bearer(&writer)], None)
        .await
        .assert_problem(401, "unauthenticated");
    let ends = app.state.now_millis() + 60_000;
    let short = app.token_for(id, "short", &["tokens:write"], Some(ends));
    app.clock.advance(120_000);
    app.call(Method::DELETE, TOKENS, &[bearer(&short)], None)
        .await
        .assert_problem(401, "unauthenticated");
    app.call(Method::DELETE, TOKENS, &csrf_headers(), None)
        .await
        .assert_problem(401, "unauthenticated");
}

#[tokio::test]
async fn an_admin_revokes_all_tokens_of_an_account() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let moderator = app.login("mod", Role::Moderator);
    let alice = app.login("alice", Role::User);
    let id = alice.session.user.id;
    let one = app.token_for(id, "one", &["tokens:read"], None);
    let path = format!("{ADMIN_TOKENS}/alice/tokens");
    // Who may: a role without the permission, a token without the scope, a user.
    app.call(Method::DELETE, &path, &moderator.write_headers(), None)
        .await
        .assert_problem(403, "forbidden");
    app.call(Method::DELETE, &path, &alice.write_headers(), None)
        .await
        .assert_problem(403, "forbidden");
    let scoped = app.service_token("scoped", Role::Admin, &["admin:tokens:read"]);
    app.call(Method::DELETE, &path, &[bearer(&scoped)], None)
        .await
        .assert_problem(403, "forbidden");
    assert!(alive(&app, &one).await);
    // An admin's token with `admin:tokens:write` may; the audit row names it.
    let writer = app.service_token("writer", Role::Admin, &["admin:tokens:write"]);
    let writer_owner = user_id(&app, "writer");
    let writer_id = token_id(&app, writer_owner, "test");
    let would = app
        .call(
            Method::DELETE,
            &format!("{path}?dry_run=true"),
            &[bearer(&writer)],
            None,
        )
        .await;
    assert_eq!(would.json()["revoked"], 1);
    assert!(alive(&app, &one).await);
    let done = app
        .call(Method::DELETE, &path, &[bearer(&writer)], None)
        .await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    assert_eq!(done.json()["revoked"], 1);
    get_with(&app, TOKENS, &one)
        .await
        .assert_problem(401, "unauthenticated");
    let rows = audit_rows(&app, "token.revoked");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].actor,
        Some(format!("user:{writer_owner}/token:{writer_id}"))
    );
    // An admin session may too; an unknown account is a 404, a malformed login too.
    let session = app
        .call(Method::DELETE, &path, &admin.write_headers(), None)
        .await;
    assert_eq!(session.status.as_u16(), 200, "{}", session.text());
    assert_eq!(session.json()["revoked"], 0);
    app.call(
        Method::DELETE,
        &format!("{ADMIN_TOKENS}/nobody/tokens"),
        &admin.write_headers(),
        None,
    )
    .await
    .assert_problem(404, "not-found");
    app.call(
        Method::DELETE,
        &format!("{ADMIN_TOKENS}/{{login}}/tokens"),
        &admin.write_headers(),
        None,
    )
    .await
    .assert_problem(404, "not-found");
    // Anything but the dry-run parameter is refused.
    app.call(
        Method::DELETE,
        &format!("{path}?all=true"),
        &admin.write_headers(),
        None,
    )
    .await
    .assert_problem(400, "bad-request");
}

// ----- A token changes and rotates only itself and what it made (#317) -----

const FOREIGN: &str = "a token changes or rotates only itself and the tokens it made";

/// Regression of #317: a token rotated a token of its account that it did not make, and its own
/// parent, got their secrets and so escaped the cascade; and it changed them through `PUT`.
#[tokio::test]
async fn a_token_rotates_and_changes_only_itself_and_what_it_made() {
    let app = TestApp::new(Policy::Production);
    let (robot, parent, _parent_id) = robot_with_parent(&app);
    // A token of the same account that the session made, within the parent.
    let peer = app.token_for(robot.id, "peer", &["sites:read"], None);
    let child = make_child(&app, &parent, "child").await;
    // The child may make tokens too: it then rotates its own parent, which it did not make.
    let wide = app
        .call(
            Method::PUT,
            &format!("{TOKENS}/wide"),
            &[bearer(&parent)],
            Some(&json!({"scopes": ["tokens:write", "sites:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(wide.status.as_u16(), 201, "{}", wide.text());
    let wide = secret_in(&wide);
    for (secret, name) in [
        (&parent, "peer"),
        (&wide, "test"),
        (&wide, "peer"),
        (&wide, "child"),
    ] {
        let rotate = app
            .call(
                Method::POST,
                &format!("{TOKENS}/{name}/rotate"),
                &[bearer(secret)],
                None,
            )
            .await
            .problem(403, "forbidden");
        assert_eq!(rotate["detail"], FOREIGN, "{name}");
        let change = app
            .call(
                Method::PUT,
                &format!("{TOKENS}/{name}"),
                &[bearer(secret)],
                Some(&json!({"scopes": ["sites:read"], "expires_at": null})),
            )
            .await
            .problem(403, "forbidden");
        assert_eq!(change["detail"], FOREIGN, "{name}");
    }
    // Every secret still works; nothing was rotated or changed.
    for secret in [&parent, &peer, &child, &wide] {
        assert!(alive(&app, secret).await);
    }
    assert!(
        audit_rows(&app, "token.rotated").is_empty(),
        "nothing was rotated"
    );
    assert!(
        audit_rows(&app, "token.updated").is_empty(),
        "nothing was changed"
    );
    // What it made it rotates and changes; its own new secret ends the child's old one.
    let rotated = app
        .call(
            Method::POST,
            &format!("{TOKENS}/child/rotate"),
            &[bearer(&parent)],
            None,
        )
        .await;
    assert_eq!(rotated.status.as_u16(), 200, "{}", rotated.text());
    assert!(!alive(&app, &child).await);
    let narrowed = app
        .call(
            Method::PUT,
            &format!("{TOKENS}/child"),
            &[bearer(&parent)],
            Some(&json!({"scopes": [], "expires_at": null})),
        )
        .await;
    assert_eq!(narrowed.json()["result"], "updated", "{}", narrowed.text());
    // Revoking the parent takes everything it made, the rotated child included.
    let fresh = secret_in(&rotated);
    let revoked = app
        .call(
            Method::DELETE,
            &format!("{TOKENS}/test"),
            &[bearer(&parent)],
            None,
        )
        .await;
    assert_eq!(revoked.status.as_u16(), 200, "{}", revoked.text());
    assert!(!alive(&app, &fresh).await);
    assert!(!alive(&app, &wide).await);
    assert!(alive(&app, &peer).await);
}

/// A lower role of a service account names what its tokens made beyond it, before and after (#39). Its
/// own tokens stay, so they are not named.
#[tokio::test]
async fn a_role_change_of_a_service_account_names_the_tokens() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let ops = app.service_token(
        "ops",
        Role::Admin,
        &["tokens:write", "sites:read", "admin:settings:read"],
    );
    let expiry = format_timestamp(app.state.now_millis() + DAY_MS).unwrap();
    for (name, scope) in [("high", "admin:settings:read"), ("low", "sites:read")] {
        let made = app
            .call(
                Method::PUT,
                &format!("{TOKENS}/{name}"),
                &[bearer(&ops)],
                Some(&json!({"scopes": [scope], "expires_at": expiry})),
            )
            .await;
        assert_eq!(made.status.as_u16(), 201, "{name}");
    }
    let lower = async |query: &str| {
        app.call(
            Method::PUT,
            &format!("/api/v1/admin/service-accounts/ops{query}"),
            &admin.write_headers(),
            Some(&json!({"role": "user"})),
        )
        .await
        .json()
    };
    for query in ["?dry_run=true", ""] {
        let answer = lower(query).await;
        assert_eq!(answer["result"], "updated", "{query:?}");
        let tokens = answer["affected_tokens"].as_array().unwrap();
        assert_eq!(tokens.len(), 1, "{query:?}");
        assert_eq!(tokens[0]["meta"]["name"], "high");
        assert_eq!(tokens[0]["meta"]["owner"], "ops");
    }
    assert!(lower("").await.get("affected_tokens").is_none());
}

/// A higher role of a service account names the tokens that get scopes back, in the dry run too: a leaked
/// one that slept would work again without anybody noticing.
#[tokio::test]
async fn raising_a_service_account_names_the_tokens_that_wake_up() {
    let app = TestApp::frozen(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let robot = app.service_token("robot", Role::User, &["sites:read"]);
    let login = stuffcloud_core::account::Login::parse("robot").unwrap();
    let owner = app.db.user_by_login(&login).unwrap().unwrap().id;
    let now = app.state.now_millis();
    let _asleep = app.token_for(owner, "asleep", &["sites:read", "admin:users:write"], None);
    let _writes = app.token_for(owner, "mod", &["moderation:write"], None);
    let _last = app.token_for(owner, "last", &["admin:audit:read"], Some(now + 1));
    let _over = app.token_for(owner, "over", &["admin:audit:read"], Some(now));
    let put = async |role: &str, query: &str| {
        app.call(
            Method::PUT,
            &format!("/api/v1/admin/service-accounts/robot{query}"),
            &admin.write_headers(),
            Some(&json!({"role": role})),
        )
        .await
        .json()
    };
    let names = |answer: &Value| -> Vec<String> {
        answer["woken_tokens"]
            .as_array()
            .map_or_else(Vec::new, |tokens| {
                tokens
                    .iter()
                    .map(|token| token["meta"]["name"].as_str().unwrap().to_owned())
                    .collect()
            })
    };
    for query in ["?dry_run=true", ""] {
        assert_eq!(names(&put("moderator", query).await), ["mod"], "{query:?}");
    }
    for query in ["?dry_run=true", ""] {
        let raised = put("admin", query).await;
        assert_eq!(names(&raised), ["asleep", "last"], "{query:?}");
        assert!(raised.get("affected_tokens").is_none());
    }
    // Nothing wakes up with the same or a lower role, and then the member is absent.
    for role in ["admin", "user"] {
        assert!(put(role, "").await.get("woken_tokens").is_none(), "{role}");
    }
    assert!(alive(&app, &robot).await);
}

/// #430: a higher role wakes tokens, so a session has to confirm itself first, as for a new token; an API
/// token passes with its scope, as everywhere where configuration is kept as code.
#[tokio::test]
async fn the_role_of_a_service_account_needs_a_step_up_from_a_session() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let gitops = app.service_token("gitops", Role::Admin, &["admin:users:write"]);
    let path = "/api/v1/admin/service-accounts/robot";
    app.clock.advance(6 * 60_000);
    for query in ["", "?dry_run=true"] {
        app.call(
            Method::PUT,
            &format!("{path}{query}"),
            &admin.write_headers(),
            Some(&json!({"role": "admin"})),
        )
        .await
        .assert_problem(403, "step-up-required");
    }
    let made = app
        .call(
            Method::PUT,
            path,
            &[bearer(&gitops)],
            Some(&json!({"role": "user"})),
        )
        .await;
    assert_eq!(made.status.as_u16(), 201, "{}", made.text());
    // Taking away needs none.
    let gone = app
        .call(Method::DELETE, path, &admin.write_headers(), None)
        .await;
    assert_eq!(gone.status.as_u16(), 200, "{}", gone.text());
}

/// Regression of #317, the admin route: a token with `admin:tokens:write` rotated and changed a
/// service account's token that it did not make.
#[tokio::test]
async fn an_admin_token_rotates_only_the_service_tokens_it_made() {
    let app = TestApp::new(Policy::Production);
    let robot = app
        .db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    let deploy = app.token_for(robot.id, "deploy", &["sites:read"], None);
    let ops = app.service_token("ops", Role::Admin, &["admin:tokens:write", "sites:read"]);
    let path = format!("{ADMIN_TOKENS}/robot/tokens/deploy");
    let rotate = app
        .call(
            Method::POST,
            &format!("{path}/rotate"),
            &[bearer(&ops)],
            None,
        )
        .await
        .problem(403, "forbidden");
    assert_eq!(rotate["detail"], FOREIGN);
    let change = app
        .call(
            Method::PUT,
            &path,
            &[bearer(&ops)],
            Some(&json!({"scopes": [], "expires_at": null})),
        )
        .await
        .problem(403, "forbidden");
    assert_eq!(change["detail"], FOREIGN);
    assert!(alive(&app, &deploy).await);
    // A token it makes for the service account it may rotate and change.
    let made_path = format!("{ADMIN_TOKENS}/robot/tokens/made");
    let made = app
        .call(
            Method::PUT,
            &made_path,
            &[bearer(&ops)],
            Some(&json!({"scopes": ["sites:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(made.status.as_u16(), 201, "{}", made.text());
    let made = secret_in(&made);
    let rotated = app
        .call(
            Method::POST,
            &format!("{made_path}/rotate"),
            &[bearer(&ops)],
            None,
        )
        .await;
    assert_eq!(rotated.status.as_u16(), 200, "{}", rotated.text());
    assert!(!alive(&app, &made).await);
    assert!(alive(&app, &secret_in(&rotated)).await);
    let changed = app
        .call(
            Method::PUT,
            &made_path,
            &[bearer(&ops)],
            Some(&json!({"scopes": [], "expires_at": null})),
        )
        .await;
    assert_eq!(changed.json()["result"], "updated", "{}", changed.text());
}

/// #320: an invitation that a token created goes with the token when the token is revoked,
/// while nobody has redeemed it; the invitation a session created stays. The actor that the app
/// writes for the token's request is the one the store looks for.
#[tokio::test]
async fn revoking_a_token_revokes_the_invitations_it_created() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let ops = app.token_for(admin.session.user.id, "ops", &["admin:users:write"], None);
    let invite = |headers: Vec<(String, String)>| {
        let app = &app;
        async move {
            let made = app
                .call(
                    Method::POST,
                    "/api/v1/admin/invitations",
                    &headers,
                    Some(&json!({})),
                )
                .await;
            assert_eq!(made.status.as_u16(), 201, "{}", made.text());
            // The invitation's fields are at the top level of the answer.
            made.json()["id"].as_i64().unwrap()
        }
    };
    let _by_token = invite(vec![bearer(&ops)]).await;
    let by_session = invite(admin.write_headers()).await;
    let revoked = app
        .call(
            Method::DELETE,
            &format!("{TOKENS}/ops"),
            &admin.write_headers(),
            None,
        )
        .await;
    assert_eq!(revoked.status.as_u16(), 200, "{}", revoked.text());
    let pending = app
        .call(
            Method::GET,
            "/api/v1/admin/invitations",
            &admin.read_headers(),
            None,
        )
        .await
        .json();
    let ids: Vec<i64> = pending["invitations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|invitation| invitation["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [by_session]);
    assert!(
        app.audit_actions()
            .contains(&"invitation.revoked".to_owned())
    );
}

/// The request `GET /api/v1/tokens` with `secret` from the client address `from`.
fn request_from(from: [u8; 4], secret: &ApiSecret) -> Request<Body> {
    let (name, value) = bearer(secret);
    let mut request = Request::builder()
        .uri(TOKENS)
        .header(name.as_str(), value.as_str())
        .body(Body::empty())
        .unwrap();
    let _none = request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((from, 40000))));
    request
}

async fn get_from(app: &TestApp, from: [u8; 4], secret: &ApiSecret) -> Reply {
    app.send(request_from(from, secret)).await
}

/// A secret nobody issued.
fn unknown_secret() -> ApiSecret {
    stuffcloud_core::api_token::secret_from([3; 32])
}

/// Sends unknown tokens from `from` until the address has to wait.
async fn flood(app: &TestApp, from: [u8; 4]) {
    for _ in 0..=stuffcloud_app::throttle::TOKEN_GUESS_RULE.free {
        get_from(app, from, &unknown_secret())
            .await
            .assert_problem(401, "unauthenticated");
    }
}

const SHARED: [u8; 4] = [198, 51, 100, 7];

/// #300: guesses of API tokens had no limit. They have one per address, and it holds back the
/// guesses only: a valid token behind the same address (a NAT, a proxy) is never locked out.
#[tokio::test]
async fn an_address_that_guesses_tokens_waits_and_the_valid_tokens_behind_it_do_not() {
    let app = TestApp::frozen(Policy::Production);
    let robot = app.service_token("robot", Role::User, &["tokens:read"]);
    let revoked = app.service_token("gone", Role::User, &["tokens:read"]);
    flood(&app, SHARED).await;
    let refused = get_from(&app, SHARED, &unknown_secret()).await;
    let problem = refused.problem(429, "too-many-requests");
    assert_eq!(
        problem["detail"],
        "too many requests with unknown, revoked or expired API tokens from this address; try again in 1 second"
    );
    assert_eq!(refused.header("retry-after"), Some("1"));
    // The valid tokens of the same address go on, however often.
    for _ in 0..30 {
        assert_eq!(get_from(&app, SHARED, &robot).await.status.as_u16(), 200);
    }
    // One that is revoked now is refused at once, though its hash was read as live before.
    assert_eq!(get_from(&app, SHARED, &revoked).await.status.as_u16(), 200);
    app.sql("DELETE FROM api_tokens WHERE user_id = (SELECT id FROM users WHERE login = 'gone')");
    get_from(&app, SHARED, &revoked)
        .await
        .assert_problem(401, "unauthenticated");
    // Another address is not held back, and neither is a login or a request without a token.
    get_from(&app, [198, 51, 100, 8], &unknown_secret())
        .await
        .assert_problem(401, "unauthenticated");
    assert_eq!(app.state.accounts().throttles().sizes(), [0, 0, 0, 0, 0]);
    // After the wait one more guess is looked up, then the wait is longer.
    app.clock.advance(1000);
    get_from(&app, SHARED, &unknown_secret())
        .await
        .assert_problem(401, "unauthenticated");
    let longer = get_from(&app, SHARED, &unknown_secret()).await;
    longer.assert_problem(429, "too-many-requests");
    assert_eq!(longer.header("retry-after"), Some("2"));
    let metrics = app.get("/metrics").await.text();
    let line = "stuffcloud_auth_rejections_total{reason=\"token_guesses\"} 2";
    assert!(metrics.contains(line), "{metrics}");
}

/// #337: a token that this server makes or rotates works at once, also at an address that has to
/// wait for its guesses.
#[tokio::test]
async fn a_token_made_or_rotated_during_a_flood_works_at_once() {
    let app = TestApp::frozen(Policy::Production);
    let alice = app.login("alice", Role::User);
    flood(&app, SHARED).await;
    get_from(&app, SHARED, &unknown_secret())
        .await
        .assert_problem(429, "too-many-requests");
    let made = app
        .call(
            Method::PUT,
            "/api/v1/tokens/ci",
            &alice.write_headers(),
            Some(&json!({"scopes": ["tokens:read"], "expires_at": null})),
        )
        .await;
    assert_eq!(made.status.as_u16(), 201, "{}", made.text());
    let first = secret_in(&made);
    assert_eq!(get_from(&app, SHARED, &first).await.status.as_u16(), 200);
    let rotated = app
        .call(
            Method::POST,
            "/api/v1/tokens/ci/rotate",
            &alice.write_headers(),
            None,
        )
        .await;
    assert_eq!(rotated.status.as_u16(), 200, "{}", rotated.text());
    let second = secret_in(&rotated);
    assert_eq!(get_from(&app, SHARED, &second).await.status.as_u16(), 200);
    get_from(&app, SHARED, &first)
        .await
        .assert_problem(429, "too-many-requests");
}

/// The hashes of the live tokens are read at most once a second, so a flood costs no lookup
/// each; a token that another process made meanwhile (the host's command line) waits for the next
/// read at such an address, and nowhere else.
#[tokio::test]
async fn a_token_made_elsewhere_during_a_flood_is_known_after_a_second() {
    let app = TestApp::frozen(Policy::Production);
    flood(&app, SHARED).await;
    get_from(&app, SHARED, &unknown_secret())
        .await
        .assert_problem(429, "too-many-requests");
    let fresh = app.service_token("robot", Role::User, &["tokens:read"]);
    let elsewhere = get_from(&app, [198, 51, 100, 8], &fresh).await;
    assert_eq!(elsewhere.status.as_u16(), 200);
    let age = i64::try_from(stuffcloud_app::tokens::LIVE_TOKENS_MS).unwrap();
    app.clock.advance(age - 1);
    get_from(&app, SHARED, &fresh)
        .await
        .assert_problem(429, "too-many-requests");
    app.clock.advance(1);
    // The wait of the address has passed too, so spend it on a guess first.
    get_from(&app, SHARED, &unknown_secret())
        .await
        .assert_problem(401, "unauthenticated");
    assert_eq!(get_from(&app, SHARED, &fresh).await.status.as_u16(), 200);
}

/// A burst of parallel guesses gets no more lookups than the same guesses one after another.
#[tokio::test]
async fn parallel_guesses_are_bounded_and_parallel_valid_requests_are_not() {
    let app = TestApp::frozen(Policy::Production);
    let robot = app.service_token("robot", Role::User, &["tokens:read"]);
    let valid = || (0..60).map(|_| request_from(SHARED, &robot)).collect();
    assert_eq!(burst(&app, valid()).await, [200; 60]);
    let guesses = (0..60)
        .map(|_| request_from(SHARED, &unknown_secret()))
        .collect();
    let mut expected = vec![401; 21];
    expected.extend([429; 39]);
    assert_eq!(burst(&app, guesses).await, expected);
    assert_eq!(burst(&app, valid()).await, [200; 60]);
}

/// A malformed credential costs no lookup, and a failure of the database is not the client's.
#[tokio::test]
async fn only_a_lookup_that_finds_no_live_token_counts() {
    let app = TestApp::frozen(Policy::Production);
    for _ in 0..30 {
        app.call(
            Method::GET,
            TOKENS,
            &[("authorization".to_owned(), "Bearer x".to_owned())],
            None,
        )
        .await
        .assert_problem(401, "unauthenticated");
    }
    app.sql("ALTER TABLE api_tokens RENAME TO api_tokens_away");
    for _ in 0..30 {
        get_from(&app, SHARED, &unknown_secret())
            .await
            .assert_problem(500, "internal");
    }
    assert_eq!(app.state.accounts().throttles().token_guess_clients(), 0);
}

/// #306: a valid token was answered 500 when its last use could not be written down.
#[tokio::test]
async fn a_failed_write_of_the_last_use_refuses_nobody() {
    let app = TestApp::frozen(Policy::Production);
    let robot = app.service_token("robot", Role::User, &["tokens:read"]);
    app.sql(
        "CREATE TRIGGER injected BEFORE UPDATE OF last_used_at ON api_tokens
         BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
    );
    for _ in 0..3 {
        let reply = get_with(&app, TOKENS, &robot).await;
        assert_eq!(reply.status.as_u16(), 200, "{}", reply.text());
        assert_eq!(
            reply.json()["tokens"][0]["meta"]["last_used_at"],
            Value::Null
        );
    }
    // The line of the log is used up: it was written once, and two were held back.
    assert_eq!(app.state.token_use_log().admit(), None);
}

/// #300: a token with `tokens:write` may revoke any token of its account, also one that can do
/// more than itself: that takes access away and gives none (ADR 0023 addendum). It can neither
/// change nor rotate it.
#[tokio::test]
async fn a_token_revokes_a_broader_sibling_but_never_changes_it() {
    let app = TestApp::frozen(Policy::Production);
    let robot = app.service_token("robot", Role::User, &["tokens:write"]);
    let owner = user_id(&app, "robot");
    let broad = app.token_for(owner, "broad", &["sites:write", "tokens:write"], None);
    let path = "/api/v1/tokens/broad";
    app.call(
        Method::PUT,
        path,
        &[bearer(&robot)],
        Some(&json!({"scopes": ["tokens:read"], "expires_at": null})),
    )
    .await
    .assert_problem(403, "forbidden");
    app.call(
        Method::POST,
        &format!("{path}/rotate"),
        &[bearer(&robot)],
        None,
    )
    .await
    .assert_problem(403, "forbidden");
    assert!(alive(&app, &broad).await);
    let revoked = app
        .call(Method::DELETE, path, &[bearer(&robot)], None)
        .await;
    assert_eq!(revoked.status.as_u16(), 200, "{}", revoked.text());
    assert!(!alive(&app, &broad).await);
    assert!(alive(&app, &robot).await);
}
