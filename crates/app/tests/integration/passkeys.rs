//! Passkeys end to end (A-04, ADR 0031), with a software authenticator that signs real ceremonies:
//!
//! - a registration needs a fresh step-up, belongs to the session that started it, works once and
//!   within five minutes, hands out the recovery codes with the first second factor and rotates
//!   the session;
//! - a login with a passkey names nobody and needs no password; its options are the same for
//!   everybody and every failure is the same 401 (wrong origin, wrong relying party, no user
//!   verification, an unknown or foreign credential, a replay, an expired ceremony, a counter that
//!   went back);
//! - the second step after a password, bound to that account and that password step;
//! - a step-up with a passkey, bound to the session;
//! - the passkeys as resources: `ETag`, dry run, a rename, a removal that never takes the last way
//!   to log in;
//! - all of it while the server cannot open the secret of the authenticator app (#350);
//! - what a password change, "log out everywhere", a role change and a new app address do;
//! - no key, handle, challenge or token in the audit log.

use std::fmt::Write as _;

use axum::body::Body;
use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::sampler::{Admission, FIRST_PAUSE};
use stuffcloud_app::secrets::Vault;
use stuffcloud_core::session::Role;
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::Secret;
use stuffcloud_db::User;

use crate::accounts::{account, browser_of, cookie, login, login_from, request_from};
use crate::authenticator::{Authenticator, BS, Key, UP, UV, b64};
use crate::common::{
    APP_ORIGIN, Browser, KEYS, Policy, Reply, TestApp, bearer, csrf_headers, vault,
};
use crate::ended::{json_request, while_waiting_to_write};
use crate::second_factor::{
    PASSPHRASE, STEP_MS, challenge_of, enrol, failed_attempts, now_digits, second,
};

const PASSKEYS: &str = "/api/v1/account/passkeys";
const NEW: &str = "/api/v1/account/passkeys/options";
const LOGIN: &str = "/api/v1/auth/passkey";
const LOGIN_OPTIONS: &str = "/api/v1/auth/passkey/options";
const STEP_UP: &str = "/api/v1/auth/step-up/passkey";
const STEP_UP_OPTIONS: &str = "/api/v1/auth/step-up/passkey/options";
const STATE: &str = "/api/v1/account/second-factor";
const TOTP: &str = "/api/v1/account/totp";
const RECOVERY: &str = "/api/v1/account/recovery-codes";

const REFUSED: &str = "the passkey was not accepted or the sign-in has expired; try again";
const FIVE_MINUTES: i64 = 300_000;

