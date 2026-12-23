//! Requests whose session or API token ends while they run (#327): authenticated when they arrived,
//! and the credential is gone when they write. The answer is 401 and nothing is written, for every
//! route that needs a session or a permission, dry runs and idempotent writes included. A token
//! that lives on and lost a permission meanwhile gets 403 and writes nothing either (#334).

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::access::Declared;
use stuffcloud_app::auth::Authentication;
use stuffcloud_app::server::declared_routes;
use stuffcloud_core::account::Login;
use stuffcloud_core::policy::Requirement;
use stuffcloud_core::session::Role;
use stuffcloud_core::token::Token;
use stuffcloud_db::{TokenLookup, token_hash};
use tower::ServiceExt;

use crate::accounts::account;
use crate::authz::router_for;
use crate::common::{Browser, EPOCH, Policy, TestApp, bearer, csrf_headers};
use crate::second_factor::{PASSPHRASE, STEP_MS, challenge_of, enrol, now_digits};

const SESSION_ENDED: &str = "the session has ended";
const TOKEN_ENDED: &str =
    "the API token of this request was revoked, rotated or has expired while it ran";

const TOKEN_REDUCED: &str = "the API token of this request lost permissions while it ran";

const ADMIN_SCOPES: [&str; 9] = [
    "sites:write",
    "account:write",
    "tokens:write",
    "admin:zones:write",
    "admin:users:write",
    "admin:settings:write",
    "admin:blocklist:write",
    "admin:tokens:write",
    "moderation:write",
];

/// Every declared route that changes something for an authenticated caller, as a request that would
/// succeed or conflict: the declared path, the method, the path to ask and the body.
fn write_request(route: &Declared) -> (String, Option<Value>) {
    let token = json!({"scopes": ["tokens:read"], "expires_at": null});
    let (path, body) = match (route.path.as_str(), route.method.as_str()) {
        ("/api/v1/account/password", "POST") => (
            None,
            Some(json!({
                "current_password": PASSPHRASE,
                "new_password": "a brand new passphrase",
            })),
        ),
        ("/api/v1/auth/step-up", "POST") => (None, Some(json!({"password": PASSPHRASE}))),
        ("/api/v1/account/totp/confirm", "POST") => (None, Some(json!({"code": "000000"}))),
        (
            "/api/v1/account/recovery-codes"
            | "/api/v1/account/totp"
            | "/api/v1/admin/secrets/rewrap",
            "POST",
        )
        | (
            "/api/v1/account/totp"
            | "/api/v1/auth/session"
            | "/api/v1/auth/sessions"
            | "/api/v1/tokens",
            "DELETE",
        ) => (None, None),
        ("/api/v1/admin/invitations", "POST") => (None, Some(json!({}))),
        ("/api/v1/admin/invitations/{id}", "DELETE") => (Some("/api/v1/admin/invitations/1"), None),
        ("/api/v1/admin/users/{login}/password-reset", "POST") => {
            (Some("/api/v1/admin/users/bob/password-reset"), None)
        }
        ("/api/v1/admin/service-accounts/{login}", "PUT") => (
            Some("/api/v1/admin/service-accounts/robot"),
            Some(json!({"role": "moderator"})),
        ),
        ("/api/v1/admin/service-accounts/{login}", "DELETE") => {
            (Some("/api/v1/admin/service-accounts/robot"), None)
        }
        ("/api/v1/admin/users/{login}/tokens", "DELETE") => {
            (Some("/api/v1/admin/users/robot/tokens"), None)
        }
        ("/api/v1/admin/users/{login}/tokens/{name}", "PUT") => {
            (Some("/api/v1/admin/users/robot/tokens/new"), Some(token))
        }
        ("/api/v1/admin/users/{login}/tokens/{name}", "DELETE") => {
            (Some("/api/v1/admin/users/robot/tokens/test"), None)
        }
        ("/api/v1/admin/users/{login}/tokens/{name}/rotate", "POST") => {
            (Some("/api/v1/admin/users/robot/tokens/test/rotate"), None)
        }
        ("/api/v1/tokens/{name}", "PUT") => (Some("/api/v1/tokens/new"), Some(token)),
        ("/api/v1/tokens/{name}", "DELETE") => (Some("/api/v1/tokens/own"), None),
        ("/api/v1/tokens/{name}/rotate", "POST") => (Some("/api/v1/tokens/own/rotate"), None),
        ("/api/v1/settings/tokens", "PUT") => (None, Some(json!({"admin_max_days": 30}))),
        ("/api/v1/settings/appearance", "PUT") => (None, Some(json!({"season": "off"}))),
        ("/api/v1/settings/reserved-names", "PUT") => (None, Some(json!({"names": ["intranet"]}))),
        ("/api/v1/settings/signup", "PUT") => (None, Some(json!({"mode": "open"}))),
        ("/api/v1/settings/smtp", "PUT") => (
            None,
            Some(json!({
                "host": "smtp.example.com",
                "port": 25,
                "security": "none",
                "username": null,
                "password": null,
                "from": "noreply@example.com",
                "from_name": "stuffcloud",
            })),
        ),
        (path, "DELETE") if path.starts_with("/api/v1/settings/") => (None, None),
        (path, method) => panic!("{method} {path} writes: say here how to ask it"),
    };
    (path.map_or_else(|| route.path.clone(), str::to_owned), body)
}

