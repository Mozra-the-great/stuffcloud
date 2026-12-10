//! API tokens and service accounts end to end (A-08, ADR 0023): the secret once, step-up for
//! sessions, the subset rule, immediate refusal of revoked and expired tokens, the per-token
//! rate limit, service accounts and the `tokens` settings group. The matrix of every route and
//! caller is in `authz.rs`; the log redaction in `tests/logging.rs`.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::api_token::{ApiSecret, DAY_MS, format_timestamp};
use stuffcloud_core::session::Role;

use crate::common::{Policy, Reply, TestApp, bearer};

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
        .create_user(
            "robot",
            stuffcloud_core::session::UserKind::Service,
            Role::User,
            None,
            1,
        )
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