/// A way to break a ceremony, with its name.
type Bend = (&'static str, fn(&mut Authenticator));

async fn post(
    app: &TestApp,
    path: &str,
    headers: &[(String, String)],
    body: Option<&Value>,
) -> Reply {
    app.call(Method::POST, path, headers, body).await
}

fn ok(reply: &Reply, status: u16) -> Value {
    assert_eq!(reply.status.as_u16(), status, "{}", reply.text());
    reply.json()
}

/// The browser that a reply which rotated its session leaves behind.
fn rotated(old: &Browser, reply: &Reply) -> Browser {
    let token = cookie(reply, "__Host-stuffcloud-session").unwrap();
    let csrf = cookie(reply, "__Host-stuffcloud-csrf").unwrap();
    assert_eq!(reply.json()["csrf_token"], csrf);
    assert_ne!(token, old.token.to_hex());
    assert_ne!(csrf, old.csrf.to_hex());
    Browser {
        session: old.session.clone(),
        token: Token::parse(token.as_bytes()).unwrap(),
        csrf: Token::parse(csrf.as_bytes()).unwrap(),
    }
}

/// An account with a password and a fresh session.
async fn person(app: &TestApp, name: &str) -> (User, Browser) {
    let user = account(
        app,
        name,
        &format!("{name}@example.com"),
        Role::User,
        PASSPHRASE,
    )
    .await;
    let browser = app.session_for(user.id);
    (user, browser)
}

/// Registers `authenticator` from `browser`; the answer and the browser it leaves behind.
pub(crate) async fn register(
    app: &TestApp,
    browser: &Browser,
    authenticator: &mut Authenticator,
    name: &str,
) -> (Value, Browser) {
    let options = ok(&post(app, NEW, &browser.write_headers(), None).await, 200);
    let credential = authenticator.create(&options["public_key"]);
    let reply = post(
        app,
        PASSKEYS,
        &browser.write_headers(),
        Some(&json!({"ceremony": options["ceremony"], "name": name, "credential": credential})),
    )
    .await;
    let body = ok(&reply, 201);
    let after = rotated(browser, &reply);
    (body, after)
}

/// An account with a password and one synced passkey.
struct Holder {
    user: User,
    browser: Browser,
    key: Authenticator,
    id: String,
    codes: Vec<String>,
}

async fn holder(app: &TestApp, name: &str) -> Holder {
    let (user, browser) = person(app, name).await;
    let mut key = Authenticator::synced(APP_ORIGIN);
    let (body, browser) = register(app, &browser, &mut key, "Phone").await;
    Holder {
        user,
        browser,
        key,
        id: body["passkey"]["meta"]["id"].as_str().unwrap().to_owned(),
        codes: body["recovery_codes"]["codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|code| code.as_str().unwrap().to_owned())
            .collect(),
    }
}

/// The options of a login, with the challenge of a password step or without.
async fn login_options(app: &TestApp, challenge: Option<&str>) -> Value {
    let body = challenge.map_or_else(|| json!({}), |challenge| json!({"challenge": challenge}));
    ok(
        &post(app, LOGIN_OPTIONS, &csrf_headers(), Some(&body)).await,
        200,
    )
}

/// The signed answer to options.
fn answer(options: &Value, key: &mut Authenticator) -> Value {
    json!({"ceremony": options["ceremony"], "credential": key.get(&options["public_key"])})
}

/// A login with a passkey alone.
pub(crate) async fn log_in(app: &TestApp, key: &mut Authenticator) -> Reply {
    let options = login_options(app, None).await;
    post(app, LOGIN, &csrf_headers(), Some(&answer(&options, key))).await
}

fn assert_refused(reply: &Reply, case: &str) {
    let problem = reply.problem(401, "invalid-credentials");
    assert_eq!(problem["detail"], REFUSED, "{case}");
    assert!(reply.set_cookies().is_empty(), "{case}");
}

fn assert_refused_in_session(reply: &Reply, case: &str) {
    let problem = reply.problem(422, "validation-failed");
    assert_eq!(problem["errors"][0]["pointer"], "/credential", "{case}");
    assert_eq!(
        problem["errors"][0]["detail"],
        "the passkey was not accepted or the ceremony has expired; start again with new options",
        "{case}"
    );
}

fn audited(app: &TestApp, action: &str) -> usize {
    app.audit_actions()
        .iter()
        .filter(|found| found.as_str() == action)
        .count()
}

/// Waits for audit rows that a task of its own writes after the answer.
async fn wait_for_audit(app: &TestApp, action: &str, count: usize) {
    for _ in 0..200 {
        if audited(app, action) >= count {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(audited(app, action), count, "{action}");
}

/// The refusals in the audit log: whose, what about and which.
fn denied(app: &TestApp) -> Vec<(i64, String, String)> {
    app.db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "access.denied")
        .map(|entry| {
            assert_eq!(entry.category, "security");
            let actor = entry.actor.unwrap();
            let user_id = actor.strip_prefix("user:").unwrap().parse().unwrap();
            (user_id, entry.kind, entry.key)
        })
        .collect()
}

/// Audit action of a wrong passkey after the right password.
const SECOND_PASSKEY_FAILED: &str = "login.second_factor_passkey_failed";

fn denial(user: &User, kind: &str, key: &str) -> (i64, String, String) {
    (user.id, kind.to_owned(), key.to_owned())
}

async fn rejections(app: &TestApp, reason: &str) -> u32 {
    let metrics = app.get("/metrics").await.text();
    let label = format!("stuffcloud_auth_rejections_total{{reason=\"{reason}\"}} ");
    metrics
        .lines()
        .find_map(|line| line.strip_prefix(&label))
        .map_or(0, |count| count.parse().unwrap())
}

async fn passkeys_of(app: &TestApp, browser: &Browser) -> Vec<Value> {
    let list = app
        .call(Method::GET, PASSKEYS, &browser.read_headers(), None)
        .await;
    ok(&list, 200)["passkeys"].as_array().unwrap().clone()
}

async fn state_of(app: &TestApp, browser: &Browser) -> Value {
    let state = app
        .call(Method::GET, STATE, &browser.read_headers(), None)
        .await;
    ok(&state, 200)
}

#[tokio::test]
async fn the_options_of_a_registration() {
    let app = TestApp::frozen(Policy::Production);
    let (_user, browser) = person(&app, "alice").await;
    let reply = post(&app, NEW, &browser.write_headers(), None).await;
    let options = ok(&reply, 200);
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    assert_eq!(options["expires_at"], "2025-11-19T00:05:00Z");
    assert_eq!(options["ceremony"].as_str().unwrap().len(), 64);
    let key = &options["public_key"];
    let challenge = key["challenge"].as_str().unwrap();
    let handle = key["user"]["id"].as_str().unwrap();
    // 32 and 64 random bytes in base64url.
    assert_eq!((challenge.len(), handle.len()), (43, 86));
    assert_eq!(
        *key,
        json!({
            "rp": {"id": "app.example.com", "name": "app.example.com"},
            "user": {"id": handle, "name": "alice", "displayName": "alice"},
            "challenge": challenge,
            "pubKeyCredParams": [
                {"type": "public-key", "alg": -7},
                {"type": "public-key", "alg": -257},
            ],
            "timeout": FIVE_MINUTES,
            "excludeCredentials": [],
            "authenticatorSelection": {
                "residentKey": "required",
                "requireResidentKey": true,
                "userVerification": "required",
            },
            "attestation": "none",
        })
    );
    // Every ceremony has a challenge, a token and, before the first passkey, a handle of its own.
    let again = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
    assert_ne!(again["ceremony"], options["ceremony"]);
    assert_ne!(again["public_key"]["challenge"], key["challenge"]);
    assert_ne!(again["public_key"]["user"]["id"], key["user"]["id"]);
}

#[tokio::test]
async fn the_first_passkey_brings_recovery_codes_and_ends_the_other_sessions() {
    let app = TestApp::frozen(Policy::Production);
    let (user, browser) = person(&app, "alice").await;
    let _other = app.session_for(user.id);
    let mut phone = Authenticator::synced(APP_ORIGIN);
    let (body, after) = register(&app, &browser, &mut phone, "Phone").await;
    let id = body["passkey"]["meta"]["id"].as_str().unwrap().to_owned();
    let etag = body["passkey"]["meta"]["etag"].as_str().unwrap().to_owned();
    assert_eq!(
        body["passkey"],
        json!({
            "name": "Phone",
            "meta": {
                "id": id,
                "etag": etag,
                "created_at": "2025-11-19T00:00:00Z",
                "updated_at": "2025-11-19T00:00:00Z",
                "synced": true,
                "rp_id": "app.example.com",
                "usable": true,
            },
        })
    );
    assert_eq!(
        body["recovery_codes"]["codes"].as_array().unwrap().len(),
        10
    );
    assert_eq!(
        body["recovery_codes"]["generated_at"],
        "2025-11-19T00:00:00Z"
    );
    assert_eq!(app.db.session_count(user.id).unwrap(), 1);
    // The old tokens are dead.
    app.call(Method::GET, STATE, &browser.read_headers(), None)
        .await
        .assert_problem(401, "unauthenticated");
    let state = state_of(&app, &after).await;
    assert_eq!(state["passkeys"], 1);
    assert_eq!(state["totp"], "off");
    assert_eq!(state["recovery_codes_remaining"], 10);
    // A second one: the same handle, the first is excluded, no new codes.
    let options = ok(&post(&app, NEW, &after.write_headers(), None).await, 200);
    assert_eq!(options["public_key"]["user"]["id"], b64(&phone.user_handle));
    assert_eq!(
        options["public_key"]["excludeCredentials"],
        json!([{
            "type": "public-key",
            "id": b64(&phone.credential_id),
            "transports": ["hybrid", "internal"],
        }])
    );
    let mut stick = Authenticator::security_key(APP_ORIGIN);
    let (body, after) = register(&app, &after, &mut stick, "Key").await;
    assert!(body.get("recovery_codes").is_none(), "{body}");
    assert_eq!(body["passkey"]["meta"]["synced"], false);
    let names: Vec<Value> = passkeys_of(&app, &after)
        .await
        .into_iter()
        .map(|passkey| passkey["name"].clone())
        .collect();
    assert_eq!(names, ["Phone", "Key"]);
    // One is read with its entity tag.
    let one = app
        .call(
            Method::GET,
            &format!("{PASSKEYS}/{id}"),
            &after.read_headers(),
            None,
        )
        .await;
    assert_eq!(ok(&one, 200)["name"], "Phone");
    assert_eq!(one.header("etag"), Some(etag.as_str()));
    assert_eq!(audited(&app, "passkey.added"), 2);
}

#[tokio::test]
async fn a_registration_needs_a_fresh_step_up() {
    let app = TestApp::frozen(Policy::Production);
    let (_user, browser) = person(&app, "alice").await;
    app.clock.advance(FIVE_MINUTES);
    let stale = post(&app, NEW, &browser.write_headers(), None).await;
    let problem = stale.problem(403, "step-up-required");
    assert_eq!(
        problem["detail"],
        "this needs a recent confirmation of your password or a passkey: POST /api/v1/auth/step-up or /api/v1/auth/step-up/passkey first (account:write (step-up))"
    );
    assert_eq!(app.state.passkeys().ceremonies().sizes(), [0, 0]);
}

/// Sends the end of a registration.
async fn finish(app: &TestApp, browser: &Browser, options: &Value, credential: &Value) -> Reply {
    post(
        app,
        PASSKEYS,
        &browser.write_headers(),
        Some(&json!({
            "ceremony": options["ceremony"],
            "name": "Phone",
            "credential": credential,
        })),
    )
    .await
}

#[tokio::test]
async fn a_registration_belongs_to_its_session_and_works_once() {
    let app = TestApp::frozen(Policy::Production);
    let (user, browser) = person(&app, "alice").await;
    let (bob, stranger) = person(&app, "bob").await;
    let second = app.session_for(user.id);
    let mut key = Authenticator::synced(APP_ORIGIN);
    // Another account, and another session of the same account; the ceremony is over after each.
    for other in [&stranger, &second] {
        let options = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
        let credential = key.create(&options["public_key"]);
        assert_refused_in_session(
            &finish(&app, other, &options, &credential).await,
            "other session",
        );
        assert_refused_in_session(
            &finish(&app, &browser, &options, &credential).await,
            "used up",
        );
    }
    assert_eq!(rejections(&app, "passkey_failed").await, 4);
    // #375: a row for each account that tried, once a minute.
    let failed = |user| denial(user, "passkey", "add:passkey_failed");
    assert_eq!(denied(&app), [failed(&bob), failed(&user)]);
    // Too late, and just in time.
    let options = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
    let credential = key.create(&options["public_key"]);
    app.clock.advance(FIVE_MINUTES);
    assert_refused_in_session(
        &finish(&app, &browser, &options, &credential).await,
        "expired",
    );
    let browser = app.session_for(user.id);
    let options = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
    let credential = key.create(&options["public_key"]);
    app.clock.advance(FIVE_MINUTES - 1);
    let added = finish(&app, &browser, &options, &credential).await;
    let _body = ok(&added, 201);
    let browser = rotated(&browser, &added);
    // The same credential again, in a new ceremony.
    let fresh = app.session_for(user.id);
    let options = ok(&post(&app, NEW, &fresh.write_headers(), None).await, 200);
    let credential = key.create(&options["public_key"]);
    let twice = finish(&app, &fresh, &options, &credential).await;
    assert_eq!(
        twice.problem(409, "conflict")["detail"],
        "this passkey is registered already"
    );
    assert_eq!(rejections(&app, "passkey_exists").await, 1);
    assert_eq!(
        denied(&app).last().unwrap(),
        &denial(&user, "passkey", "add:passkey_exists")
    );
    assert_eq!(passkeys_of(&app, &browser).await.len(), 1);
    // The name has rules, and no ceremony is no registration.
    let nameless = post(
        &app,
        PASSKEYS,
        &fresh.write_headers(),
        Some(&json!({"ceremony": options["ceremony"], "name": "", "credential": credential})),
    )
    .await;
    assert_eq!(
        nameless.problem(422, "validation-failed")["errors"][0]["pointer"],
        "/name"
    );
}

#[tokio::test]
async fn a_registration_that_breaks_a_rule_is_refused() {
    let app = TestApp::frozen(Policy::Production);
    let (_user, browser) = person(&app, "alice").await;
    let bends: [Bend; 5] = [
        ("origin", |key| {
            key.origin = "https://site.example.com".to_owned();
        }),
        ("relying party", |key| {
            key.rp_id = Some("example.com".to_owned());
        }),
        ("no user verification", |key| key.flags = UP),
        ("nobody touched it", |key| key.flags = UV),
        ("in a frame", |key| key.cross_origin = true),
    ];
    for (case, bend) in bends {
        let mut key = Authenticator::security_key(APP_ORIGIN);
        bend(&mut key);
        let options = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
        let credential = key.create(&options["public_key"]);
        assert_refused_in_session(&finish(&app, &browser, &options, &credential).await, case);
    }
    assert!(
        passkeys_of(&app, &browser).await.is_empty(),
        "no passkey is stored"
    );
    assert_eq!(audited(&app, "passkey.added"), 0);
}

#[tokio::test]
async fn an_account_has_at_most_twenty() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    let options = ok(
        &post(&app, NEW, &alice.browser.write_headers(), None).await,
        200,
    );
    let copies = |from: usize, to: usize| {
        for index in from..to {
            app.sql(&format!(
                "INSERT INTO passkeys (user_id, public_id, credential_id, public_key, user_handle,
                     rp_id, name, sign_count, backup_eligible, backed_up, transports, created_at,
                     updated_at)
                 SELECT user_id, printf('%032x', {index}), randomblob(16), public_key, user_handle,
                     rp_id, name, 0, 1, 1, '', 0, 0 FROM passkeys WHERE public_id = '{}'",
                alice.id
            ));
        }
    };
    copies(1, 19);
    let _nineteen = ok(
        &post(&app, NEW, &alice.browser.write_headers(), None).await,
        200,
    );
    copies(19, 20);
    let detail = "an account has at most 20 passkeys; remove one first";
    let full = post(&app, NEW, &alice.browser.write_headers(), None).await;
    assert_eq!(full.problem(409, "limit-reached")["detail"], detail);
    // One that was started before gets the same answer.
    let credential = Authenticator::synced(APP_ORIGIN).create(&options["public_key"]);
    let late = finish(&app, &alice.browser, &options, &credential).await;
    assert_eq!(late.problem(409, "limit-reached")["detail"], detail);
    // No sign of somebody else.
    assert_eq!(denied(&app), []);
}

#[tokio::test]
async fn a_passkey_logs_in_without_a_name_or_a_password() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    let mut stick = Authenticator::security_key(APP_ORIGIN);
    let (_body, _browser) = register(&app, &alice.browser, &mut stick, "Key").await;
    app.clock.advance(1000);
    for key in [&mut alice.key, &mut stick] {
        for _ in 0..2 {
            let reply = log_in(&app, key).await;
            let session = ok(&reply, 200);
            assert_eq!(session["authenticated"], true);
            assert_eq!(session["user"]["login"], "alice");
            assert!(session.get("recovery_codes_remaining").is_none());
            // The session is as fresh as after any login: a step-up route works at once.
            let headers = browser_of(&reply);
            let begun = post(&app, NEW, &headers, None).await;
            let _options = ok(&begun, 200);
        }
    }
    assert_eq!(audited(&app, "passkey.login"), 4);
    assert_eq!(audited(&app, "login.failed"), 0);
    let used = app.session_for(alice.user.id);
    for passkey in passkeys_of(&app, &used).await {
        assert_eq!(passkey["meta"]["last_used_at"], "2025-11-19T00:00:01Z");
    }
    // The previous session of the browser ends, as with a password.
    let options = login_options(&app, None).await;
    let sessions = app.db.session_count(alice.user.id).unwrap();
    let replaced = post(
        &app,
        LOGIN,
        &used.write_headers(),
        Some(&answer(&options, &mut alice.key)),
    )
    .await;
    let _session = ok(&replaced, 200);
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), sessions);
}