/// What the routes act on: an admin with a password, a token and a live session, a person, a service
/// account with a token, an invitation and a value of every settings group.
struct Scene {
    app: TestApp,
    admin: Browser,
}

async fn scene() -> Scene {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::Admin, PASSPHRASE).await;
    let _bob = account(&app, "bob", "bob@example.com", Role::User, PASSPHRASE).await;
    let _robot = app.service_token("robot", Role::User, &["sites:read"]);
    let _own = app.token_for(user.id, "own", &["tokens:read"], None);
    let _invited = app
        .db
        .create_invitation(
            &token_hash(&Token::from_bytes([9; 32])),
            None,
            user.id,
            "user:1/session",
            EPOCH + 3_600_000,
            EPOCH,
        )
        .unwrap();
    let admin = app.session_for(user.id);
    for group in declared_routes() {
        if group.method == Method::PUT && group.path.starts_with("/api/v1/settings/") {
            let (path, body) = write_request(&group);
            let reply = app
                .call(Method::PUT, &path, &admin.write_headers(), body.as_ref())
                .await;
            assert_eq!(reply.status.as_u16(), 201, "{path}: {}", reply.text());
        }
    }
    Scene { app, admin }
}

/// The token of `alice` with every scope, as the middleware would hand it over.
fn token_caller(scene: &Scene) -> Authentication {
    let secret = scene
        .app
        .token_for(scene.admin.session.user.id, "acting", &ADMIN_SCOPES, None);
    let hash = stuffcloud_app::tokens::issued(&secret).hash;
    let found = scene.app.db.find_token(&hash, EPOCH).unwrap();
    let TokenLookup::Active(token) = found else {
        panic!("{found:?}");
    };
    Authentication::Token(stuffcloud_app::auth::ApiCaller {
        owner: token.owner,
        scopes: token.scopes,
        token_id: token.id,
        expires_at: token.expires_at,
        token_hash: hash,
    })
}

