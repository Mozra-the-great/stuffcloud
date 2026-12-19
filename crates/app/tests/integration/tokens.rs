//! API tokens and service accounts end to end (A-08, ADR 0023): the secret once, step-up for
//! sessions, the subset rule, immediate refusal of revoked and expired tokens, the per-token
//! rate limit, service accounts and the `tokens` settings group. The provenance of a token and
//! the cascade of a revocation, a rotation and a narrowing, "revoke all tokens of an account"
//! and the credential in the audit log are at the end (#299). The matrix of every route and
//! caller is in `authz.rs`; the log redaction in `tests/logging.rs`.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::api_token::{ApiSecret, DAY_MS, format_timestamp};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_db::{AuditEntry, User};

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
    assert!(audit_rows(&app, "token.rotated").is_empty());
    assert!(audit_rows(&app, "token.updated").is_empty());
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