#[tokio::test]
async fn the_options_of_a_login_say_nothing_about_accounts() {
    let app = TestApp::frozen(Policy::Production);
    let before = login_options(&app, None).await;
    let _alice = holder(&app, "alice").await;
    let after = login_options(&app, None).await;
    for options in [&before, &after] {
        assert_eq!(
            *options,
            json!({
                "ceremony": options["ceremony"],
                "expires_at": "2025-11-19T00:05:00Z",
                "public_key": {
                    "challenge": options["public_key"]["challenge"],
                    "timeout": FIVE_MINUTES,
                    "rpId": "app.example.com",
                    "allowCredentials": [],
                    "userVerification": "required",
                },
            })
        );
    }
    assert_ne!(before["ceremony"], after["ceremony"]);
    assert_ne!(
        before["public_key"]["challenge"],
        after["public_key"]["challenge"]
    );
    // A name is no member of the request.
    post(
        &app,
        LOGIN_OPTIONS,
        &csrf_headers(),
        Some(&json!({"login": "alice"})),
    )
    .await
    .assert_problem(422, "validation-failed");
}

#[tokio::test]
async fn every_refused_login_is_the_same_answer() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    let sessions = app.db.session_count(alice.user.id).unwrap();
    let bends: [Bend; 9] = [
        ("origin", |key| {
            key.origin = "https://site.example.com".to_owned();
        }),
        ("plain http", |key| {
            key.origin = "http://app.example.com".to_owned();
        }),
        ("relying party", |key| {
            key.rp_id = Some("example.com".to_owned());
        }),
        ("no user verification", |key| key.flags &= !UV),
        ("nobody touched it", |key| key.flags &= !UP),
        ("in a frame", |key| key.cross_origin = true),
        ("another key", |key| key.key = Key::es256()),
        ("no user handle", |key| key.names_user = false),
        ("the handle of somebody else", |key| {
            key.user_handle = vec![7; 64];
        }),
    ];
    for (case, bend) in bends {
        let mut key = alice.key.clone();
        bend(&mut key);
        assert_refused(&log_in(&app, &mut key).await, case);
    }
    // Known passkey, so a failed login of its account; once a minute.
    wait_for_audit(&app, "login.failed", 1).await;
    // A credential nobody has.
    let mut unknown = Authenticator::synced(APP_ORIGIN);
    unknown.user_handle = alice.key.user_handle.clone();
    assert_refused(&log_in(&app, &mut unknown).await, "unknown credential");
    // An id that is no base64url.
    let options = login_options(&app, None).await;
    let mut body = answer(&options, &mut alice.key.clone());
    body["credential"]["id"] = json!("A");
    body["credential"]["rawId"] = json!("A");
    let odd = post(&app, LOGIN, &csrf_headers(), Some(&body)).await;
    assert_refused(&odd, "no base64url");
    // A ceremony nobody started, and one of a registration.
    let mut body = answer(&options, &mut alice.key.clone());
    body["ceremony"] = json!("0".repeat(64));
    assert_refused(
        &post(&app, LOGIN, &csrf_headers(), Some(&body)).await,
        "unknown ceremony",
    );
    let registration = ok(
        &post(&app, NEW, &alice.browser.write_headers(), None).await,
        200,
    );
    let mut body = answer(&options, &mut alice.key.clone());
    body["ceremony"] = registration["ceremony"].clone();
    assert_refused(
        &post(&app, LOGIN, &csrf_headers(), Some(&body)).await,
        "ceremony of a registration",
    );
    assert_eq!(rejections(&app, "passkey_failed").await, 13);
    assert_eq!(rejections(&app, "passkey_counter_regressed").await, 0);
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), sessions);
    assert_eq!(audited(&app, "passkey.login"), 0);
    // The passkey itself still works.
    let _session = ok(&log_in(&app, &mut alice.key.clone()).await, 200);
}

#[tokio::test]
async fn a_ceremony_works_once_and_for_five_minutes() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    // Replayed after a success.
    let options = login_options(&app, None).await;
    let body = answer(&options, &mut alice.key);
    let _session = ok(&post(&app, LOGIN, &csrf_headers(), Some(&body)).await, 200);
    assert_refused(
        &post(&app, LOGIN, &csrf_headers(), Some(&body)).await,
        "replay",
    );
    // Used up by a wrong answer.
    let options = login_options(&app, None).await;
    let mut wrong = alice.key.clone();
    wrong.key = Key::ed25519();
    assert_refused(
        &post(
            &app,
            LOGIN,
            &csrf_headers(),
            Some(&answer(&options, &mut wrong)),
        )
        .await,
        "wrong",
    );
    assert_refused(
        &post(
            &app,
            LOGIN,
            &csrf_headers(),
            Some(&answer(&options, &mut alice.key)),
        )
        .await,
        "right, but too late",
    );
    // The signature of one challenge does not fit another ceremony.
    let first = login_options(&app, None).await;
    let second = login_options(&app, None).await;
    let mut mixed = answer(&first, &mut alice.key);
    mixed["ceremony"] = second["ceremony"].clone();
    assert_refused(
        &post(&app, LOGIN, &csrf_headers(), Some(&mixed)).await,
        "mixed",
    );
    // The boundary of the time.
    for (age, status) in [(FIVE_MINUTES - 1, 200), (FIVE_MINUTES, 401)] {
        let options = login_options(&app, None).await;
        app.clock.advance(age);
        let reply = post(
            &app,
            LOGIN,
            &csrf_headers(),
            Some(&answer(&options, &mut alice.key)),
        )
        .await;
        assert_eq!(reply.status.as_u16(), status, "{age}");
    }
}

#[tokio::test]
async fn a_counter_that_goes_back_is_refused_and_recorded() {
    let app = TestApp::frozen(Policy::Production);
    let (_user, browser) = person(&app, "alice").await;
    let mut stick = Authenticator::security_key(APP_ORIGIN);
    let (_body, _browser) = register(&app, &browser, &mut stick, "Key").await;
    let mut clone = stick.clone();
    let _session = ok(&log_in(&app, &mut stick).await, 200);
    let _session = ok(&log_in(&app, &mut stick).await, 200);
    // The clone is one signature behind: the same counter as the last accepted one.
    clone.counter += 1;
    assert_refused(&log_in(&app, &mut clone).await, "same counter");
    assert_eq!(rejections(&app, "passkey_counter_regressed").await, 1);
    assert_eq!(rejections(&app, "passkey_failed").await, 0);
    let rows: Vec<_> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "passkey.counter_regressed")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, "passkey");
    assert_eq!(rows[0].category, "security");
    assert!(rows[0].actor.is_some());
    // The next signature is ahead again.
    let _session = ok(&log_in(&app, &mut clone).await, 200);
}

/// #414: two passkeys of one account in the same minute have a row each.
#[tokio::test]
async fn every_passkey_whose_counter_goes_back_has_its_row() {
    let app = TestApp::frozen(Policy::Production);
    let (_user, mut browser) = person(&app, "alice").await;
    for name in ["One", "Two"] {
        let mut stick = Authenticator::security_key(APP_ORIGIN);
        browser = register(&app, &browser, &mut stick, name).await.1;
        stick.step = 0;
        for _ in 0..2 {
            assert_refused(&log_in(&app, &mut stick).await, name);
        }
    }
    let keys: Vec<String> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "passkey.counter_regressed")
        .map(|entry| entry.key)
        .collect();
    assert_eq!(keys, ["1", "2"]);
    assert_eq!(rejections(&app, "passkey_counter_regressed").await, 4);
}

/// What happens between the check of the signature and the write.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_login_is_checked_again_when_it_is_written() {
    for (change, reason) in [
        (
            "UPDATE passkeys SET sign_count = 100",
            "passkey_counter_regressed",
        ),
        ("DELETE FROM passkeys", "passkey_failed"),
    ] {
        let app = TestApp::frozen(Policy::Production);
        let (user, browser) = person(&app, "alice").await;
        let mut stick = Authenticator::security_key(APP_ORIGIN);
        let (_body, _browser) = register(&app, &browser, &mut stick, "Key").await;
        let options = login_options(&app, None).await;
        let request = json_request(
            Method::POST,
            LOGIN,
            &csrf_headers(),
            &answer(&options, &mut stick),
        );
        let (status, text) = while_waiting_to_write(&app, request, change).await;
        assert_eq!(status, 401, "{change}: {text}");
        assert!(text.contains(REFUSED), "{text}");
        assert_eq!(rejections(&app, reason).await, 1, "{change}");
        wait_for_audit(&app, "login.failed", 1).await;
        assert_eq!(app.db.session_count(user.id).unwrap(), 1);
    }
}

/// #414: the same after the right password: the row that nothing holds back, once, and a try of the password
/// step. A stranger's wrong password before it does not hide it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_step_is_checked_again_when_it_is_written() {
    for change in [
        "UPDATE passkeys SET sign_count = 100",
        "DELETE FROM passkeys",
    ] {
        let app = TestApp::frozen(Policy::Production);
        let (_user, browser) = person(&app, "alice").await;
        let mut stick = Authenticator::security_key(APP_ORIGIN);
        let (_body, _browser) = register(&app, &browser, &mut stick, "Key").await;
        login(&app, "alice", "wrong")
            .await
            .assert_problem(401, "invalid-credentials");
        wait_for_audit(&app, "login.failed", 1).await;
        let step = password_step(&app, "alice").await;
        let options = login_options(&app, step["challenge"].as_str()).await;
        let request = json_request(
            Method::POST,
            LOGIN,
            &csrf_headers(),
            &answer(&options, &mut stick),
        );
        let (status, text) = while_waiting_to_write(&app, request, change).await;
        assert_eq!(status, 401, "{change}: {text}");
        assert_eq!(audited(&app, SECOND_PASSKEY_FAILED), 1, "{change}");
        assert_eq!(audited(&app, "login.failed"), 1, "{change}");
        // The password step is still open.
        let _options = login_options(&app, step["challenge"].as_str()).await;
    }
}