/// Sends the write of `route` as `caller`, already past the authentication.
async fn send(
    app: &TestApp,
    caller: &Authentication,
    route: &Declared,
    dry_run: bool,
) -> (u16, String) {
    let (path, body) = write_request(route);
    let query = if dry_run { "?dry_run=true" } else { "" };
    let request = Request::builder()
        .method(route.method.clone())
        .uri(format!("{path}{query}"))
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |json| Body::from(json.to_string())))
        .unwrap();
    let reply = router_for(app, caller.clone())
        .oneshot(request)
        .await
        .unwrap();
    let status = reply.status().as_u16();
    let bytes = axum::body::to_bytes(reply.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// The change counter SQLite keeps for other connections' commits.
fn commits(watcher: &rusqlite::Connection) -> i64 {
    watcher
        .query_row("PRAGMA data_version", [], |row| row.get(0))
        .unwrap()
}

/// Whether the route takes `?dry_run`: the routes of resources do, the actions do not.
fn has_dry_run(route: &Declared) -> bool {
    route.path.starts_with("/api/v1/settings/")
        || route.path.contains("/service-accounts/")
        || route.path.contains("/tokens")
        || route.path.contains("/secrets/")
}

fn writes() -> Vec<Declared> {
    declared_routes()
        .into_iter()
        .filter(|route| route.method != Method::GET && route.requirement != Requirement::Public)
        .collect()
}

#[tokio::test]
async fn no_route_writes_for_a_session_that_ended_meanwhile() {
    let routes = writes();
    assert!(routes.len() >= 28, "{}", routes.len());
    for route in &routes {
        let name = format!("{} {}", route.method, route.path);
        let scene = scene().await;
        let caller = Authentication::Session(scene.admin.session.clone());
        assert!(
            scene
                .app
                .db
                .end_session(scene.admin.session.id, EPOCH)
                .unwrap()
        );
        let watcher =
            rusqlite::Connection::open(scene.app.dir.path().join("test.sqlite3")).unwrap();
        let before = commits(&watcher);
        for dry_run in [false, true] {
            if dry_run && !has_dry_run(route) {
                continue;
            }
            let (status, text) = send(&scene.app, &caller, route, dry_run).await;
            assert_eq!(status, 401, "{name}: {text}");
            assert!(text.contains(SESSION_ENDED), "{name}: {text}");
        }
        assert_eq!(commits(&watcher), before, "{name} wrote something");
        // The same request of a session that still exists is not refused.
        let alive = app_session(&scene);
        let (status, text) = send(&scene.app, &alive, route, false).await;
        assert!(status != 401 && status < 500, "{name}: {status} {text}");
    }
}

/// Another session of the admin, as the middleware would hand it over.
fn app_session(scene: &Scene) -> Authentication {
    Authentication::Session(scene.app.session_for(scene.admin.session.user.id).session)
}

/// The first point of #323 is one of these: an invitation made by a token that is being revoked.
#[tokio::test]
async fn no_route_writes_for_a_token_that_was_revoked_meanwhile() {
    let mut checked = 0;
    for route in &writes() {
        // The others are for browser sessions only (403 for every token).
        if !matches!(
            route.requirement,
            Requirement::Permit(_) | Requirement::Issue(_)
        ) {
            continue;
        }
        let name = format!("{} {}", route.method, route.path);
        let scene = scene().await;
        let caller = token_caller(&scene);
        let user_id = scene.admin.session.user.id;
        let revoked = stuffcloud_db::WriteContext {
            now: EPOCH,
            actor: None,
            dry_run: false,
        };
        let _ = scene.app.db.revoke_all_tokens(user_id, &revoked).unwrap();
        // The token `own` is a target of the routes, so it is made again.
        let _own = scene.app.token_for(user_id, "own", &["tokens:read"], None);
        let watcher =
            rusqlite::Connection::open(scene.app.dir.path().join("test.sqlite3")).unwrap();
        let before = commits(&watcher);
        for dry_run in [false, true] {
            if dry_run && !has_dry_run(route) {
                continue;
            }
            let (status, text) = send(&scene.app, &caller, route, dry_run).await;
            assert_eq!(status, 401, "{name}: {text}");
            assert!(text.contains(TOKEN_ENDED), "{name}: {text}");
        }
        assert_eq!(commits(&watcher), before, "{name} wrote something");
        let (status, text) = send(&scene.app, &token_caller(&scene), route, false).await;
        assert!(status != 401 && status < 500, "{name}: {status} {text}");
        checked += 1;
    }
    assert!(checked >= 15, "{checked}");
}

/// #334: the token is still there, and may do less: its scopes were narrowed, or its account
/// was demoted. It is refused even where the write needs only what is left.
#[tokio::test]
async fn no_route_writes_for_a_token_that_lost_a_permission_meanwhile() {
    let mut checked = 0;
    for route in &writes() {
        if !matches!(
            route.requirement,
            Requirement::Permit(_) | Requirement::Issue(_)
        ) {
            continue;
        }
        let name = format!("{} {}", route.method, route.path);
        let scene = scene().await;
        let caller = token_caller(&scene);
        for (change, undo) in [
            (
                "UPDATE api_tokens SET scopes = replace(scopes, 'moderation:write', 'moderation:read') WHERE name = 'acting'",
                "UPDATE api_tokens SET scopes = replace(scopes, 'moderation:read', 'moderation:write') WHERE name = 'acting'",
            ),
            (
                "UPDATE users SET role = 'moderator' WHERE login = 'alice'",
                "UPDATE users SET role = 'admin' WHERE login = 'alice'",
            ),
        ] {
            scene.app.sql(change);
            let watcher =
                rusqlite::Connection::open(scene.app.dir.path().join("test.sqlite3")).unwrap();
            let before = commits(&watcher);
            for dry_run in [false, true] {
                if dry_run && !has_dry_run(route) {
                    continue;
                }
                let (status, text) = send(&scene.app, &caller, route, dry_run).await;
                assert_eq!(status, 403, "{name}: {text}");
                assert!(text.contains(TOKEN_REDUCED), "{name}: {text}");
            }
            assert_eq!(commits(&watcher), before, "{name} wrote something");
            scene.app.sql(undo);
        }
        let (status, text) = send(&scene.app, &caller, route, false).await;
        assert!(status < 500, "{name}: {status} {text}");
        assert!(!text.contains(TOKEN_REDUCED), "{name}: {text}");
        checked += 1;
    }
    assert!(checked >= 15, "{checked}");
}

/// A write that would change nothing is refused like any other.
#[tokio::test]
async fn an_idempotent_write_of_an_ended_session_is_refused() {
    let scene = scene().await;
    let route = writes()
        .into_iter()
        .find(|route| route.path.ends_with("/settings/signup") && route.method == Method::PUT)
        .unwrap();
    let alive = app_session(&scene);
    let (status, text) = send(&scene.app, &alive, &route, false).await;
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("\"unchanged\""), "{text}");
    let caller = Authentication::Session(scene.admin.session.clone());
    assert!(
        scene
            .app
            .db
            .end_session(scene.admin.session.id, EPOCH)
            .unwrap()
    );
    let (status, text) = send(&scene.app, &caller, &route, false).await;
    assert_eq!(status, 401, "{text}");
}