/// The same for a step-up, and for a session that ends meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_step_up_is_checked_again_when_it_is_written() {
    for (change, status, reason) in [
        (
            "UPDATE passkeys SET sign_count = 100",
            422,
            Some("passkey_counter_regressed"),
        ),
        ("DELETE FROM passkeys", 422, Some("passkey_failed")),
        ("DELETE FROM sessions", 401, None),
    ] {
        let app = TestApp::frozen(Policy::Production);
        let (user, browser) = person(&app, "alice").await;
        let mut stick = Authenticator::security_key(APP_ORIGIN);
        let (_body, browser) = register(&app, &browser, &mut stick, "Key").await;
        let options = ok(
            &post(&app, STEP_UP_OPTIONS, &browser.write_headers(), None).await,
            200,
        );
        let request = json_request(
            Method::POST,
            STEP_UP,
            &browser.write_headers(),
            &answer(&options, &mut stick),
        );
        let (answered, text) = while_waiting_to_write(&app, request, change).await;
        assert_eq!(answered, status, "{change}: {text}");
        let row = denial(&user, "session", "step_up:passkey_failed");
        let row = (reason == Some("passkey_failed")).then_some(row);
        assert_eq!(denied(&app), Vec::from_iter(row), "{change}");
        if let Some(reason) = reason {
            assert_eq!(rejections(&app, reason).await, 1, "{change}");
        } else {
            assert_eq!(rejections(&app, "passkey_failed").await, 0);
        }
    }
}

/// The password step of an account: the document of the challenge.
async fn password_step(app: &TestApp, name: &str) -> Value {
    ok(&login(app, name, PASSPHRASE).await, 202)
}

#[tokio::test]
async fn a_passkey_is_the_second_step_after_the_password() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    let mut bob = holder(&app, "bob").await;
    // The password alone does not log in any more.
    let step = password_step(&app, "alice").await;
    assert_eq!(step["methods"], json!(["passkey", "recovery_code"]));
    let challenge = step["challenge"].as_str().unwrap();
    let options = login_options(&app, Some(challenge)).await;
    assert_eq!(
        options["public_key"]["allowCredentials"],
        json!([{
            "type": "public-key",
            "id": b64(&alice.key.credential_id),
            "transports": ["hybrid", "internal"],
        }])
    );
    // The passkey of somebody else does not complete it, although it would log its owner in.
    let foreign = post(
        &app,
        LOGIN,
        &csrf_headers(),
        Some(&answer(&options, &mut bob.key)),
    )
    .await;
    assert_refused(&foreign, "foreign passkey");
    // #375: somebody has the password of the account, so the row is hers; nothing was shown about the
    // owner of the passkey.
    assert_eq!(audited(&app, "login.failed"), 0);
    let rows = app.db.audit_log().unwrap();
    let keys: Vec<&str> = rows
        .iter()
        .filter(|entry| entry.action == SECOND_PASSKEY_FAILED)
        .map(|entry| entry.key.as_str())
        .collect();
    assert_eq!(keys, [alice.user.id.to_string()]);
    // A security key that does not name the user handle may answer here.
    let options = login_options(&app, Some(challenge)).await;
    alice.key.names_user = false;
    let reply = post(
        &app,
        LOGIN,
        &csrf_headers(),
        Some(&answer(&options, &mut alice.key)),
    )
    .await;
    assert_eq!(ok(&reply, 200)["user"]["login"], "alice");
    // The password step is used up.
    let over = post(
        &app,
        LOGIN_OPTIONS,
        &csrf_headers(),
        Some(&json!({"challenge": challenge})),
    )
    .await;
    assert_refused(&over, "used challenge");
    assert_eq!(rejections(&app, "passkey_failed").await, 2);
    // A challenge that is no token.
    post(
        &app,
        LOGIN_OPTIONS,
        &csrf_headers(),
        Some(&json!({"challenge": "x"})),
    )
    .await
    .assert_problem(422, "validation-failed");
}

/// #414: "right password, wrong passkey" has a row of its own that nothing holds back, so a stranger who
/// mistypes the password cannot hide it.
#[tokio::test]
async fn a_wrong_passkey_after_the_right_password_is_always_recorded() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    login(&app, "alice", "wrong")
        .await
        .assert_problem(401, "invalid-credentials");
    wait_for_audit(&app, "login.failed", 1).await;
    let step = password_step(&app, "alice").await;
    let challenge = step["challenge"].as_str();
    let mut refused = alice.key.clone();
    refused.key = Key::es256();
    let mut unknown = Authenticator::synced(APP_ORIGIN);
    unknown.user_handle = alice.key.user_handle.clone();
    for key in [&mut refused, &mut unknown] {
        let options = login_options(&app, challenge).await;
        let body = answer(&options, key);
        assert_refused(
            &post(&app, LOGIN, &csrf_headers(), Some(&body)).await,
            "second step",
        );
    }
    wait_for_audit(&app, SECOND_PASSKEY_FAILED, 2).await;
    for entry in app.db.audit_log().unwrap() {
        if entry.action == SECOND_PASSKEY_FAILED {
            assert_eq!(entry.actor, Some(format!("user:{}", alice.user.id)));
            assert_eq!(
                (entry.kind.as_str(), entry.key),
                ("user", alice.user.id.to_string())
            );
            assert_eq!(entry.category, "security");
        }
    }
    assert_eq!(audited(&app, "login.failed"), 1);
    // The fifth ends the password step, so nobody writes rows without end. An answer that was started
    // before finds nothing to count against, and the right passkey needs a new password step too.
    let mut started = Vec::new();
    for _ in 0..5 {
        started.push(login_options(&app, challenge).await);
    }
    let right = started.pop().unwrap();
    for options in &started {
        let body = answer(options, &mut refused);
        assert_refused(
            &post(&app, LOGIN, &csrf_headers(), Some(&body)).await,
            "again",
        );
    }
    assert_eq!(audited(&app, SECOND_PASSKEY_FAILED), 5);
    let body = answer(&right, &mut alice.key.clone());
    assert_refused(
        &post(&app, LOGIN, &csrf_headers(), Some(&body)).await,
        "the password step is over",
    );
    assert_eq!(audited(&app, SECOND_PASSKEY_FAILED), 5);
    // The owner starts again.
    let step = password_step(&app, "alice").await;
    let options = login_options(&app, step["challenge"].as_str()).await;
    let body = answer(&options, &mut alice.key.clone());
    let _session = ok(&post(&app, LOGIN, &csrf_headers(), Some(&body)).await, 200);
}

/// A row that cannot be written is an error of the server, as with a code: nothing counts.
#[tokio::test]
async fn a_second_step_whose_row_cannot_be_written_counts_nothing() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    let step = password_step(&app, "alice").await;
    let options = login_options(&app, step["challenge"].as_str()).await;
    let mut key = alice.key.clone();
    key.key = Key::es256();
    app.sql(
        "CREATE TRIGGER injected BEFORE INSERT ON audit_log
         BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
    );
    let body = answer(&options, &mut key);
    post(&app, LOGIN, &csrf_headers(), Some(&body))
        .await
        .assert_problem(500, "internal");
    app.sql("DROP TRIGGER injected");
    assert_eq!(audited(&app, SECOND_PASSKEY_FAILED), 0);
    let options = login_options(&app, step["challenge"].as_str()).await;
    let body = answer(&options, &mut alice.key.clone());
    let _session = ok(&post(&app, LOGIN, &csrf_headers(), Some(&body)).await, 200);
}

#[tokio::test]
async fn a_second_step_ends_with_its_password_step() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    let step = password_step(&app, "alice").await;
    let options = login_options(&app, step["challenge"].as_str()).await;
    // A password change ends the open password steps.
    app.sql("DELETE FROM second_factor_challenges;");
    let reply = post(
        &app,
        LOGIN,
        &csrf_headers(),
        Some(&answer(&options, &mut alice.key)),
    )
    .await;
    assert_refused(&reply, "the password step is over");
    wait_for_audit(&app, "login.failed", 1).await;
    assert_eq!(rejections(&app, "passkey_failed").await, 1);
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), 1);
}

#[tokio::test]
async fn an_account_with_an_app_and_a_passkey_can_use_either() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let mut key = Authenticator::synced(APP_ORIGIN);
    let (body, browser) = register(&app, &alice.browser, &mut key, "Phone").await;
    // The codes of the first factor stay.
    assert!(body.get("recovery_codes").is_none(), "{body}");
    let step = password_step(&app, "alice").await;
    assert_eq!(step["methods"], json!(["totp", "passkey", "recovery_code"]));
    app.clock.advance(STEP_MS);
    let by_code = post(
        &app,
        "/api/v1/auth/login/second-factor",
        &csrf_headers(),
        Some(&json!({"challenge": step["challenge"], "code": now_digits(&app, &alice.secret)})),
    )
    .await;
    let _session = ok(&by_code, 200);
    // The passkey alone needs neither password nor code.
    let _session = ok(&log_in(&app, &mut key).await, 200);
    // Without the app the passkey still asks for a second step, and the recovery codes stay.
    let off = app
        .call(Method::DELETE, TOTP, &browser.write_headers(), None)
        .await;
    let _body = ok(&off, 200);
    let browser = rotated(&browser, &off);
    let state = state_of(&app, &browser).await;
    assert_eq!(state["totp"], "off");
    assert_eq!(state["recovery_codes_remaining"], 10);
    let step = password_step(&app, "alice").await;
    assert_eq!(step["methods"], json!(["passkey", "recovery_code"]));
}

/// #350: the server cannot open the secret of the authenticator app (its key is gone). No code can
/// be judged, but a passkey needs none: the login, the second step and the step-up work, and none
/// of them counts or changes anything about the app. Nor does the limit of attempts with a code hold
/// them back (#373).
#[tokio::test]
async fn a_passkey_works_while_the_secret_of_the_app_cannot_be_opened() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let mut key = Authenticator::synced(APP_ORIGIN);
    let (_body, mut browser) = register(&app, &alice.browser, &mut key, "Phone").await;
    let mut app = app;
    for keys in [Vault::without_key(), vault(&[("k2", 2)])] {
        app = app.restarted(keys);
        app.clock.advance(FIVE_MINUTES);
        // The scene is right: a code is not judged.
        let step = password_step(&app, "alice").await;
        assert_eq!(step["methods"], json!(["totp", "passkey", "recovery_code"]));
        let challenge = step["challenge"].as_str().unwrap();
        let code = now_digits(&app, &alice.secret);
        let held = async || {
            let refused = second(&app, challenge, &code).await;
            refused.assert_problem(503, "second-factor-unavailable");
            refused.header("retry-after").is_some()
        };
        for _ in 0..6 {
            assert!(!held().await);
        }
        assert!(held().await, "codes wait from here to the end of the round");
        // The same password step ends with the passkey.
        let options = login_options(&app, Some(challenge)).await;
        let body = answer(&options, &mut key);
        let reply = post(&app, LOGIN, &csrf_headers(), Some(&body)).await;
        assert_eq!(ok(&reply, 200)["user"]["login"], "alice");
        // The passkey alone.
        let _session = ok(&log_in(&app, &mut key).await, 200);
        // The step-up of an old session.
        post(&app, NEW, &browser.write_headers(), None)
            .await
            .assert_problem(403, "step-up-required");
        let options = ok(
            &post(&app, STEP_UP_OPTIONS, &browser.write_headers(), None).await,
            200,
        );
        let body = answer(&options, &mut key);
        let reply = post(&app, STEP_UP, &browser.write_headers(), Some(&body)).await;
        let _granted = ok(&reply, 200);
        browser = rotated(&browser, &reply);
        let _options = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
        let step = password_step(&app, "alice").await;
        let refused = second(&app, step["challenge"].as_str().unwrap(), &code).await;
        refused.assert_problem(503, "second-factor-unavailable");
        assert!(refused.header("retry-after").is_some(), "codes still wait");
        assert_eq!(failed_attempts(&app, alice.user.id), 0);
        assert_eq!(rejections(&app, "passkey_failed").await, 0);
    }
    // The key is back: the app is as it was.
    let app = app.restarted(vault(&KEYS));
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "alice").await;
    let done = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    let _session = ok(&done, 200);
}

#[tokio::test]
async fn recovery_codes_work_for_an_account_with_passkeys_only() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    let step = password_step(&app, "alice").await;
    let by_recovery = post(
        &app,
        "/api/v1/auth/login/second-factor",
        &csrf_headers(),
        Some(&json!({"challenge": step["challenge"], "code": alice.codes[0]})),
    )
    .await;
    assert_eq!(ok(&by_recovery, 200)["recovery_codes_remaining"], 9);
    let renewed = post(&app, RECOVERY, &alice.browser.write_headers(), None).await;
    assert_eq!(ok(&renewed, 200)["codes"].as_array().unwrap().len(), 10);
}

#[tokio::test]
async fn a_step_up_with_a_passkey_needs_no_password() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    app.clock.advance(FIVE_MINUTES);
    post(&app, NEW, &alice.browser.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
    let options = ok(
        &post(&app, STEP_UP_OPTIONS, &alice.browser.write_headers(), None).await,
        200,
    );
    assert_eq!(options["expires_at"], "2025-11-19T00:10:00Z");
    assert_eq!(
        options["public_key"]["allowCredentials"][0]["id"],
        b64(&alice.key.credential_id)
    );
    alice.key.names_user = false;
    let body = answer(&options, &mut alice.key);
    let reply = post(&app, STEP_UP, &alice.browser.write_headers(), Some(&body)).await;
    let granted = ok(&reply, 200);
    assert_eq!(granted["expires_at"], "2025-11-19T00:10:00Z");
    assert!(granted.get("recovery_codes_remaining").is_none());
    let browser = rotated(&alice.browser, &reply);
    let _options = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
    assert_eq!(audited(&app, "passkey.step_up"), 1);
    // It worked once.
    let again = post(&app, STEP_UP, &browser.write_headers(), Some(&body)).await;
    assert_refused_in_session(&again, "replay");
}

#[tokio::test]
async fn a_step_up_belongs_to_its_session_and_its_account() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    let mut bob = holder(&app, "bob").await;
    let second = app.session_for(alice.user.id);
    let start = async || {
        ok(
            &post(&app, STEP_UP_OPTIONS, &alice.browser.write_headers(), None).await,
            200,
        )
    };
    // Another session of the account, and the session of somebody else.
    for other in [&second, &bob.browser] {
        let options = start().await;
        let body = answer(&options, &mut alice.key);
        let reply = post(&app, STEP_UP, &other.write_headers(), Some(&body)).await;
        assert_refused_in_session(&reply, "other session");
    }
    // The passkey of somebody else.
    let options = start().await;
    let body = answer(&options, &mut bob.key);
    let reply = post(&app, STEP_UP, &alice.browser.write_headers(), Some(&body)).await;
    assert_refused_in_session(&reply, "foreign passkey");
    // A signature without user verification.
    let options = start().await;
    let mut lazy = alice.key.clone();
    lazy.flags &= !UV;
    let body = answer(&options, &mut lazy);
    let reply = post(&app, STEP_UP, &alice.browser.write_headers(), Some(&body)).await;
    assert_refused_in_session(&reply, "no user verification");
    // The ceremony of a login or of a registration is none of a step-up.
    let options = login_options(&app, None).await;
    let body = answer(&options, &mut alice.key);
    let reply = post(&app, STEP_UP, &alice.browser.write_headers(), Some(&body)).await;
    assert_refused_in_session(&reply, "ceremony of a login");
    let registration = ok(
        &post(&app, NEW, &alice.browser.write_headers(), None).await,
        200,
    );
    let as_request = json!({
        "ceremony": registration["ceremony"],
        "public_key": {
            "challenge": registration["public_key"]["challenge"],
            "rpId": "app.example.com",
        },
    });
    let body = answer(&as_request, &mut alice.key);
    let reply = post(&app, STEP_UP, &alice.browser.write_headers(), Some(&body)).await;
    assert_refused_in_session(&reply, "ceremony of a registration");
    assert_eq!(rejections(&app, "passkey_failed").await, 6);
    // #375: one row for each account, whose session it was; not one for each request.
    let failed = |user| denial(user, "session", "step_up:passkey_failed");
    assert_eq!(denied(&app), [failed(&alice.user), failed(&bob.user)]);
    // A signature that is refused, and a ceremony nobody started, are enough on their own.
    for case in 0..2 {
        app.state
            .denial_audit()
            .failed(&(alice.user.id, None, "step_up:passkey_failed", None));
        let _ended = app.state.denial_audit().succeeded();
        let mut options = start().await;
        let mut lazy = alice.key.clone();
        lazy.flags &= !UV;
        if case == 1 {
            options["ceremony"] = json!("0".repeat(64));
        }
        let body = answer(&options, &mut lazy);
        let reply = post(&app, STEP_UP, &alice.browser.write_headers(), Some(&body)).await;
        assert_refused_in_session(&reply, "alone");
        assert_eq!(denied(&app).len(), 3 + case);
    }
    assert_eq!(audited(&app, "passkey.step_up"), 0);
    // A failed step-up is no failed login.
    assert_eq!(audited(&app, "login.failed"), 0);
    // A person without a passkey is told to use the password.
    let (_carol, browser) = person(&app, "carol").await;
    let none = post(&app, STEP_UP_OPTIONS, &browser.write_headers(), None).await;
    assert_eq!(
        none.problem(409, "conflict")["detail"],
        "the account has no passkey that works at this address; confirm the password with POST /api/v1/auth/step-up"
    );
}

#[tokio::test]
async fn a_counter_that_goes_back_is_refused_in_a_step_up_too() {
    let app = TestApp::frozen(Policy::Production);
    let (_user, browser) = person(&app, "alice").await;
    let mut stick = Authenticator::security_key(APP_ORIGIN);
    let (_body, browser) = register(&app, &browser, &mut stick, "Key").await;
    stick.step = 0;
    let options = ok(
        &post(&app, STEP_UP_OPTIONS, &browser.write_headers(), None).await,
        200,
    );
    let body = answer(&options, &mut stick);
    let reply = post(&app, STEP_UP, &browser.write_headers(), Some(&body)).await;
    assert_refused_in_session(&reply, "counter");
    assert_eq!(rejections(&app, "passkey_counter_regressed").await, 1);
    assert_eq!(audited(&app, "passkey.counter_regressed"), 1);
    // It has that row and no second one. Again within the minute, it is only counted (#375).
    assert_eq!(denied(&app), []);
    let options = ok(
        &post(&app, STEP_UP_OPTIONS, &browser.write_headers(), None).await,
        200,
    );
    let body = answer(&options, &mut stick);
    let reply = post(&app, STEP_UP, &browser.write_headers(), Some(&body)).await;
    assert_refused_in_session(&reply, "counter again");
    assert_eq!(rejections(&app, "passkey_counter_regressed").await, 2);
    assert_eq!(audited(&app, "passkey.counter_regressed"), 1);
}

/// #375: a row about a counter that could not be written was lost without a word.
#[tokio::test]
async fn a_counter_whose_row_cannot_be_written_is_a_gap_and_is_tried_again() {
    let app = TestApp::frozen(Policy::Production);
    let (user, browser) = person(&app, "alice").await;
    let mut stick = Authenticator::security_key(APP_ORIGIN);
    let (_body, _browser) = register(&app, &browser, &mut stick, "Key").await;
    stick.step = 0;
    app.sql(
        "CREATE TRIGGER injected BEFORE INSERT ON audit_log
         BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
    );
    assert_refused(&log_in(&app, &mut stick).await, "counter");
    let key = (user.id, None, "passkey.counter_regressed", Some(1));
    let audit = app.state.denial_audit();
    assert_eq!(audit.ask(key), Admission::Paused);
    assert_eq!(app.state.audit_gap_log().admit(), None, "it had its line");
    assert!(audit.admit_at(key, std::time::Instant::now() + FIRST_PAUSE));
}