/// `GET /api/v1/auth/session` binds a new CSRF token to the session. When that ended meanwhile, the
/// client is told that it has none, instead of an error.
#[tokio::test]
async fn the_state_of_a_session_that_ended_meanwhile_is_anonymous() {
    let app = TestApp::frozen(Policy::Production);
    let alice = app.login("alice", Role::User);
    let router = router_for(&app, Authentication::Session(alice.session.clone()));
    let ask = || {
        Request::builder()
            .uri("/api/v1/auth/session")
            .header("sec-fetch-site", "same-origin")
            .body(Body::empty())
            .unwrap()
    };
    for authenticated in [true, false] {
        if !authenticated {
            assert!(app.db.end_session(alice.session.id, EPOCH).unwrap());
        }
        let reply = router.clone().oneshot(ask()).await.unwrap();
        assert_eq!(reply.status().as_u16(), 200);
        let bytes = axum::body::to_bytes(reply.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["authenticated"], authenticated, "{body}");
        assert_eq!(body["user"].is_null(), !authenticated, "{body}");
    }
    // Any other failure of that write stays an error.
    let bob = app.login("bob", Role::User);
    let router = router_for(&app, Authentication::Session(bob.session));
    app.sql(
        "CREATE TRIGGER injected BEFORE UPDATE ON sessions BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
    );
    let reply = router.oneshot(ask()).await.unwrap();
    assert_eq!(reply.status().as_u16(), 500);
}