#[tokio::test]
async fn wrong_passkeys_are_throttled_by_address_and_never_lock_the_owner_out() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    let attacker = [203, 0, 113, 9];
    let wrong = json!({
        "ceremony": "0".repeat(64),
        "credential": alice.key.get(&json!({"challenge": "AAAA", "rpId": "app.example.com"})),
    });
    let send = async |from: [u8; 4], path: &str, body: &Value| {
        app.send(request_from(Some(from), path, &csrf_headers(), body))
            .await
    };
    for _ in 0..21 {
        assert_refused(&send(attacker, LOGIN, &wrong).await, "attacker");
    }
    let held = send(attacker, LOGIN, &wrong).await;
    held.assert_problem(429, "too-many-requests");
    assert_eq!(held.header("retry-after"), Some("1"));
    // Also with the challenge of a password step; without one the options cost nothing.
    send(
        attacker,
        LOGIN_OPTIONS,
        &json!({"challenge": "0".repeat(64)}),
    )
    .await
    .assert_problem(429, "too-many-requests");
    let _options = ok(&send(attacker, LOGIN_OPTIONS, &json!({})).await, 200);
    // Wrong passwords of strangers pause the password of the account, not its passkey.
    for last in 1..=11 {
        let _wrong = login_from(&app, [198, 51, 100, last], "alice", "wrong").await;
    }
    login_from(&app, [192, 0, 2, 1], "alice", PASSPHRASE)
        .await
        .assert_problem(429, "too-many-requests");
    let options = login_options(&app, None).await;
    let body = answer(&options, &mut alice.key);
    let _session = ok(&send([192, 0, 2, 1], LOGIN, &body).await, 200);
    // The address is known now, so the pause of the password does not hold it back.
    let step = login_from(&app, [192, 0, 2, 1], "alice", PASSPHRASE).await;
    let _challenge = ok(&step, 202);
    let by_mail = login_from(&app, [192, 0, 2, 1], "alice@example.com", PASSPHRASE).await;
    let _challenge = ok(&by_mail, 202);
}

#[tokio::test]
async fn a_right_challenge_costs_the_address_nothing() {
    let app = TestApp::frozen(Policy::Production);
    let _alice = holder(&app, "alice").await;
    let step = password_step(&app, "alice").await;
    let before = app.state.accounts().throttles().sizes();
    let _options = login_options(&app, step["challenge"].as_str()).await;
    assert_eq!(app.state.accounts().throttles().sizes(), before);
    // An unknown one does.
    let unknown = post(
        &app,
        LOGIN_OPTIONS,
        &csrf_headers(),
        Some(&json!({"challenge": "0".repeat(64)})),
    )
    .await;
    assert_refused(&unknown, "unknown challenge");
    assert_ne!(app.state.accounts().throttles().sizes(), before);
}

#[tokio::test]
async fn wrong_step_ups_are_throttled_for_the_sessions_of_the_account() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    let wrong = json!({
        "ceremony": "0".repeat(64),
        "credential": alice.key.clone().get(&json!({"challenge": "AAAA", "rpId": "app.example.com"})),
    });
    for last in 1..=11 {
        let request = request_from(
            Some([198, 51, 100, last]),
            STEP_UP,
            &alice.browser.write_headers(),
            &wrong,
        );
        assert_refused_in_session(&app.send(request).await, "wrong");
    }
    let request = request_from(
        Some([198, 51, 100, 99]),
        STEP_UP,
        &alice.browser.write_headers(),
        &wrong,
    );
    app.send(request)
        .await
        .assert_problem(429, "too-many-requests");
}

#[tokio::test]
async fn an_error_of_the_server_counts_nothing() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    let before = app.state.accounts().throttles().sizes();
    app.sql(
        "CREATE TRIGGER injected BEFORE UPDATE ON passkeys BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
    );
    let failed = log_in(&app, &mut alice.key).await;
    assert_eq!(failed.status.as_u16(), 500, "{}", failed.text());
    assert!(!failed.text().contains("injected"));
    let options = ok(
        &post(&app, STEP_UP_OPTIONS, &alice.browser.write_headers(), None).await,
        200,
    );
    let body = answer(&options, &mut alice.key);
    let failed = post(&app, STEP_UP, &alice.browser.write_headers(), Some(&body)).await;
    assert_eq!(failed.status.as_u16(), 500, "{}", failed.text());
    assert_eq!(app.state.accounts().throttles().sizes(), before);
    app.sql("DROP TRIGGER injected;");
    let _session = ok(&log_in(&app, &mut alice.key).await, 200);
}

/// `method path` of a passkey as `browser`, with an entity tag.
async fn change(
    app: &TestApp,
    method: Method,
    path: &str,
    browser: &Browser,
    if_match: Option<&str>,
    body: Option<&Value>,
) -> Reply {
    let mut headers = browser.write_headers();
    if let Some(tag) = if_match {
        headers.push(("if-match".to_owned(), tag.to_owned()));
    }
    app.call(method, path, &headers, body).await
}

#[tokio::test]
async fn a_rename_follows_the_resource_conventions() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    let path = format!("{PASSKEYS}/{}", alice.id);
    let tag = passkeys_of(&app, &alice.browser).await[0]["meta"]["etag"]
        .as_str()
        .unwrap()
        .to_owned();
    let new_name = json!({"name": "Work phone"});
    let put = async |query: &str, tag: Option<&str>, body: &Value| {
        change(
            &app,
            Method::PUT,
            &format!("{path}{query}"),
            &alice.browser,
            tag,
            Some(body),
        )
        .await
    };
    let dry = ok(&put("?dry_run=true", Some(&tag), &new_name).await, 200);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["result"], "updated");
    assert_eq!(passkeys_of(&app, &alice.browser).await[0]["name"], "Phone");
    let reply = put("", Some(&tag), &new_name).await;
    let written = ok(&reply, 200);
    assert_eq!(written["result"], "updated");
    assert_eq!(written["dry_run"], false);
    assert_eq!(
        written["diff"],
        json!([{"pointer": "/name", "before": "Phone", "after": "Work phone"}])
    );
    assert_eq!(written["resource"]["name"], "Work phone");
    assert!(written.get("csrf_token").is_none());
    assert_eq!(
        reply.header("etag"),
        written["resource"]["meta"]["etag"].as_str()
    );
    assert_ne!(reply.header("etag"), Some(tag.as_str()));
    put("", Some(&tag), &new_name)
        .await
        .assert_problem(412, "precondition-failed");
    // What a client reads it can send back.
    let again = ok(&put("", None, &written["resource"]).await, 200);
    assert_eq!(again["result"], "unchanged");
    let empty = put("", None, &json!({"name": " "})).await;
    assert_eq!(
        empty.problem(422, "validation-failed")["errors"][0]["pointer"],
        "/name"
    );
    // A token may read; a new name takes the browser session (#415).
    let writer = app.token_for(alice.user.id, "writer", &["account:write"], None);
    let reader = app.token_for(alice.user.id, "reader", &["account:read"], None);
    for (secret, status) in [(&writer, 403), (&reader, 403)] {
        let reply = app
            .call(Method::PUT, &path, &[bearer(secret)], Some(&new_name))
            .await;
        assert_eq!(reply.status.as_u16(), status, "{}", reply.text());
        let read = app.call(Method::GET, &path, &[bearer(secret)], None).await;
        assert_eq!(read.status.as_u16(), 200);
    }
    // An older session has to confirm itself first, for a dry run too.
    app.clock.advance(FIVE_MINUTES);
    for query in ["", "?dry_run=true"] {
        put(query, None, &json!({"name": "Swapped"}))
            .await
            .assert_problem(403, "step-up-required");
    }
    assert_eq!(
        passkeys_of(&app, &alice.browser).await[0]["name"],
        "Work phone"
    );
}

/// #415: a passkey of another address keeps the second step on, and no code is left to pass it.
#[tokio::test]
async fn the_last_factor_that_passes_the_second_step_is_not_removed() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    let mut key = Authenticator::security_key(APP_ORIGIN);
    let (_body, browser) = register(&app, &alice.browser, &mut key, "Key").await;
    app.sql("UPDATE passkeys SET rp_id = 'old.example.com' WHERE name = 'Key';");
    app.sql("UPDATE recovery_codes SET used_at = 1;");
    let path = format!("{PASSKEYS}/{}", alice.id);
    for query in ["?dry_run=true", ""] {
        let kept = change(
            &app,
            Method::DELETE,
            &format!("{path}{query}"),
            &browser,
            None,
            None,
        )
        .await;
        assert_eq!(
            kept.problem(409, "last-second-factor")["detail"],
            "nothing else could pass the second step, which a passkey that cannot be used here keeps on: renew the recovery codes or remove that passkey first"
        );
    }
    // The same for the authenticator app, when it is all that is left.
    let secret = Secret::from_bytes(*b"12345678901234567890");
    let now = stuffcloud_app::state::Clock::now_millis(&*app.clock);
    let _begun = app
        .db
        .begin_totp(alice.user.id, &secret, None, now)
        .unwrap();
    let code = now_digits(&app, &secret);
    let _confirmed = app
        .db
        .confirm_totp(
            alice.user.id,
            &stuffcloud_core::totp::Code::parse(&code).unwrap(),
            &[],
            None,
            None,
            now,
        )
        .unwrap();
    app.sql("UPDATE passkeys SET rp_id = 'old.example.com';");
    let browser = app.session_for(alice.user.id);
    app.call(Method::DELETE, TOTP, &browser.write_headers(), None)
        .await
        .assert_problem(409, "last-second-factor");
}

#[tokio::test]
async fn the_passkeys_of_others_do_not_exist() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    let bob = holder(&app, "bob").await;
    for id in [alice.id.as_str(), "0f", &"0".repeat(32)] {
        let path = format!("{PASSKEYS}/{id}");
        let name = json!({"name": "Mine"});
        for (method, body) in [
            (Method::GET, None),
            (Method::PUT, Some(&name)),
            (Method::DELETE, None),
        ] {
            let reply = change(&app, method, &path, &bob.browser, None, body).await;
            assert_eq!(
                reply.problem(404, "not-found")["detail"],
                "the account has no passkey with this id"
            );
        }
    }
    let list = passkeys_of(&app, &bob.browser).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["meta"]["id"], bob.id);
    assert_eq!(passkeys_of(&app, &alice.browser).await.len(), 1);
}

#[tokio::test]
async fn a_removal_needs_a_step_up_and_ends_the_other_sessions() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    let path = format!("{PASSKEYS}/{}", alice.id);
    let other = app.session_for(alice.user.id);
    let delete = async |browser: &Browser, query: &str, tag: Option<&str>| {
        change(
            &app,
            Method::DELETE,
            &format!("{path}{query}"),
            browser,
            tag,
            None,
        )
        .await
    };
    delete(&alice.browser, "", Some("\"other\""))
        .await
        .assert_problem(412, "precondition-failed");
    let dry = delete(&alice.browser, "?dry_run=true", None).await;
    let body = ok(&dry, 200);
    assert_eq!(body["result"], "deleted");
    assert_eq!(body["dry_run"], true);
    assert!(body.get("csrf_token").is_none());
    assert!(dry.set_cookies().is_empty(), "no cookie is set");
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), 2);
    let gone = delete(&alice.browser, "", None).await;
    let body = ok(&gone, 200);
    assert_eq!(body["result"], "deleted");
    assert_eq!(body["dry_run"], false);
    assert_eq!(
        body["diff"],
        json!([{"pointer": "/name", "before": "Phone"}])
    );
    assert!(body.get("resource").is_none());
    let browser = rotated(&alice.browser, &gone);
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), 1);
    app.call(Method::GET, STATE, &other.read_headers(), None)
        .await
        .assert_problem(401, "unauthenticated");
    // The last second factor took the recovery codes along; the password alone logs in again.
    let state = state_of(&app, &browser).await;
    assert_eq!(state["passkeys"], 0);
    assert_eq!(state["recovery_codes_remaining"], 0);
    let _session = ok(&login(&app, "alice", PASSPHRASE).await, 200);
    assert_refused(&log_in(&app, &mut alice.key).await, "removed");
    // A stale session has to step up first.
    let carol = holder(&app, "carol").await;
    app.clock.advance(FIVE_MINUTES);
    change(
        &app,
        Method::DELETE,
        &format!("{PASSKEYS}/{}", carol.id),
        &carol.browser,
        None,
        None,
    )
    .await
    .assert_problem(403, "step-up-required");
}

#[tokio::test]
async fn the_last_way_to_log_in_is_not_removed() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    app.sql("DELETE FROM credentials WHERE kind = 'password';");
    let path = format!("{PASSKEYS}/{}", alice.id);
    for query in ["", "?dry_run=true"] {
        let kept = change(
            &app,
            Method::DELETE,
            &format!("{path}{query}"),
            &alice.browser,
            None,
            None,
        )
        .await;
        assert_eq!(
            kept.problem(409, "last-login-method")["detail"],
            "this passkey is the only way left to log in: set a password (a reset link does it) or add another passkey first"
        );
    }
    // With a second one it goes.
    let mut stick = Authenticator::security_key(APP_ORIGIN);
    let (_body, browser) = register(&app, &alice.browser, &mut stick, "Key").await;
    let gone = change(&app, Method::DELETE, &path, &browser, None, None).await;
    let _body = ok(&gone, 200);
    let _session = ok(&log_in(&app, &mut stick).await, 200);
}

#[tokio::test]
async fn sessions_end_and_passkeys_stay() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    // "Log out everywhere".
    let out = app
        .call(
            Method::DELETE,
            "/api/v1/auth/sessions",
            &alice.browser.write_headers(),
            None,
        )
        .await;
    assert!(out.status.is_success(), "{}", out.text());
    let back = log_in(&app, &mut alice.key).await;
    let _session = ok(&back, 200);
    // A password change.
    let changed = post(
        &app,
        "/api/v1/account/password",
        &browser_of(&back),
        Some(&json!({"current_password": PASSPHRASE, "new_password": "a brand new passphrase"})),
    )
    .await;
    assert_eq!(changed.status.as_u16(), 204, "{}", changed.text());
    let _session = ok(&log_in(&app, &mut alice.key).await, 200);
    // A reset link: it sets the password, and the second step is still asked for.
    let admin = app.login("root", Role::Admin);
    let link = post(
        &app,
        "/api/v1/admin/users/alice/password-reset",
        &admin.write_headers(),
        None,
    )
    .await;
    let token = ok(&link, 201)["token"].clone();
    let reset = post(
        &app,
        "/api/v1/auth/password-reset",
        &csrf_headers(),
        Some(&json!({"token": token, "password": "the third passphrase"})),
    )
    .await;
    assert_eq!(reset.status.as_u16(), 204, "{}", reset.text());
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), 0);
    let _step = ok(&login(&app, "alice", "the third passphrase").await, 202);
    // A role change.
    let _change = app
        .db
        .set_role(alice.user.id, Role::Moderator, None, app.state.now_millis())
        .unwrap();
    let session = ok(&log_in(&app, &mut alice.key).await, 200);
    assert_eq!(session["user"]["role"], "moderator");
}

/// A disabled account (ADR 0033) answers a right passkey like a wrong one, whatever the ceremony was
/// for and also when it was open already. The passkey stays for the day the account is enabled again.
#[tokio::test]
async fn a_disabled_account_has_no_way_in_with_a_passkey() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    let root = account(&app, "root", "root@example.com", Role::Admin, PASSPHRASE).await;
    let admin = app.session_for(root.id);
    let path = "/api/v1/admin/users/alice";
    let before = ok(
        &app.call(Method::GET, path, &admin.read_headers(), None)
            .await,
        200,
    );
    assert_eq!(before["meta"]["second_factor"], true);

    let step = challenge_of(&app, "alice").await;
    let alone = login_options(&app, None).await;
    let second = login_options(&app, Some(&step)).await;
    let step_up = ok(
        &post(&app, STEP_UP_OPTIONS, &alice.browser.write_headers(), None).await,
        200,
    );
    let registration = ok(
        &post(&app, NEW, &alice.browser.write_headers(), None).await,
        200,
    );
    let off = json!({"role": "user", "state": "disabled"});
    let written = app
        .call(Method::PUT, path, &admin.write_headers(), Some(&off))
        .await;
    let _written = ok(&written, 200);

    let refused = rejections(&app, "passkey_failed").await;
    let logins = audited(&app, "passkey.login");
    for (case, options) in [("alone", &alone), ("second step", &second)] {
        let body = answer(options, &mut alice.key);
        assert_refused(&post(&app, LOGIN, &csrf_headers(), Some(&body)).await, case);
    }
    assert_refused(&log_in(&app, &mut alice.key).await, "a new ceremony");
    assert_eq!(rejections(&app, "passkey_failed").await, refused + 3);
    assert_eq!(audited(&app, "passkey.login"), logins);
    post(
        &app,
        STEP_UP,
        &alice.browser.write_headers(),
        Some(&answer(&step_up, &mut alice.key)),
    )
    .await
    .assert_problem(401, "unauthenticated");
    let mut stick = Authenticator::synced(APP_ORIGIN);
    let credential = stick.create(&registration["public_key"]);
    finish(&app, &alice.browser, &registration, &credential)
        .await
        .assert_problem(401, "unauthenticated");
    assert_eq!(app.db.passkeys(alice.user.id).unwrap().len(), 1);

    let on = json!({"role": "user", "state": "active"});
    let written = app
        .call(Method::PUT, path, &admin.write_headers(), Some(&on))
        .await;
    let _written = ok(&written, 200);
    let _session = ok(&log_in(&app, &mut alice.key).await, 200);
}

/// The host of the app address changed: the passkeys of the old one do not work, do not count as a
/// way to log in, and still ask for the second step.
#[tokio::test]
async fn passkeys_of_another_address_are_shown_and_not_used() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    app.sql("UPDATE passkeys SET rp_id = 'old.example.com';");
    let list = passkeys_of(&app, &alice.browser).await;
    assert_eq!(list[0]["meta"]["usable"], false);
    assert_eq!(list[0]["meta"]["rp_id"], "old.example.com");
    assert_refused(&log_in(&app, &mut alice.key).await, "another address");
    post(&app, STEP_UP_OPTIONS, &alice.browser.write_headers(), None)
        .await
        .assert_problem(409, "conflict");
    let step = password_step(&app, "alice").await;
    assert_eq!(step["methods"], json!(["recovery_code"]));
    // Its authenticator is asked for a new one: the old one is not excluded.
    let options = ok(
        &post(&app, NEW, &alice.browser.write_headers(), None).await,
        200,
    );
    assert_eq!(options["public_key"]["excludeCredentials"], json!([]));
    // It is no way to log in, so without a password a usable one is not removed for it.
    let mut stick = Authenticator::security_key(APP_ORIGIN);
    let (body, browser) = register(&app, &alice.browser, &mut stick, "Key").await;
    app.sql("DELETE FROM credentials WHERE kind = 'password';");
    let usable = body["passkey"]["meta"]["id"].as_str().unwrap();
    change(
        &app,
        Method::DELETE,
        &format!("{PASSKEYS}/{usable}"),
        &browser,
        None,
        None,
    )
    .await
    .assert_problem(409, "last-login-method");
}