/// Runs `change` on the database between the reads and the write of a request: another connection
/// holds the write lock until the request waits for it.
async fn while_waiting_to_write(
    app: &TestApp,
    request: Request<Body>,
    change: &str,
) -> (u16, String) {
    let blocker = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let router = app.router.clone();
    let running = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
    // The app has one connection. A read that does not come back means that a write of the request
    // holds it and waits for the lock (SQLite gives up after five seconds).
    loop {
        assert!(!running.is_finished(), "the request never wrote");
        let db = Arc::clone(&app.db);
        let read = tokio::task::spawn_blocking(move || db.session_count(1).unwrap());
        if tokio::time::timeout(Duration::from_millis(300), read)
            .await
            .is_err()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    blocker.execute_batch(change).unwrap();
    blocker.execute_batch("COMMIT").unwrap();
    let reply = running.await.unwrap();
    let status = reply.status().as_u16();
    let bytes = axum::body::to_bytes(reply.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

fn json_request(
    method: Method,
    path: &str,
    headers: &[(String, String)],
    body: &Value,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    for (name, value) in headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

/// The whole application, cookies and guard included: the credential passes, and is gone when the
/// write gets its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_credential_that_ends_before_the_write_gets_its_turn_is_refused() {
    let app = TestApp::frozen(Policy::Production);
    let admin = app.login("alice", Role::Admin);
    let secret = app.token_for(
        admin.session.user.id,
        "acting",
        &["admin:settings:write"],
        None,
    );
    let path = "/api/v1/settings/reserved-names";
    let body = json!({"names": ["intranet"]});
    for (headers, change, detail) in [
        (admin.write_headers(), "DELETE FROM sessions", SESSION_ENDED),
        (vec![bearer(&secret)], "DELETE FROM api_tokens", TOKEN_ENDED),
    ] {
        // The first use of a token is written down by the authentication; that is over with here.
        // The credential passes, and nothing is stored under that name yet.
        let read = app.call(Method::GET, path, &headers, None).await;
        assert_eq!(read.status.as_u16(), 404, "{}", read.text());
        let request = json_request(Method::PUT, path, &headers, &body);
        let (status, text) = while_waiting_to_write(&app, request, change).await;
        assert_eq!(status, 401, "{text}");
        assert!(text.contains(detail), "{text}");
        assert_eq!(app.db.get("settings", "reserved-names").unwrap(), None);
    }
}

/// #334, as it was found: a service account asks for the role of admin for itself, and is demoted
/// (or its token narrowed) before the write gets its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_cannot_undo_the_demotion_of_its_account_with_a_request_it_held_open() {
    for change in [
        "UPDATE users SET role = 'user' WHERE login = 'robot'",
        "UPDATE users SET role = 'user' WHERE login = 'robot'; UPDATE api_tokens SET scopes = 'sites:read'",
    ] {
        let app = TestApp::frozen(Policy::Production);
        let secret = app.service_token("robot", Role::Admin, &["admin:users:write"]);
        let headers = vec![bearer(&secret)];
        let path = "/api/v1/admin/service-accounts/robot";
        let read = app.call(Method::GET, path, &headers, None).await;
        assert_eq!(read.status.as_u16(), 200, "{}", read.text());
        let request = json_request(Method::PUT, path, &headers, &json!({"role": "admin"}));
        let (status, text) = while_waiting_to_write(&app, request, change).await;
        assert_eq!(status, 403, "{text}");
        assert!(text.contains(TOKEN_REDUCED), "{text}");
        let robot = app
            .db
            .service_account(&Login::parse("robot").unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(robot.role, Role::User);
        // Sent again, the request is judged by what the token may do now.
        let again = app
            .call(Method::PUT, path, &headers, Some(&json!({"role": "admin"})))
            .await;
        again.assert_problem(403, "forbidden");
        assert!(!again.text().contains(TOKEN_REDUCED), "{}", again.text());
    }
}

/// #327 (settled by #305): a second step whose challenge ends between its look-up and the check of
/// the code is a failed login and in the audit log like one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_step_whose_challenge_vanishes_is_audited_as_a_failed_login() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "alice").await;
    let failed = || {
        app.audit_actions()
            .iter()
            .filter(|action| *action == "login.failed")
            .count()
    };
    assert_eq!(failed(), 0);
    let request = json_request(
        Method::POST,
        "/api/v1/auth/login/second-factor",
        &csrf_headers(),
        &json!({"challenge": challenge, "code": now_digits(&app, &alice.secret)}),
    );
    let sessions = app.db.session_count(alice.user.id).unwrap();
    let (status, text) =
        while_waiting_to_write(&app, request, "DELETE FROM second_factor_challenges").await;
    assert_eq!(status, 401, "{text}");
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), sessions);
    // The row is written after the answer was decided, by a task of its own.
    for _ in 0..200 {
        if failed() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(failed(), 1);
}

/// A rotation keeps the row and the id of a token and changes its secret.
#[tokio::test]
async fn a_token_that_was_rotated_meanwhile_is_refused() {
    let scene = scene().await;
    let caller = token_caller(&scene);
    let route = writes()
        .into_iter()
        .find(|route| route.path == "/api/v1/admin/invitations" && route.method == Method::POST)
        .unwrap();
    scene
        .app
        .sql("UPDATE api_tokens SET token_hash = zeroblob(32) WHERE name = 'acting'");
    let before = scene.app.db.pending_invitations(EPOCH).unwrap().len();
    let (status, text) = send(&scene.app, &caller, &route, false).await;
    assert_eq!(status, 401, "{text}");
    assert!(text.contains(TOKEN_ENDED), "{text}");
    assert_eq!(
        scene.app.db.pending_invitations(EPOCH).unwrap().len(),
        before
    );
}