/// #400: a passkey with an Ed25519 key, stored before the library changed (ADR 0034), logs nobody in, so
/// it is not listed as usable, not offered to the browser and no way to log in. The second step stays.
#[tokio::test]
async fn a_passkey_whose_key_cannot_be_checked_is_shown_and_not_used() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    alice.key.key = Key::ed25519();
    let key = alice.key.key.cose();
    let mut hex = String::new();
    for byte in key {
        write!(hex, "{byte:02x}").unwrap();
    }
    app.sql(&format!("UPDATE passkeys SET public_key = x'{hex}';"));
    let list = passkeys_of(&app, &alice.browser).await;
    assert_eq!(list[0]["meta"]["usable"], false);
    assert_eq!(list[0]["meta"]["rp_id"], "app.example.com");
    assert_refused(&log_in(&app, &mut alice.key).await, "an Ed25519 key");
    post(&app, STEP_UP_OPTIONS, &alice.browser.write_headers(), None)
        .await
        .assert_problem(409, "conflict");
    let step = password_step(&app, "alice").await;
    assert_eq!(step["methods"], json!(["recovery_code"]));
    // Its device can be added again: the browser is not told to leave it out.
    let (body, browser) = {
        let options = ok(
            &post(&app, NEW, &alice.browser.write_headers(), None).await,
            200,
        );
        assert_eq!(options["public_key"]["excludeCredentials"], json!([]));
        let mut again = Authenticator::synced(APP_ORIGIN);
        register(&app, &alice.browser, &mut again, "Phone").await
    };
    // Without a password the new one is the last way in, the old one is none.
    app.sql("DELETE FROM credentials WHERE kind = 'password';");
    let new = body["passkey"]["meta"]["id"].as_str().unwrap();
    let remove = async |id: &str| {
        change(
            &app,
            Method::DELETE,
            &format!("{PASSKEYS}/{id}"),
            &browser,
            None,
            None,
        )
        .await
    };
    remove(new).await.assert_problem(409, "last-login-method");
    let _removed = ok(&remove(&alice.id).await, 200);
}

/// The headers of an anonymous write at the address `origin`.
fn headers_at(origin: &str) -> Vec<(String, String)> {
    let mut headers = csrf_headers();
    origin.clone_into(&mut headers[0].1);
    headers
}

#[tokio::test]
async fn an_address_without_a_name_has_no_passkeys() {
    for (origin, detail) in [
        (
            "https://192.0.2.7",
            stuffcloud_core::passkey::NoPasskeys::NotADomain,
        ),
        (
            "http://app.example.com",
            stuffcloud_core::passkey::NoPasskeys::NotSecure,
        ),
    ] {
        let app = TestApp::at(origin);
        assert_eq!(
            app.get("/api/v1/features").await.json(),
            json!({"mail": false, "passkeys": false, "password_min_length": 12, "retention": crate::mail::retention()})
        );
        let refused = post(&app, LOGIN_OPTIONS, &headers_at(origin), Some(&json!({}))).await;
        let problem = refused.problem(409, "passkeys-unavailable");
        assert_eq!(problem["detail"], detail.to_string());
        let (user, browser) = person(&app, "alice").await;
        let mut headers = browser.write_headers();
        origin.clone_into(&mut headers[0].1);
        for path in [NEW, STEP_UP_OPTIONS] {
            post(&app, path, &headers, None)
                .await
                .assert_problem(409, "passkeys-unavailable");
        }
        let mut key = Authenticator::synced(origin);
        key.names_user = false;
        let credential = key.get(&json!({"challenge": "AAAA", "rpId": "app.example.com"}));
        let body = json!({"ceremony": "0".repeat(64), "credential": credential});
        for (path, headers) in [(LOGIN, headers_at(origin)), (STEP_UP, headers)] {
            post(&app, path, &headers, Some(&body))
                .await
                .assert_problem(409, "passkeys-unavailable");
        }
        assert_eq!(app.db.session_count(user.id).unwrap(), 1);
    }
}

#[tokio::test]
async fn passkeys_work_on_localhost_for_development() {
    let origin = "http://localhost:8080";
    let app = TestApp::at(origin);
    let (_user, browser) = person(&app, "alice").await;
    let mut headers = browser.write_headers();
    origin.clone_into(&mut headers[0].1);
    let mut key = Authenticator::synced(origin);
    let options = ok(&post(&app, NEW, &headers, None).await, 200);
    assert_eq!(options["public_key"]["rp"]["id"], "localhost");
    let credential = key.create(&options["public_key"]);
    let body = json!({"ceremony": options["ceremony"], "name": "Test", "credential": credential});
    let _added = ok(&post(&app, PASSKEYS, &headers, Some(&body)).await, 201);
    let start = async || {
        ok(
            &post(&app, LOGIN_OPTIONS, &headers_at(origin), Some(&json!({}))).await,
            200,
        )
    };
    let body = answer(&start().await, &mut key);
    let _session = ok(
        &post(&app, LOGIN, &headers_at(origin), Some(&body)).await,
        200,
    );
    // Another port is another origin.
    key.origin = "http://localhost:9090".to_owned();
    let body = answer(&start().await, &mut key);
    assert_refused(
        &post(&app, LOGIN, &headers_at(origin), Some(&body)).await,
        "another port",
    );
}

/// The origin of a request header plays no part: a forwarded or forged `Host` changes nothing.
#[tokio::test]
async fn no_request_header_changes_the_relying_party() {
    let app = TestApp::frozen(Policy::Production);
    let mut headers = csrf_headers();
    for name in ["host", "x-forwarded-host"] {
        headers.push((name.to_owned(), "evil.example.net".to_owned()));
    }
    let options = ok(
        &post(&app, LOGIN_OPTIONS, &headers, Some(&json!({}))).await,
        200,
    );
    assert_eq!(options["public_key"]["rpId"], "app.example.com");
}

#[tokio::test]
async fn a_passkey_of_a_device_that_is_synced_later_says_so() {
    let app = TestApp::frozen(Policy::Production);
    let (_user, browser) = person(&app, "alice").await;
    let mut key = Authenticator::synced(APP_ORIGIN);
    key.flags &= !BS;
    let (body, browser) = register(&app, &browser, &mut key, "Phone").await;
    assert_eq!(body["passkey"]["meta"]["synced"], false);
    key.flags |= BS;
    let _session = ok(&log_in(&app, &mut key).await, 200);
    assert_eq!(passkeys_of(&app, &browser).await[0]["meta"]["synced"], true);
}

/// #400: the ceremonies of ended sessions make room when the account opens the next one, however the
/// session ended; those of other accounts stay.
#[tokio::test]
async fn an_account_that_logs_in_again_and_again_fills_nothing() {
    let app = TestApp::frozen(Policy::Production);
    let (_bob, bob) = person(&app, "bob").await;
    let _options = ok(&post(&app, NEW, &bob.write_headers(), None).await, 200);
    let (alice, _browser) = person(&app, "alice").await;
    for round in 0..6 {
        let browser = app.session_for(alice.id);
        for _ in 0..4 {
            let _options = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
        }
        assert_eq!(app.state.passkeys().ceremonies().sizes(), [0, 5], "{round}");
        let path = if round % 2 == 0 {
            "/api/v1/auth/session"
        } else {
            "/api/v1/auth/sessions"
        };
        let ended = app
            .call(Method::DELETE, path, &browser.write_headers(), None)
            .await;
        assert!(ended.status.is_success());
    }
    // Sessions that stay share sixteen places.
    for _ in 0..5 {
        let browser = app.session_for(alice.id);
        for _ in 0..4 {
            let _options = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
        }
    }
    assert_eq!(app.state.passkeys().ceremonies().sizes(), [0, 17]);
}

#[tokio::test]
async fn unfinished_ceremonies_are_swept_with_the_purge() {
    let app = TestApp::frozen(Policy::Production);
    let (_user, browser) = person(&app, "alice").await;
    let _options = login_options(&app, None).await;
    let _options = ok(&post(&app, NEW, &browser.write_headers(), None).await, 200);
    assert_eq!(app.state.passkeys().ceremonies().sizes(), [1, 1]);
    app.clock.advance(FIVE_MINUTES);
    let _purged = stuffcloud_app::maintenance::purge_once(&app.state).await;
    assert_eq!(app.state.passkeys().ceremonies().sizes(), [0, 0]);
}

#[tokio::test]
async fn the_audit_log_and_the_answers_hold_no_key_and_no_token() {
    let app = TestApp::frozen(Policy::Production);
    let mut alice = holder(&app, "alice").await;
    let options = login_options(&app, None).await;
    let body = answer(&options, &mut alice.key);
    let reply = post(&app, LOGIN, &csrf_headers(), Some(&body)).await;
    let _session = ok(&reply, 200);
    let list = app
        .call(Method::GET, PASSKEYS, &alice.browser.read_headers(), None)
        .await
        .text();
    let log = format!("{:?}", app.db.audit_log().unwrap());
    let secrets = [
        b64(&alice.key.credential_id),
        b64(&alice.key.user_handle),
        b64(&alice.key.key.cose()),
        options["ceremony"].as_str().unwrap().to_owned(),
        options["public_key"]["challenge"]
            .as_str()
            .unwrap()
            .to_owned(),
        alice.id.clone(),
        "Phone".to_owned(),
    ];
    for (at, secret) in secrets.iter().enumerate() {
        assert!(!log.contains(secret.as_str()), "number {at} in the log");
    }
    for (at, secret) in secrets[..5].iter().enumerate() {
        assert!(!list.contains(secret.as_str()), "number {at} in the list");
        assert!(!reply.text().contains(secret.as_str()), "number {at}");
    }
}

#[tokio::test]
async fn an_api_token_starts_no_ceremony() {
    let app = TestApp::frozen(Policy::Production);
    let alice = holder(&app, "alice").await;
    let secret = app.token_for(alice.user.id, "acting", &["account:write"], None);
    for path in [NEW, STEP_UP_OPTIONS, STEP_UP, PASSKEYS] {
        post(&app, path, &[bearer(&secret)], None)
            .await
            .assert_problem(403, "forbidden");
    }
    let removal = Request::builder()
        .method(Method::DELETE)
        .uri(format!("{PASSKEYS}/{}", alice.id))
        .header("authorization", bearer(&secret).1)
        .body(Body::empty())
        .unwrap();
    app.send(removal).await.assert_problem(403, "forbidden");
}
