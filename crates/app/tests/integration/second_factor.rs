//! The second factor (A-05, acceptance criteria of #35):
//!
//! - enrolment: the secret is shown once, a code confirms it, ten recovery codes are shown once,
//!   the other sessions end, and nothing returns the secret or a code afterwards;
//! - the login with a second factor: 202 and a challenge instead of a session, a code or a
//!   recovery code completes it, every failure is the same 401, a code works once, a challenge
//!   ends after five wrong codes and after five minutes, wrong codes are throttled like wrong
//!   passwords;
//! - recovery codes: single use, a regenerated set voids the old one;
//! - step-up: a route declared with `StepUp` answers `step-up-required` for a stale session, the
//!   step-up (password and, with a second factor, a code) makes it work for five minutes;
//! - the session is rotated when its privilege changes (a step-up, the confirmation of the
//!   authenticator, switching it off, #282): the old tokens are dead, the new ones come in the
//!   cookies and the CSRF token in the body;
//! - wrong codes in a row are counted per account for good (#283): after five the authenticator
//!   app is paused with a wait that doubles, after 20 it is locked, a recovery code is never held
//!   back and resets it, every wrong one is an unsampled audit event and a metric, and nothing
//!   raises the count without the password;
//! - hardening (#284): a pending enrolment expires after 15 minutes and only the session that
//!   started it confirms it, a password change ends the open challenges, the state shows the
//!   wrong codes in a row, and a code that was not checked (paused, locked) costs the client
//!   address a failure;
//! - a rolling cap (#289): at most ten wrong codes of the authenticator app in any 24 hours,
//!   whatever the owner's right codes in between did to the count in a row, `429` with the
//!   seconds until the oldest is a day old, a recovery code is never held back;
//! - the review of #305: failed logins of strangers never hold back a step-up, a confirmation or a
//!   password change of a session, which has the guesses of the account rule and no more; an
//!   error of the server uses no code up and counts nothing; a clock that was set back does not
//!   break a step-up; a used recovery code tells how many are left;
//! - #331: the end of every session (log out everywhere, a reset) also ends the wait that a stolen
//!   one caused, and a login made while the clock ran ahead never counts as a fresh proof again;
//! - the audit log and the answers hold no secret, code or hash.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::recovery::{CODE_BYTES, RecoveryCode};
use stuffcloud_core::second_factor::{STEP_UP_MS, SecondFactor};
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::{Secret, code_at, step_at};
use stuffcloud_db::{User, token_hash};

use crate::accounts::{account, browser_of, cookie, login, login_from, request_from};
use crate::common::{Browser, EPOCH, Policy, Reply, TestApp, csrf_headers};
use stuffcloud_core::session::Role;

pub(crate) const TOTP: &str = "/api/v1/account/totp";
pub(crate) const CONFIRM: &str = "/api/v1/account/totp/confirm";
pub(crate) const STATE: &str = "/api/v1/account/second-factor";
pub(crate) const RECOVERY: &str = "/api/v1/account/recovery-codes";
const SECOND: &str = "/api/v1/auth/login/second-factor";
pub(crate) const STEP_UP: &str = "/api/v1/auth/step-up";
pub(crate) const PASSWORD: &str = "/api/v1/account/password";
const SESSION: &str = "/api/v1/auth/session";

pub(crate) const PASSPHRASE: &str = "alice's long passphrase";
pub(crate) const STEP_MS: i64 = 30_000;

/// The six digits the authenticator app shows at `at` (Unix milliseconds).
fn digits(secret: &Secret, at: i64) -> String {
    let step = u64::try_from(step_at(at / 1000)).unwrap();
    format!("{:06}", code_at(secret, step).value())
}

/// The code of the clock's current time.
pub(crate) fn now_digits(app: &TestApp, secret: &Secret) -> String {
    digits(secret, app.state.now_millis())
}

pub(crate) async fn post(
    app: &TestApp,
    path: &str,
    headers: &[(String, String)],
    body: Option<&Value>,
) -> Reply {
    app.call(Method::POST, path, headers, body).await
}

/// An account with a password, a fresh session of it, and the second factor enrolled: the
/// secret and the recovery codes that were shown. The code of the confirmation is used up.
pub(crate) struct Enrolled {
    pub(crate) user: User,
    pub(crate) browser: Browser,
    pub(crate) secret: Secret,
    pub(crate) codes: Vec<String>,
}

pub(crate) async fn enrol(app: &TestApp, name: &str) -> Enrolled {
    let user = account(
        app,
        name,
        &format!("{name}@example.com"),
        Role::User,
        PASSPHRASE,
    )
    .await;
    let browser = app.session_for(user.id);
    let begun = post(app, TOTP, &browser.write_headers(), None).await;
    assert_eq!(begun.status.as_u16(), 201, "{}", begun.text());
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    let confirmed = post(
        app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": now_digits(app, &secret)})),
    )
    .await;
    assert_eq!(confirmed.status.as_u16(), 200, "{}", confirmed.text());
    let codes = confirmed.json()["codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|code| code.as_str().unwrap().to_owned())
        .collect();
    // The confirming session got new tokens.
    let browser = rotated(&browser, &confirmed);
    Enrolled {
        user,
        browser,
        secret,
        codes,
    }
}

/// The browser that a reply which rotated the session leaves behind: the same session with the
/// tokens of the new cookies, and the CSRF token of the body is the one of the cookie.
pub(crate) fn rotated(old: &Browser, reply: &Reply) -> Browser {
    assert_eq!(reply.status.as_u16(), 200, "{}", reply.text());
    let cookies = reply.set_cookies();
    assert_eq!(cookies.len(), 2, "{cookies:?}");
    for set in &cookies {
        assert!(set.starts_with("__Host-"), "{set}");
        assert!(!set.to_ascii_lowercase().contains("domain"), "{set}");
        assert!(
            set.contains("; Secure") && set.contains("; HttpOnly") && set.contains("; Path=/"),
            "{set}"
        );
    }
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

/// The session of `browser` is alive: a read of the account works.
async fn assert_session_works(app: &TestApp, browser: &Browser) {
    let read = app
        .call(Method::GET, ACCOUNT_PATH, &browser.read_headers(), None)
        .await;
    assert_eq!(read.status.as_u16(), 200, "{}", read.text());
}

/// Ten recovery codes: `ABCD-EFGH-IJKL-MNOP` in the base32 alphabet, all different.
fn assert_recovery_code_shapes(codes: &[Value]) {
    for code in codes {
        let text = code.as_str().unwrap();
        assert_eq!(text.len(), 19, "{text}");
        assert_eq!(text.matches('-').count(), 3, "{text}");
        assert!(
            text.chars()
                .all(|c| c == '-' || c.is_ascii_uppercase() || ('2'..='7').contains(&c)),
            "{text}"
        );
    }
    let unique: std::collections::BTreeSet<&str> =
        codes.iter().map(|code| code.as_str().unwrap()).collect();
    assert_eq!(unique.len(), 10);
}

/// The old tokens of a rotated session are dead, as a read and as a write with the new cookies
/// but the old CSRF token.
async fn assert_old_tokens_are_dead(app: &TestApp, old: &Browser, new: &Browser) {
    let read = app
        .call(Method::GET, ACCOUNT_PATH, &old.read_headers(), None)
        .await;
    read.assert_problem(401, "unauthenticated");
    let write = app
        .call(Method::POST, RECOVERY, &old.write_headers(), None)
        .await;
    write.assert_problem(401, "unauthenticated");
    let mut stale_csrf = new.write_headers();
    stale_csrf[1] = ("x-csrf-token".to_owned(), old.csrf.to_hex());
    app.call(Method::POST, RECOVERY, &stale_csrf, None)
        .await
        .assert_problem(403, "csrf-rejected");
}

/// A wrong second factor that is always checked, whatever the standing of the app: a recovery
/// code that was never issued.
const STRANGER: &str = "AAAA-AAAA-AAAA-AAAA";

/// `times` wrong recovery codes of `user_id` at the clock's time, straight through the database
/// (the throttles of the endpoints are tested elsewhere): the persistent count of wrong codes.
fn wrong_codes_in_a_row(app: &TestApp, user_id: i64, times: u32) {
    // Every challenge of the process gets a token of its own, also across calls of one test.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let stranger = SecondFactor::Recovery(RecoveryCode::from_bytes([200; CODE_BYTES]));
    for _ in 0..times {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut bytes = [0_u8; 32];
        bytes[..4].copy_from_slice(&n.to_be_bytes());
        bytes[31] = 77;
        let hash = token_hash(&Token::from_bytes(bytes));
        let now = app.state.now_millis();
        let _outcome = app.second_step_in_db(user_id, &hash, &stranger, now);
    }
}

/// The password step of an account: the challenge it answers with.
pub(crate) async fn challenge_of(app: &TestApp, name: &str) -> String {
    let reply = login(app, name, PASSPHRASE).await;
    assert_eq!(reply.status.as_u16(), 202, "{}", reply.text());
    reply.json()["challenge"].as_str().unwrap().to_owned()
}

pub(crate) async fn second(app: &TestApp, challenge: &str, code: &str) -> Reply {
    post(
        app,
        SECOND,
        &csrf_headers(),
        Some(&json!({"challenge": challenge, "code": code})),
    )
    .await
}

fn audit_text(app: &TestApp) -> String {
    format!("{:?}", app.db.audit_log().unwrap())
}

#[tokio::test]
async fn the_enrolment_shows_the_secret_and_the_codes_once() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    let state = app
        .call(Method::GET, STATE, &browser.read_headers(), None)
        .await;
    assert_eq!(
        state.json(),
        json!({
            "totp": "off", "passkeys": 0, "recovery_codes_remaining": 0, "failed_attempts": 0, "required": false,
        })
    );
    // Start: the answer carries the secret, its URI and the parameters of the code.
    let begun = post(&app, TOTP, &browser.write_headers(), None).await;
    assert_eq!(begun.status.as_u16(), 201, "{}", begun.text());
    let body = begun.json();
    let secret_text = body["secret"].as_str().unwrap();
    let secret = Secret::parse(secret_text).unwrap();
    assert_eq!(secret_text.len(), 32);
    assert_eq!(body["issuer"], "app.example.com");
    assert_eq!(body["algorithm"], "SHA1");
    assert_eq!(body["digits"], 6);
    assert_eq!(body["period"], 30);
    // The enrolment waits 15 minutes for its first code.
    assert_eq!(body["expires_at"], "2025-11-19T00:15:00Z");
    assert_eq!(
        body["uri"],
        format!(
            "otpauth://totp/app.example.com:alice?secret={secret_text}&issuer=app.example.com&algorithm=SHA1&digits=6&period=30"
        )
    );
    assert_eq!(begun.header("cache-control"), Some("no-store"));
    // Pending: nothing about the secret, and logging in still needs the password only.
    let state = app
        .call(Method::GET, STATE, &browser.read_headers(), None)
        .await;
    assert_eq!(
        state.json(),
        json!({
            "totp": "pending", "passkeys": 0, "recovery_codes_remaining": 0, "failed_attempts": 0, "required": false,
        })
    );
    assert!(!state.text().contains(secret_text));
    assert_eq!(login(&app, "alice", PASSPHRASE).await.status.as_u16(), 200);
    // A wrong code and a code that is not six digits change nothing.
    let wrong = digits(&secret, EPOCH + 10 * STEP_MS);
    let refused = post(
        &app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": wrong})),
    )
    .await;
    let problem = refused.problem(422, "validation-failed");
    assert_eq!(problem["errors"][0]["pointer"], "/code");
    assert_eq!(
        problem["errors"][0]["detail"],
        "the code is wrong or outside the time window; check the clock of the phone"
    );
    let malformed = post(
        &app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": "12ab56"})),
    )
    .await;
    malformed.assert_problem(422, "validation-failed");
}

#[tokio::test]
async fn the_confirmation_shows_ten_codes_once_and_ends_the_other_sessions() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    let other = app.session_for(user.id);
    let begun = post(&app, TOTP, &browser.write_headers(), None).await;
    let secret_text = begun.json()["secret"].as_str().unwrap().to_owned();
    let secret_text = secret_text.as_str();
    let secret = Secret::parse(secret_text).unwrap();
    // The right code activates it and shows ten codes, once.
    let confirmed = post(
        &app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": now_digits(&app, &secret)})),
    )
    .await;
    assert_eq!(confirmed.status.as_u16(), 200, "{}", confirmed.text());
    let codes = confirmed.json()["codes"].as_array().unwrap().clone();
    assert_eq!(codes.len(), 10);
    // The confirming session has new tokens (cookies and CSRF token in the body); the old ones
    // are dead at once, so a copy of them gets nothing from the new privilege (#282).
    let old = browser;
    let browser = rotated(&old, &confirmed);
    assert_old_tokens_are_dead(&app, &old, &browser).await;
    assert_eq!(app.db.session_count(user.id).unwrap(), 1);
    assert_eq!(
        cookie(&confirmed, "__Host-stuffcloud-session")
            .unwrap()
            .len(),
        64
    );
    assert!(
        confirmed
            .set_cookies()
            .iter()
            .any(|set| set.starts_with("__Host-stuffcloud-session=")
                && set.contains("; Max-Age=3600")),
        "{:?}",
        confirmed.set_cookies()
    );
    assert_eq!(confirmed.header("cache-control"), Some("no-store"));
    assert_recovery_code_shapes(&codes);
    assert!(
        confirmed.json()["generated_at"]
            .as_str()
            .unwrap()
            .ends_with('Z')
    );
    // Active: the state says how many are left and holds neither secret nor codes.
    let state = app
        .call(Method::GET, STATE, &browser.read_headers(), None)
        .await;
    let state_json = state.json();
    assert_eq!(state_json["totp"], "active");
    assert_eq!(state_json["recovery_codes_remaining"], 10);
    assert!(state_json["enabled_at"].as_str().is_some());
    assert!(state_json["recovery_codes_generated_at"].as_str().is_some());
    for needle in std::iter::once(secret_text.to_owned())
        .chain(codes.iter().map(|code| code.as_str().unwrap().to_owned()))
    {
        assert!(!state.text().contains(&needle));
    }
    // The other session of the account ended, the confirming one stays.
    let ended = app
        .call(Method::GET, ACCOUNT_PATH, &other.read_headers(), None)
        .await;
    assert_eq!(ended.status.as_u16(), 401);
    let kept = app
        .call(Method::GET, ACCOUNT_PATH, &browser.read_headers(), None)
        .await;
    assert_eq!(kept.status.as_u16(), 200);
    // An active authenticator cannot be enrolled again, and nothing is pending.
    let again = post(&app, TOTP, &browser.write_headers(), None).await;
    again.assert_problem(409, "conflict");
    let nothing = post(
        &app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": now_digits(&app, &secret)})),
    )
    .await;
    nothing.assert_problem(409, "conflict");
    // The audit log has the events and no secret, code or hash.
    let log = audit_text(&app);
    assert!(log.contains("totp.enrolment_started"));
    assert!(log.contains("totp.enabled"));
    assert!(log.contains("session.ended_by_second_factor_change"));
    assert!(log.contains("session.rotated"));
    assert!(!log.contains(secret_text));
    for code in &codes {
        assert!(!log.contains(code.as_str().unwrap()));
    }
}

const ACCOUNT_PATH: &str = "/api/v1/account";

#[tokio::test]
async fn a_second_enrolment_start_replaces_a_pending_secret() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    let first = post(&app, TOTP, &browser.write_headers(), None).await;
    let second_start = post(&app, TOTP, &browser.write_headers(), None).await;
    let first = Secret::parse(first.json()["secret"].as_str().unwrap()).unwrap();
    let replacement = Secret::parse(second_start.json()["secret"].as_str().unwrap()).unwrap();
    assert_ne!(first.to_base32(), replacement.to_base32());
    // Only the later secret confirms.
    let old = post(
        &app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": now_digits(&app, &first)})),
    )
    .await;
    old.assert_problem(422, "validation-failed");
    let new = post(
        &app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": now_digits(&app, &replacement)})),
    )
    .await;
    assert_eq!(new.status.as_u16(), 200);
}

#[tokio::test]
async fn the_password_step_hands_out_a_challenge_not_a_session() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let reply = login(&app, "alice", PASSPHRASE).await;
    assert_eq!(reply.status.as_u16(), 202, "{}", reply.text());
    // No session and no cookie yet.
    assert!(reply.set_cookies().is_empty(), "{:?}", reply.set_cookies());
    let body = reply.json();
    assert_eq!(body["second_factor_required"], true);
    assert_eq!(body["methods"], json!(["totp", "recovery_code"]));
    let challenge = body["challenge"].as_str().unwrap();
    assert_eq!(challenge.len(), 64);
    assert!(challenge.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(body["expires_at"], "2025-11-19T00:05:00Z");
    // The same hash is never stored in clear.
    assert!(!audit_text(&app).contains(challenge));
    // A wrong password for the same account is the one 401 of every other wrong login.
    let wrong = login(&app, "alice", "not the passphrase").await;
    let unknown = login(&app, "nobody", "not the passphrase").await;
    assert_eq!(wrong.status.as_u16(), 401);
    assert_eq!(wrong.body, unknown.body);
    // Only one session of the account exists: the one of the enrolment.
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), 1);
}

#[tokio::test]
async fn a_code_completes_the_login_once() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    // The code of the confirmation was used: the same window's code is refused at once.
    let challenge = challenge_of(&app, "alice").await;
    let used = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    let first_refusal = used.problem(401, "invalid-credentials");
    assert_eq!(
        first_refusal["detail"],
        "the code is wrong or the sign-in has expired; log in again if it keeps failing"
    );
    assert!(used.set_cookies().is_empty(), "no cookie is set");
    // Half a minute later the next code works and starts a session like the password login.
    app.clock.advance(STEP_MS);
    let code = now_digits(&app, &alice.secret);
    let done = second(&app, &challenge, &code).await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    assert_eq!(done.json()["authenticated"], true);
    assert_eq!(done.json()["user"]["login"], "alice");
    // No recovery code was used, so the answer says nothing about them.
    assert!(done.json().get("recovery_codes_remaining").is_none());
    assert!(cookie(&done, "__Host-stuffcloud-session").is_some());
    assert!(cookie(&done, "__Host-stuffcloud-csrf").is_some());
    let browser = browser_of(&done);
    let profile = app.call(Method::GET, ACCOUNT_PATH, &browser, None).await;
    assert_eq!(profile.status.as_u16(), 200);
    // The challenge is used up: the same token fails, and so does the same code on a new one.
    let reused = second(&app, &challenge, &code).await;
    reused.assert_problem(401, "invalid-credentials");
    assert_eq!(reused.body, used.body);
    let fresh = challenge_of(&app, "alice").await;
    let replay = second(&app, &fresh, &code).await;
    assert_eq!(replay.body, used.body);
    // The window before is refused too, though it is inside the drift: a code is never older
    // than the last one accepted.
    let earlier = digits(&alice.secret, app.state.now_millis() - STEP_MS);
    assert_eq!(second(&app, &fresh, &earlier).await.status.as_u16(), 401);
    // The next step's code is fine.
    app.clock.advance(STEP_MS);
    let next = now_digits(&app, &alice.secret);
    assert_eq!(second(&app, &fresh, &next).await.status.as_u16(), 200);
}

#[tokio::test]
async fn every_failure_of_the_second_step_is_the_same_answer() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "alice").await;
    let right = now_digits(&app, &alice.secret);
    let wrong = digits(&alice.secret, app.state.now_millis() + 10 * STEP_MS);
    let unknown = "ab".repeat(32);
    let replies = [
        second(&app, &challenge, &wrong).await,
        second(&app, &unknown, &right).await,
        second(&app, &unknown, "AAAA-AAAA-AAAA-AAAA").await,
        second(&app, &challenge, "AAAA-AAAA-AAAA-AAAA").await,
    ];
    for reply in &replies {
        reply.assert_problem(401, "invalid-credentials");
        assert_eq!(reply.body, replies[0].body);
        assert!(reply.set_cookies().is_empty(), "no cookie is set");
    }
    // Malformed input is a validation error, not a guess.
    for body in [
        json!({"challenge": challenge, "code": "12345"}),
        json!({"challenge": "short", "code": right}),
        json!({"challenge": challenge}),
        json!({"challenge": challenge, "code": right, "extra": 1}),
    ] {
        let reply = post(&app, SECOND, &csrf_headers(), Some(&body)).await;
        assert_eq!(reply.status.as_u16(), 422, "{body}: {}", reply.text());
    }
    // Without the CSRF headers the request never reaches the handler.
    let without = post(
        &app,
        SECOND,
        &[],
        Some(&json!({"challenge": challenge, "code": right})),
    )
    .await;
    without.assert_problem(403, "csrf-rejected");
    // The challenge survived all of it.
    assert_eq!(second(&app, &challenge, &right).await.status.as_u16(), 200);
}

#[tokio::test]
async fn five_wrong_codes_end_a_challenge() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let wrong = digits(&alice.secret, app.state.now_millis() + 10 * STEP_MS);
    let right = now_digits(&app, &alice.secret);
    // Four wrong ones: the challenge still takes the right code.
    let four = challenge_of(&app, "alice").await;
    for _ in 0..4 {
        second(&app, &four, &wrong)
            .await
            .assert_problem(401, "invalid-credentials");
    }
    assert_eq!(second(&app, &four, &right).await.status.as_u16(), 200);
    // Five wrong ones end it: the right code is refused after.
    app.clock.advance(STEP_MS);
    let right = now_digits(&app, &alice.secret);
    let five = challenge_of(&app, "alice").await;
    for _ in 0..5 {
        second(&app, &five, &wrong)
            .await
            .assert_problem(401, "invalid-credentials");
    }
    second(&app, &five, &right)
        .await
        .assert_problem(401, "invalid-credentials");
    // A new password step gives a new challenge that works.
    let again = challenge_of(&app, "alice").await;
    assert_eq!(second(&app, &again, &right).await.status.as_u16(), 200);
}

#[tokio::test]
async fn a_challenge_expires_after_five_minutes() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "alice").await;
    app.clock.advance(5 * 60_000);
    let code = now_digits(&app, &alice.secret);
    second(&app, &challenge, &code)
        .await
        .assert_problem(401, "invalid-credentials");
    // Just before the end it still works.
    let fresh = challenge_of(&app, "alice").await;
    app.clock.advance(5 * 60_000 - 1);
    let code = now_digits(&app, &alice.secret);
    assert_eq!(second(&app, &fresh, &code).await.status.as_u16(), 200);
}

#[tokio::test]
async fn an_account_has_at_most_five_open_challenges() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let mut challenges = Vec::new();
    for _ in 0..6 {
        challenges.push(challenge_of(&app, "alice").await);
    }
    let code = now_digits(&app, &alice.secret);
    // The oldest made way for the sixth.
    second(&app, &challenges[0], &code)
        .await
        .assert_problem(401, "invalid-credentials");
    assert_eq!(
        second(&app, &challenges[5], &code).await.status.as_u16(),
        200
    );
}

#[tokio::test]
async fn a_recovery_code_logs_in_once() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let challenge = challenge_of(&app, "alice").await;
    // Any spelling of the code: lower case, spaces for hyphens.
    let spelled = alice.codes[2].to_lowercase().replace('-', " ");
    let done = second(&app, &challenge, &spelled).await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    // The answer says how many are left (ADR 0020, decision 6), like the state.
    assert_eq!(done.json()["recovery_codes_remaining"], 9);
    let browser = browser_of(&done);
    let state = app.call(Method::GET, STATE, &browser, None).await;
    assert_eq!(state.json()["recovery_codes_remaining"], 9);
    // Used: the same code fails on a new challenge, another one works.
    let again = challenge_of(&app, "alice").await;
    second(&app, &again, &alice.codes[2])
        .await
        .assert_problem(401, "invalid-credentials");
    assert_eq!(
        second(&app, &again, &alice.codes[3]).await.status.as_u16(),
        200
    );
    assert!(
        app.audit_actions()
            .iter()
            .any(|action| action == "recovery_code.used")
    );
    // A code of the right shape that was never issued fails like any wrong code.
    let third = challenge_of(&app, "alice").await;
    second(&app, &third, "AAAA-AAAA-AAAA-AAAA")
        .await
        .assert_problem(401, "invalid-credentials");
}

#[tokio::test]
async fn regenerating_the_recovery_codes_voids_the_old_ones() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let regenerated = post(&app, RECOVERY, &alice.browser.write_headers(), None).await;
    assert_eq!(regenerated.status.as_u16(), 200, "{}", regenerated.text());
    let new: Vec<String> = regenerated.json()["codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|code| code.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(new.len(), 10);
    for code in &new {
        assert!(!alice.codes.contains(code));
    }
    for old in &alice.codes {
        let challenge = challenge_of(&app, "alice").await;
        second(&app, &challenge, old)
            .await
            .assert_problem(401, "invalid-credentials");
    }
    let challenge = challenge_of(&app, "alice").await;
    assert_eq!(second(&app, &challenge, &new[0]).await.status.as_u16(), 200);
    let state = app
        .call(Method::GET, STATE, &alice.browser.read_headers(), None)
        .await;
    assert_eq!(state.json()["recovery_codes_remaining"], 9);
    assert!(
        app.audit_actions()
            .iter()
            .any(|action| action == "recovery_codes.regenerated")
    );
}

#[tokio::test]
async fn recovery_codes_need_an_active_authenticator() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    post(&app, RECOVERY, &browser.write_headers(), None)
        .await
        .assert_problem(409, "conflict");
    // Pending is not active either.
    assert_eq!(
        post(&app, TOTP, &browser.write_headers(), None)
            .await
            .status
            .as_u16(),
        201
    );
    post(&app, RECOVERY, &browser.write_headers(), None)
        .await
        .assert_problem(409, "conflict");
}

#[tokio::test]
async fn wrong_codes_are_throttled_with_the_password_throttles() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    // Wrong recovery codes are always checked, so the account's throttle is what is tested
    // here, not the pause of the authenticator app (below).
    let right = alice.codes[0].clone();
    // The account's 10 free failures and the one check after them: three challenges of five.
    let challenges = [
        challenge_of(&app, "alice").await,
        challenge_of(&app, "alice").await,
        challenge_of(&app, "alice").await,
    ];
    for challenge in &challenges[..2] {
        for _ in 0..5 {
            second(&app, challenge, STRANGER)
                .await
                .assert_problem(401, "invalid-credentials");
        }
    }
    // Failure number 11 is checked; the next attempt waits, whatever the code.
    second(&app, &challenges[2], STRANGER)
        .await
        .assert_problem(401, "invalid-credentials");
    let waiting = second(&app, &challenges[2], &right).await;
    let problem = waiting.problem(429, "too-many-requests");
    assert_eq!(waiting.header("retry-after"), Some("1"), "{problem}");
    // The password step counts the same account: it is refused as a wrong password now.
    let blocked = login(&app, "alice", PASSPHRASE).await;
    blocked.assert_problem(401, "invalid-credentials");
    // After the wait the right recovery code is checked, and a success forgets the failures.
    app.clock.advance(2000);
    assert_eq!(
        second(&app, &challenges[2], &right).await.status.as_u16(),
        200
    );
    assert_eq!(login(&app, "alice", PASSPHRASE).await.status.as_u16(), 202);
}

#[tokio::test]
async fn a_right_password_alone_never_clears_the_failures_or_makes_the_address_known() {
    let app = TestApp::frozen(Policy::Production);
    let _alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    // Ten wrong passwords: the account's free failures are used up.
    for _ in 0..10 {
        login(&app, "alice", "wrong passphrase")
            .await
            .assert_problem(401, "invalid-credentials");
    }
    // The right password reaches the challenge (the 11th check) and refunds the attempt.
    assert_eq!(login(&app, "alice", PASSPHRASE).await.status.as_u16(), 202);
    // The failures are still there: one more wrong password has to wait.
    login(&app, "alice", "wrong passphrase")
        .await
        .assert_problem(401, "invalid-credentials");
    let waiting = login(&app, "alice", PASSPHRASE).await;
    waiting.assert_problem(429, "too-many-requests");
    // The attempt that reached the challenge was not booked as a success: the throttle tables
    // hold no known address for the account.
    assert_eq!(app.state.accounts().throttles().sizes()[3], 0);
}

#[tokio::test]
async fn a_stale_session_needs_a_step_up_for_the_second_factor() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    // Fresh from its login: allowed.
    let fresh = app
        .call(Method::GET, SESSION, &browser.read_headers(), None)
        .await;
    assert_eq!(
        fresh.json()["session"]["step_up_expires_at"],
        "2025-11-19T00:05:00Z"
    );
    // After five minutes it is stale: the guard refuses, with the way out in the detail.
    app.clock.advance(STEP_UP_MS);
    let stale = app
        .call(Method::GET, SESSION, &browser.read_headers(), None)
        .await;
    assert_eq!(stale.json()["authenticated"], true);
    assert!(stale.json()["session"].get("step_up_expires_at").is_none());
    for (method, path) in [
        (Method::POST, TOTP),
        (Method::DELETE, TOTP),
        (Method::POST, RECOVERY),
        (Method::POST, PASSWORD),
    ] {
        let body = (path == PASSWORD).then(
            || json!({"current_password": PASSPHRASE, "new_password": "a brand new passphrase"}),
        );
        let refused = app
            .call(
                method.clone(),
                path,
                &browser.write_headers(),
                body.as_ref(),
            )
            .await;
        let problem = refused.problem(403, "step-up-required");
        assert_eq!(
            problem["detail"],
            "this needs a recent confirmation of your password or a passkey: POST /api/v1/auth/step-up or /api/v1/auth/step-up/passkey first (account:write (step-up))",
            "{method} {path}"
        );
        assert_eq!(problem["title"], "Step-up required");
    }
    // A route that is not declared with a step-up works as before.
    let readable = app
        .call(Method::GET, STATE, &browser.read_headers(), None)
        .await;
    assert_eq!(readable.status.as_u16(), 200);
    // The refusals are audited once (a minute per account and rule), without personal data.
    let denied: Vec<_> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "access.denied")
        .collect();
    assert_eq!(denied.len(), 1, "{denied:?}");
    assert_eq!(denied[0].key, "write:step_up_required");
    assert_eq!(denied[0].kind, "account");
}

/// #375: whoever tries passwords in a step-up may hold a stolen session: a row for each account, once a
/// minute, whatever was typed.
#[tokio::test]
async fn a_step_up_with_a_wrong_password_is_in_the_audit_log() {
    let app = TestApp::frozen(Policy::Production);
    let mut expected = Vec::new();
    for name in ["alice", "bob"] {
        let mail = format!("{name}@example.com");
        let user = account(&app, name, &mail, Role::User, PASSPHRASE).await;
        let headers = app.session_for(user.id).write_headers();
        for password in ["not the passphrase", "nor is this"] {
            let body = json!({"password": password});
            post(&app, STEP_UP, &headers, Some(&body))
                .await
                .assert_problem(422, "validation-failed");
        }
        // The right one leaves none.
        let body = json!({"password": PASSPHRASE});
        let granted = post(&app, STEP_UP, &headers, Some(&body)).await;
        assert_eq!(granted.status, 200, "{}", granted.text());
        expected.push((
            Some(format!("user:{}", user.id)),
            "session".to_owned(),
            "step_up:wrong_password".to_owned(),
        ));
    }
    let rows: Vec<_> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "access.denied")
        .map(|entry| (entry.actor, entry.kind, entry.key))
        .collect();
    assert_eq!(rows, expected);
}

#[tokio::test]
async fn the_step_up_with_the_password_makes_the_routes_work_for_five_minutes() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    app.clock.advance(STEP_UP_MS);
    post(&app, TOTP, &browser.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
    // A wrong password is a field error and counts as a failure.
    let wrong = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": "not the passphrase"})),
    )
    .await;
    let problem = wrong.problem(422, "validation-failed");
    assert_eq!(problem["errors"][0]["pointer"], "/password");
    assert_eq!(problem["errors"][0]["detail"], "the password is wrong");
    post(&app, TOTP, &browser.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
    // The right one works until five minutes after.
    let other = app.session_for(user.id);
    let old = browser.clone();
    let granted = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE})),
    )
    .await;
    assert_eq!(granted.status.as_u16(), 200, "{}", granted.text());
    // The session got new tokens: a copy of the old ones is dead, the other session of the
    // account is not touched, and the cookie lives for what is left of the absolute timeout.
    let browser = rotated(&old, &granted);
    assert_eq!(
        granted.json(),
        json!({"expires_at": "2025-11-19T00:10:00Z", "csrf_token": browser.csrf.to_hex()})
    );
    assert!(
        granted
            .set_cookies()
            .iter()
            .any(|set| set.starts_with("__Host-stuffcloud-session=")
                && set.contains("; Max-Age=3300")),
        "{:?}",
        granted.set_cookies()
    );
    assert_eq!(granted.header("cache-control"), Some("no-store"));
    assert_old_tokens_are_dead(&app, &old, &browser).await;
    assert_session_works(&app, &other).await;
    assert_eq!(app.db.session_count(user.id).unwrap(), 2);
    let session = app
        .call(Method::GET, SESSION, &browser.read_headers(), None)
        .await;
    assert_eq!(
        session.json()["session"]["step_up_expires_at"],
        "2025-11-19T00:10:00Z"
    );
    app.clock.advance(STEP_UP_MS - 1);
    assert_eq!(
        post(&app, TOTP, &browser.write_headers(), None)
            .await
            .status
            .as_u16(),
        201
    );
    app.clock.advance(1);
    post(&app, TOTP, &browser.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
    assert!(
        app.audit_actions()
            .iter()
            .any(|action| action == "step_up.granted")
    );
    // A body that is not a step-up and a missing CSRF header never reach the check.
    let empty = post(&app, STEP_UP, &browser.write_headers(), Some(&json!({}))).await;
    empty.assert_problem(422, "validation-failed");
    let without = post(
        &app,
        STEP_UP,
        &browser.read_headers(),
        Some(&json!({"password": PASSPHRASE})),
    )
    .await;
    without.assert_problem(403, "csrf-rejected");
    // Nothing of that rotated the session again.
    assert_session_works(&app, &browser).await;
    let anonymous = post(
        &app,
        STEP_UP,
        &csrf_headers(),
        Some(&json!({"password": PASSPHRASE})),
    )
    .await;
    anonymous.assert_problem(401, "unauthenticated");
}

#[tokio::test]
async fn the_step_up_of_an_account_with_a_second_factor_needs_a_code() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_UP_MS);
    let mut browser = alice.browser.clone();
    let password = json!({"password": PASSPHRASE});
    // The password alone is not enough: a field error, and no failure is booked for it.
    let missing = post(&app, STEP_UP, &browser.write_headers(), Some(&password)).await;
    let problem = missing.problem(422, "validation-failed");
    assert_eq!(problem["errors"][0]["pointer"], "/code");
    assert_eq!(problem["errors"][0]["code"], "missing_field");
    // A wrong code is refused (and is not rotated); so is the right code with a wrong password.
    let wrong_code = digits(&alice.secret, app.state.now_millis() + 10 * STEP_MS);
    let refused = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": wrong_code})),
    )
    .await;
    let problem = refused.problem(422, "validation-failed");
    assert_eq!(problem["errors"][0]["pointer"], "/code");
    assert!(refused.set_cookies().is_empty(), "no cookie is set");
    let right = now_digits(&app, &alice.secret);
    let wrong_password = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": "not the passphrase", "code": right})),
    )
    .await;
    wrong_password.assert_problem(422, "validation-failed");
    assert!(wrong_password.set_cookies().is_empty(), "no cookie is set");
    // The right pair steps up and rotates; the same code cannot step up again.
    let granted = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": right})),
    )
    .await;
    assert!(granted.json().get("recovery_codes_remaining").is_none());
    browser = rotated(&browser, &granted);
    let replay = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": right})),
    )
    .await;
    assert_eq!(replay.status.as_u16(), 422);
    assert!(replay.set_cookies().is_empty(), "no cookie is set");
    // A recovery code steps up too, once.
    app.clock.advance(STEP_UP_MS);
    let by_recovery = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": alice.codes[0]})),
    )
    .await;
    assert_eq!(by_recovery.json()["recovery_codes_remaining"], 9);
    browser = rotated(&browser, &by_recovery);
    app.clock.advance(STEP_UP_MS);
    let used_up = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": alice.codes[0]})),
    )
    .await;
    assert_eq!(used_up.status.as_u16(), 422);
}

#[tokio::test]
async fn switching_the_second_factor_off_ends_the_other_sessions_and_the_login_needs_no_code() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let other = app.session_for(alice.user.id);
    // A person cannot remove what is not there, and a stale session cannot remove anything.
    let removed = app
        .call(Method::DELETE, TOTP, &alice.browser.write_headers(), None)
        .await;
    assert_eq!(removed.status.as_u16(), 200, "{}", removed.text());
    // The session that did it has new tokens, the old ones are dead, the others have ended.
    let browser = rotated(&alice.browser, &removed);
    assert_eq!(removed.json(), json!({"csrf_token": browser.csrf.to_hex()}));
    assert_old_tokens_are_dead(&app, &alice.browser, &browser).await;
    assert_eq!(
        app.call(Method::GET, ACCOUNT_PATH, &other.read_headers(), None)
            .await
            .status
            .as_u16(),
        401
    );
    assert_session_works(&app, &browser).await;
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), 1);
    let nothing = app
        .call(Method::DELETE, TOTP, &browser.write_headers(), None)
        .await;
    nothing.assert_problem(404, "not-found");
    // Nothing to remove: nothing rotated.
    assert!(nothing.set_cookies().is_empty(), "no cookie is set");
    assert_session_works(&app, &browser).await;
    let state = app
        .call(Method::GET, STATE, &browser.read_headers(), None)
        .await;
    assert_eq!(
        state.json(),
        json!({
            "totp": "off", "passkeys": 0, "recovery_codes_remaining": 0, "failed_attempts": 0, "required": false,
        })
    );
    // Back to the password alone, and the old recovery codes are gone.
    assert_eq!(login(&app, "alice", PASSPHRASE).await.status.as_u16(), 200);
    assert!(
        app.audit_actions()
            .iter()
            .any(|action| action == "totp.disabled")
    );
    // It can be enrolled again from scratch.
    assert_eq!(
        post(&app, TOTP, &browser.write_headers(), None)
            .await
            .status
            .as_u16(),
        201
    );
}

#[tokio::test]
async fn abandoning_a_pending_enrolment_rotates_the_session_but_keeps_the_others() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    let other = app.session_for(user.id);
    assert_eq!(
        post(&app, TOTP, &browser.write_headers(), None)
            .await
            .status
            .as_u16(),
        201
    );
    let removed = app
        .call(Method::DELETE, TOTP, &browser.write_headers(), None)
        .await;
    let new = rotated(&browser, &removed);
    assert_old_tokens_are_dead(&app, &browser, &new).await;
    // The authenticator was never active: the other session lives on.
    assert_session_works(&app, &other).await;
    assert_eq!(app.db.session_count(user.id).unwrap(), 2);
}

#[tokio::test]
async fn an_account_without_a_second_factor_logs_in_as_before() {
    let app = TestApp::frozen(Policy::Production);
    let _alice = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let reply = login(&app, "alice", PASSPHRASE).await;
    assert_eq!(reply.status.as_u16(), 200);
    assert!(cookie(&reply, "__Host-stuffcloud-session").is_some());
    // A fresh login counts as a proof: a step-up route works at once.
    let browser = browser_of(&reply);
    let begun = app.call(Method::POST, TOTP, &browser, None).await;
    assert_eq!(begun.status.as_u16(), 201, "{}", begun.text());
    assert_eq!(
        reply.json()["session"]["step_up_expires_at"],
        "2025-11-19T00:05:00Z"
    );
}

#[tokio::test]
async fn the_second_factor_endpoints_need_a_session() {
    let app = TestApp::frozen(Policy::Production);
    for (method, path) in [
        (Method::GET, STATE),
        (Method::POST, TOTP),
        (Method::DELETE, TOTP),
        (Method::POST, CONFIRM),
        (Method::POST, RECOVERY),
        (Method::POST, STEP_UP),
    ] {
        let reply = app
            .call(method.clone(), path, &csrf_headers(), Some(&json!({})))
            .await;
        reply.assert_problem(401, "unauthenticated");
        assert!(reply.set_cookies().is_empty(), "{method} {path}");
    }
}

/// The second step from a client address.
async fn second_from(app: &TestApp, from: [u8; 4], challenge: &str, code: &str) -> Reply {
    app.send(request_from(
        Some(from),
        SECOND,
        &csrf_headers(),
        &json!({"challenge": challenge, "code": code}),
    ))
    .await
}

#[tokio::test]
async fn a_known_address_keeps_its_exemption_through_the_second_factor() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let home = [198, 51, 100, 7];
    // A complete login from home makes the address known, as without a second factor.
    let step = login_from(&app, home, "alice", PASSPHRASE).await;
    assert_eq!(step.status.as_u16(), 202, "{}", step.text());
    let challenge = step.json()["challenge"].as_str().unwrap().to_owned();
    let code = now_digits(&app, &alice.secret);
    assert_eq!(
        second_from(&app, home, &challenge, &code)
            .await
            .status
            .as_u16(),
        200
    );
    // Somebody guesses passwords for the account until its rule trips: another address is
    // refused now, even with the right password.
    for n in 0..11 {
        login_from(&app, [203, 0, 113, n], "alice", "guess")
            .await
            .assert_problem(401, "invalid-credentials");
    }
    login_from(&app, [192, 0, 2, 1], "alice", PASSPHRASE)
        .await
        .assert_problem(429, "too-many-requests");
    // Home is still let in under either name, in both steps.
    app.clock.advance(STEP_MS);
    for name in ["alice@example.com", "alice"] {
        let step = login_from(&app, home, name, PASSPHRASE).await;
        assert_eq!(step.status.as_u16(), 202, "{name}: {}", step.text());
        let challenge = step.json()["challenge"].as_str().unwrap().to_owned();
        let code = now_digits(&app, &alice.secret);
        let done = second_from(&app, home, &challenge, &code).await;
        assert_eq!(done.status.as_u16(), 200, "{name}: {}", done.text());
        app.clock.advance(STEP_MS);
    }
}

#[tokio::test]
async fn behind_an_unlisted_proxy_the_second_factor_makes_no_address_known() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let proxy = [172, 18, 0, 3];
    let step = login_from(&app, proxy, "alice", PASSPHRASE).await;
    let challenge = step.json()["challenge"].as_str().unwrap().to_owned();
    let code = now_digits(&app, &alice.secret);
    assert_eq!(
        second_from(&app, proxy, &challenge, &code)
            .await
            .status
            .as_u16(),
        200
    );
    assert_eq!(app.state.accounts().throttles().sizes()[3], 0);
}

// ---- wrong codes in a row (ADR 0020 addendum, #283) ----

/// The persistent count of wrong second factors of an account.
pub(crate) fn failed_attempts(app: &TestApp, user_id: i64) -> u32 {
    app.db
        .second_factor_status(user_id, app.state.now_millis())
        .unwrap()
        .failed_attempts
}

fn audited(app: &TestApp, action: &str) -> usize {
    app.audit_actions()
        .iter()
        .filter(|found| found.as_str() == action)
        .count()
}

#[tokio::test]
async fn every_wrong_code_is_counted_audited_and_measured_and_the_sixth_pauses_the_app() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let wrong = digits(&alice.secret, app.state.now_millis() + 10 * STEP_MS);
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    // Five wrong codes are free: each is the same 401 and an own audit event, counted for good.
    for n in 1..=5 {
        let challenge = challenge_of(&app, "alice").await;
        second(&app, &challenge, &wrong)
            .await
            .assert_problem(401, "invalid-credentials");
        assert_eq!(failed_attempts(&app, alice.user.id), n);
        assert_eq!(
            audited(&app, "login.second_factor_failed"),
            usize::try_from(n).unwrap()
        );
    }
    // The sixth is still checked, and now the app is paused for a minute: the right code is not
    // checked, the answer says why and when, and nothing more is counted.
    let challenge = challenge_of(&app, "alice").await;
    second(&app, &challenge, &wrong)
        .await
        .assert_problem(401, "invalid-credentials");
    assert_eq!(failed_attempts(&app, alice.user.id), 6);
    let right = now_digits(&app, &alice.secret);
    let paused = second(&app, &challenge, &right).await;
    let problem = paused.problem(429, "too-many-requests");
    assert_eq!(paused.header("retry-after"), Some("60"));
    assert_eq!(
        problem["detail"],
        "too many wrong codes in a row, so the authenticator app is paused (a recovery code still works); try again in 60 seconds"
    );
    assert!(paused.set_cookies().is_empty(), "no cookie is set");
    assert_eq!(failed_attempts(&app, alice.user.id), 6);
    assert_eq!(audited(&app, "login.second_factor_failed"), 6);
    // The wait counts down to the millisecond; the challenge outlives it.
    app.clock.advance(59_000);
    let still = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    still.assert_problem(429, "too-many-requests");
    assert_eq!(still.header("retry-after"), Some("1"));
    // The right code at the end of the wait is checked, accepted, and starts the count again.
    app.clock.advance(1000);
    let done = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    // The metrics tell "password right, code wrong" and "not checked" apart from wrong
    // passwords, and no code is in the audit log.
    let metrics = app.get("/metrics").await.text();
    assert!(
        metrics.contains("stuffcloud_auth_rejections_total{reason=\"second_factor_failed\"} 6"),
        "{metrics}"
    );
    assert!(
        metrics.contains("stuffcloud_auth_rejections_total{reason=\"second_factor_blocked\"} 2"),
        "{metrics}"
    );
    assert!(!metrics.contains("reason=\"login_failed\""), "{metrics}");
    assert!(!audit_text(&app).contains(&wrong));
}

#[tokio::test]
async fn the_wait_grows_with_every_wrong_code_and_a_recovery_code_is_never_held_back() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    // Seven wrong codes in a row: the wait after the seventh is two minutes (1, 2, 4, ...).
    wrong_codes_in_a_row(&app, alice.user.id, 7);
    let challenge = challenge_of(&app, "alice").await;
    let paused = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    paused.assert_problem(429, "too-many-requests");
    assert_eq!(paused.header("retry-after"), Some("120"));
    // A wrong recovery code is checked at once and counted (the app stays paused longer) ...
    second(&app, &challenge, STRANGER)
        .await
        .assert_problem(401, "invalid-credentials");
    assert_eq!(failed_attempts(&app, alice.user.id), 8);
    let longer = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    assert_eq!(longer.header("retry-after"), Some("240"));
    // ... and a right one logs in at the same moment and resets everything.
    let done = second(&app, &challenge, &alice.codes[4]).await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    let next = challenge_of(&app, "alice").await;
    let code = now_digits(&app, &alice.secret);
    assert_eq!(second(&app, &next, &code).await.status.as_u16(), 200);
}

#[tokio::test]
async fn twenty_wrong_codes_lock_the_app_until_a_recovery_code_and_time_does_not_help() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    wrong_codes_in_a_row(&app, alice.user.id, 19);
    // The wait after the 19th is the longest, six hours; at its end the 20th wrong code is
    // checked like the others and locks the app.
    app.clock.advance(6 * 3_600_000);
    let challenge = challenge_of(&app, "alice").await;
    second(
        &app,
        &challenge,
        &digits(&alice.secret, app.state.now_millis() + 10 * STEP_MS),
    )
    .await
    .assert_problem(401, "invalid-credentials");
    assert_eq!(failed_attempts(&app, alice.user.id), 20);
    assert_eq!(audited(&app, "second_factor.locked"), 1);
    // Locked: a right code is refused, with the way out in the answer, and no `Retry-After`.
    let locked = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    let problem = locked.problem(403, "second-factor-locked");
    assert_eq!(problem["title"], "Second factor locked");
    assert_eq!(
        problem["detail"],
        "too many wrong codes in a row, so the authenticator app is locked: use a recovery code, or ask the operator to reset the second factor"
    );
    assert_eq!(locked.header("retry-after"), None);
    assert!(locked.set_cookies().is_empty(), "no cookie is set");
    // Time does not unlock it, not even a year of it.
    app.clock.advance(365 * 24 * 3_600_000);
    let later = challenge_of(&app, "alice").await;
    second(&app, &later, &now_digits(&app, &alice.secret))
        .await
        .assert_problem(403, "second-factor-locked");
    assert_eq!(failed_attempts(&app, alice.user.id), 20);
    // Only the right recovery code does, and then the app works again.
    let done = second(&app, &later, &alice.codes[1]).await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    let again = challenge_of(&app, "alice").await;
    let code = now_digits(&app, &alice.secret);
    assert_eq!(second(&app, &again, &code).await.status.as_u16(), 200);
    let metrics = app.get("/metrics").await.text();
    assert!(
        metrics.contains("stuffcloud_auth_rejections_total{reason=\"second_factor_blocked\"} 2"),
        "{metrics}"
    );
}

#[tokio::test]
async fn the_count_is_per_account_and_a_right_password_alone_does_not_reset_it() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let bob = enrol(&app, "bob").await;
    app.clock.advance(STEP_MS);
    wrong_codes_in_a_row(&app, alice.user.id, 6);
    assert_eq!(failed_attempts(&app, bob.user.id), 0);
    // Bob is not held back by Alice's count.
    let theirs = challenge_of(&app, "bob").await;
    let code = now_digits(&app, &bob.secret);
    assert_eq!(second(&app, &theirs, &code).await.status.as_u16(), 200);
    // A right password and a new challenge change nothing for Alice, however often.
    for _ in 0..3 {
        let _challenge = challenge_of(&app, "alice").await;
    }
    assert_eq!(failed_attempts(&app, alice.user.id), 6);
    let challenge = challenge_of(&app, "alice").await;
    second(&app, &challenge, &now_digits(&app, &alice.secret))
        .await
        .assert_problem(429, "too-many-requests");
}

#[tokio::test]
async fn nobody_without_the_password_can_raise_the_count() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let right = now_digits(&app, &alice.secret);
    // Wrong passwords, a second step with a challenge that nobody issued, and a step-up with a
    // wrong password change nothing about the second factor of the account.
    for _ in 0..4 {
        login(&app, "alice", "not the passphrase")
            .await
            .assert_problem(401, "invalid-credentials");
    }
    for _ in 0..4 {
        second(&app, &"cd".repeat(32), &right)
            .await
            .assert_problem(401, "invalid-credentials");
    }
    let step_up = post(
        &app,
        STEP_UP,
        &alice.browser.write_headers(),
        Some(&json!({"password": "not the passphrase", "code": right})),
    )
    .await;
    step_up.assert_problem(422, "validation-failed");
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    assert_eq!(audited(&app, "login.second_factor_failed"), 0);
    assert_eq!(audited(&app, "step_up.second_factor_failed"), 0);
    // The code was not used up by any of it.
    let challenge = challenge_of(&app, "alice").await;
    assert_eq!(second(&app, &challenge, &right).await.status.as_u16(), 200);
}

#[tokio::test]
async fn the_step_up_counts_pauses_and_locks_like_the_login() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_UP_MS);
    let mut browser = alice.browser.clone();
    let wrong = digits(&alice.secret, app.state.now_millis() + 10 * STEP_MS);
    // A wrong code at the step-up is counted and audited under its own action, and the session
    // is not rotated.
    for n in 1..=6 {
        let refused = post(
            &app,
            STEP_UP,
            &browser.write_headers(),
            Some(&json!({"password": PASSPHRASE, "code": wrong})),
        )
        .await;
        refused.assert_problem(422, "validation-failed");
        assert!(refused.set_cookies().is_empty(), "no cookie is set");
        assert_eq!(failed_attempts(&app, alice.user.id), n);
    }
    assert_eq!(audited(&app, "step_up.second_factor_failed"), 6);
    assert_eq!(audited(&app, "login.second_factor_failed"), 0);
    // Paused: the right code is not checked and the session is not stepped up.
    let right = now_digits(&app, &alice.secret);
    let paused = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": right})),
    )
    .await;
    paused.assert_problem(429, "too-many-requests");
    assert_eq!(paused.header("retry-after"), Some("60"));
    assert!(paused.set_cookies().is_empty(), "no cookie is set");
    // A recovery code steps up at once and resets the count.
    let by_recovery = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": alice.codes[0]})),
    )
    .await;
    browser = rotated(&browser, &by_recovery);
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    // Locked: the code is refused for good (a recovery code is the way out again).
    wrong_codes_in_a_row(&app, alice.user.id, 20);
    app.clock.advance(STEP_UP_MS);
    let locked = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": now_digits(&app, &alice.secret)})),
    )
    .await;
    locked.assert_problem(403, "second-factor-locked");
    assert!(locked.set_cookies().is_empty(), "no cookie is set");
    let unlocked = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": alice.codes[1]})),
    )
    .await;
    let _browser = rotated(&browser, &unlocked);
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
}

// ---- hardening (ADR 0020 addendum, #284) ----

/// `GET /api/v1/account/second-factor` of a browser.
async fn state_of(app: &TestApp, browser: &Browser) -> Value {
    let reply = app
        .call(Method::GET, STATE, &browser.read_headers(), None)
        .await;
    assert_eq!(reply.status.as_u16(), 200, "{}", reply.text());
    reply.json()
}

/// Moves the clock by `total` milliseconds in steps of five minutes, and uses the session in
/// between so the idle timeout (10 minutes) does not end it.
async fn advance_keeping_alive(app: &TestApp, browser: &Browser, total: i64) {
    let mut left = total;
    while left > 0 {
        let step = left.min(5 * 60_000);
        app.clock.advance(step);
        left -= step;
        let _state = state_of(app, browser).await;
    }
}

#[tokio::test]
async fn the_state_shows_the_wrong_codes_in_a_row() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    // No wrong code: the count is 0 and there is no moment.
    let clean = state_of(&app, &alice.browser).await;
    assert_eq!(clean["failed_attempts"], 0);
    assert!(clean.get("last_failed_at").is_none(), "{clean}");
    // Three wrong codes at the second step: the count and the moment of the last one.
    wrong_codes_in_a_row(&app, alice.user.id, 2);
    app.clock.advance(STEP_MS);
    wrong_codes_in_a_row(&app, alice.user.id, 1);
    let shown = state_of(&app, &alice.browser).await;
    assert_eq!(shown["failed_attempts"], 3);
    assert_eq!(shown["last_failed_at"], "2025-11-19T00:01:00Z");
    assert_eq!(shown["totp"], "active");
    // Nothing else of the credential shows: no secret, no code, no hash.
    assert!(shown.get("secret").is_none() && shown.get("last_step").is_none());
    // A right code resets it, and the moment goes with it.
    let challenge = challenge_of(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let done = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    let reset = state_of(&app, &alice.browser).await;
    assert_eq!(reset["failed_attempts"], 0);
    assert!(reset.get("last_failed_at").is_none(), "{reset}");
}

#[tokio::test]
async fn a_pending_enrolment_is_confirmed_only_by_the_session_that_started_it() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let first = app.session_for(user.id);
    let other = app.session_for(user.id);
    let begun = post(&app, TOTP, &first.write_headers(), None).await;
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    let code = now_digits(&app, &secret);
    // Another session of the account has the right code and is refused, with the way out.
    let refused = post(
        &app,
        CONFIRM,
        &other.write_headers(),
        Some(&json!({"code": code})),
    )
    .await;
    let problem = refused.problem(409, "conflict");
    assert_eq!(
        problem["detail"],
        "the authenticator was started in another session; confirm it there, or start a new one in this session with POST /api/v1/account/totp"
    );
    assert!(refused.set_cookies().is_empty(), "no cookie is set");
    // Nothing changed: still pending, no codes, both sessions alive.
    assert_eq!(state_of(&app, &first).await["totp"], "pending");
    assert_eq!(app.db.session_count(user.id).unwrap(), 2);
    // The session that started it confirms.
    let confirmed = post(
        &app,
        CONFIRM,
        &first.write_headers(),
        Some(&json!({"code": code})),
    )
    .await;
    assert_eq!(confirmed.status.as_u16(), 200, "{}", confirmed.text());
    let _first = rotated(&first, &confirmed);
}

#[tokio::test]
async fn starting_in_another_session_moves_the_enrolment_to_it() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let first = app.session_for(user.id);
    let second_browser = app.session_for(user.id);
    let _early = post(&app, TOTP, &first.write_headers(), None).await;
    let begun = post(&app, TOTP, &second_browser.write_headers(), None).await;
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    let code = now_digits(&app, &secret);
    post(
        &app,
        CONFIRM,
        &first.write_headers(),
        Some(&json!({"code": code})),
    )
    .await
    .assert_problem(409, "conflict");
    let confirmed = post(
        &app,
        CONFIRM,
        &second_browser.write_headers(),
        Some(&json!({"code": code})),
    )
    .await;
    assert_eq!(confirmed.status.as_u16(), 200, "{}", confirmed.text());
}

#[tokio::test]
async fn a_pending_enrolment_expires_after_fifteen_minutes() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    let begun = post(&app, TOTP, &browser.write_headers(), None).await;
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    // One millisecond before the end the state still says pending ...
    advance_keeping_alive(&app, &browser, 15 * 60_000 - 1).await;
    assert_eq!(state_of(&app, &browser).await["totp"], "pending");
    // ... and on the millisecond it is none, and a confirmation says why.
    app.clock.advance(1);
    assert_eq!(state_of(&app, &browser).await["totp"], "off");
    let late = post(
        &app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": now_digits(&app, &secret)})),
    )
    .await;
    let problem = late.problem(409, "conflict");
    assert_eq!(
        problem["detail"],
        "the authenticator waited too long for its first code; start a new one with POST /api/v1/account/totp"
    );
    assert!(late.set_cookies().is_empty(), "no cookie is set");
    // A new start works (the session of the account is not fresh any more after 15 minutes: it
    // steps up first) and its secret confirms.
    let browser = {
        let stepped = post(
            &app,
            STEP_UP,
            &browser.write_headers(),
            Some(&json!({"password": PASSPHRASE})),
        )
        .await;
        rotated(&browser, &stepped)
    };
    let again = post(&app, TOTP, &browser.write_headers(), None).await;
    assert_eq!(again.status.as_u16(), 201, "{}", again.text());
    assert_eq!(again.json()["expires_at"], "2025-11-19T00:30:00Z");
    let fresh = Secret::parse(again.json()["secret"].as_str().unwrap()).unwrap();
    let confirmed = post(
        &app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": now_digits(&app, &fresh)})),
    )
    .await;
    assert_eq!(confirmed.status.as_u16(), 200, "{}", confirmed.text());
}

#[tokio::test]
async fn a_password_change_ends_a_pending_second_step() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    // A login that stopped at the challenge, with a code that somebody phished for it.
    let challenge = challenge_of(&app, "alice").await;
    let phished = now_digits(&app, &alice.secret);
    // The owner changes the password from the session of the enrolment.
    let changed = post(
        &app,
        PASSWORD,
        &alice.browser.write_headers(),
        Some(&json!({"current_password": PASSPHRASE, "new_password": "a brand new passphrase"})),
    )
    .await;
    assert!(changed.status.is_success(), "{}", changed.text());
    // The challenge is gone with the old password: the phished code finishes nothing, and it is
    // not even counted as a wrong code of the account.
    second(&app, &challenge, &phished)
        .await
        .assert_problem(401, "invalid-credentials");
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    assert_eq!(audited(&app, "login.second_factor_failed"), 0);
    // The new password gets a new challenge, and the code works there.
    let reply = login(&app, "alice", "a brand new passphrase").await;
    assert_eq!(reply.status.as_u16(), 202, "{}", reply.text());
    app.clock.advance(STEP_MS);
    let next = reply.json()["challenge"].as_str().unwrap().to_owned();
    let done = second(&app, &next, &now_digits(&app, &alice.secret)).await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
}

/// A second step that was not checked because the app is paused costs the client address one
/// failure (and the account none): after the free ones and one more the address waits, whatever
/// the challenge. A refund would have let it open write transactions without end.
#[tokio::test]
async fn unchecked_second_steps_are_throttled_by_client_address() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    // Six wrong codes: the app is paused for a minute and the address has booked none.
    wrong_codes_in_a_row(&app, alice.user.id, 6);
    let challenge = challenge_of(&app, "alice").await;
    let right = now_digits(&app, &alice.secret);
    // 21 unchecked second steps from one address (20 free failures and the one that makes the
    // next wait) are answered as paused; the one after is the throttle of the address.
    for n in 1..=21 {
        let paused = second(&app, &challenge, &right).await;
        assert_eq!(paused.status.as_u16(), 429, "{n}: {}", paused.text());
        // The pause of the app (a minute from the last wrong code), not the throttle.
        assert_eq!(paused.header("retry-after"), Some("60"), "{n}");
        // The account's count is not raised by any of them.
        assert_eq!(failed_attempts(&app, alice.user.id), 6);
    }
    let throttled = second(&app, &challenge, &right).await;
    throttled.assert_problem(429, "too-many-requests");
    assert_eq!(throttled.header("retry-after"), Some("1"));
    assert_eq!(failed_attempts(&app, alice.user.id), 6);
    // Another address is not affected: the app is paused for it, it is not throttled.
    let elsewhere = second_from(&app, [198, 51, 100, 7], &challenge, &right).await;
    elsewhere.assert_problem(429, "too-many-requests");
    assert_eq!(elsewhere.header("retry-after"), Some("60"));
}

// ---- the rolling cap (ADR 0020 addendum, #289) ----

/// A code that is wrong now: the one of a step ten steps away.
fn wrong_now(app: &TestApp, secret: &Secret) -> String {
    digits(secret, app.state.now_millis() + 10 * STEP_MS)
}

/// One wrong code at the second step of a fresh login, answered with the one `401`.
async fn wrong_second_step(app: &TestApp, secret: &Secret) {
    let challenge = challenge_of(app, "alice").await;
    second(app, &challenge, &wrong_now(app, secret))
        .await
        .assert_problem(401, "invalid-credentials");
}

/// A right code of the app at the second step of a fresh login, answered with the cap.
async fn assert_capped(app: &TestApp, alice: &Enrolled, seconds: u32) {
    let challenge = challenge_of(app, "alice").await;
    let capped = second(app, &challenge, &now_digits(app, &alice.secret)).await;
    let problem = capped.problem(429, "too-many-requests");
    assert_eq!(
        capped.header("retry-after"),
        Some(seconds.to_string().as_str())
    );
    let plural = if seconds == 1 { "" } else { "s" };
    assert_eq!(
        problem["detail"],
        format!(
            "too many wrong codes in the last 24 hours, so the authenticator app is paused (a recovery code still works); try again in {seconds} second{plural}"
        )
    );
    assert!(capped.set_cookies().is_empty(), "no cookie is set");
}

#[tokio::test]
async fn ten_wrong_codes_a_day_cap_the_app_whatever_the_owner_does_in_between() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let hours = |n: i64| n * 3_600_000;
    // Five wrong codes, two hours apart.
    for _ in 0..5 {
        app.clock.advance(hours(2));
        wrong_second_step(&app, &alice.secret).await;
    }
    assert_eq!(failed_attempts(&app, alice.user.id), 5);
    // The owner logs in with a right code: the count in a row starts again (as the throttles and
    // the rule of #283 want it) ...
    app.clock.advance(hours(2));
    let challenge = challenge_of(&app, "alice").await;
    let done = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    // ... but not the window: five more wrong codes are the tenth in 20 hours.
    for _ in 0..5 {
        app.clock.advance(hours(2));
        wrong_second_step(&app, &alice.secret).await;
    }
    assert_eq!(failed_attempts(&app, alice.user.id), 5);
    assert_eq!(audited(&app, "login.second_factor_failed"), 10);
    // The first wrong code was 20 hours ago: the app is capped for four more hours, with the one
    // problem type of a pause, whatever the right code says.
    assert_capped(&app, &alice, 14_400).await;
    // The count in a row did not move (nothing was checked), and no lock was written.
    assert_eq!(failed_attempts(&app, alice.user.id), 5);
    assert_eq!(audited(&app, "second_factor.locked"), 0);
    // A recovery code is never held back: it logs in, and resets the count in a row only.
    let challenge = challenge_of(&app, "alice").await;
    let by_recovery = second(&app, &challenge, &alice.codes[0]).await;
    assert_eq!(by_recovery.status.as_u16(), 200, "{}", by_recovery.text());
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    assert_capped(&app, &alice, 14_400).await;
    // The wait counts down to the second and ends when the first wrong code is a day old.
    app.clock.advance(14_399_000);
    assert_capped(&app, &alice, 1).await;
    app.clock.advance(1000);
    let challenge = challenge_of(&app, "alice").await;
    let open = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    assert_eq!(open.status.as_u16(), 200, "{}", open.text());
    // The metrics tell the guesses and the unchecked codes apart; no code is in the audit log.
    let metrics = app.get("/metrics").await.text();
    assert!(
        metrics.contains("stuffcloud_auth_rejections_total{reason=\"second_factor_failed\"} 10"),
        "{metrics}"
    );
    assert!(
        metrics.contains("stuffcloud_auth_rejections_total{reason=\"second_factor_blocked\"} 3"),
        "{metrics}"
    );
}

#[tokio::test]
async fn the_cap_holds_for_a_step_up_and_a_recovery_code_is_the_way_out() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_UP_MS);
    let now = app.state.now_millis();
    let hours = |n: i64| n * 3_600_000;
    // Ten wrong codes in the last 20 hours, two hours apart, written the way the second step
    // writes them (the throttles of the endpoints are tested elsewhere).
    for n in 0..10_u8 {
        let at = now - hours(20) + i64::from(n) * hours(2);
        let token = token_hash(&Token::from_bytes([n + 40; 32]));
        let wrong = SecondFactor::parse(&digits(&alice.secret, at + 10 * STEP_MS)).unwrap();
        let _outcome = app.second_step_in_db(alice.user.id, &token, &wrong, at);
    }
    assert_eq!(failed_attempts(&app, alice.user.id), 10);
    // A step-up with the right code is not checked: the first wrong code is 20 hours old.
    let mut browser = alice.browser.clone();
    let right = now_digits(&app, &alice.secret);
    let capped = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": right})),
    )
    .await;
    let problem = capped.problem(429, "too-many-requests");
    assert_eq!(capped.header("retry-after"), Some("14400"));
    assert!(
        problem["detail"]
            .as_str()
            .unwrap()
            .starts_with("too many wrong codes in the last 24 hours, "),
        "{problem}"
    );
    assert!(capped.set_cookies().is_empty(), "no cookie is set");
    assert_eq!(failed_attempts(&app, alice.user.id), 10);
    // A recovery code steps up at once.
    let by_recovery = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": alice.codes[0]})),
    )
    .await;
    browser = rotated(&browser, &by_recovery);
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    // The window is still full: the app stays capped for the same four hours.
    let again = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": now_digits(&app, &alice.secret)})),
    )
    .await;
    again.assert_problem(429, "too-many-requests");
    assert_eq!(again.header("retry-after"), Some("14400"));
}

// ---- the review of the second factor (#305, ADR 0020 addendum, ADR 0027) ----

/// A write of `browser` from a client address.
async fn write_from(
    app: &TestApp,
    from: [u8; 4],
    browser: &Browser,
    path: &str,
    body: &Value,
) -> Reply {
    app.send(request_from(
        Some(from),
        path,
        &browser.write_headers(),
        body,
    ))
    .await
}

/// Eleven failed logins for alice from eleven addresses, after which her account waits for
/// everybody who is not logged in. `typed` is a name of hers that nobody has failed with yet (the
/// typed names have counts of their own).
async fn strangers_trip_the_account_rule(app: &TestApp, typed: &str) {
    for n in 0..11 {
        let _refused = login_from(app, [203, 0, 113, n], typed, "guess").await;
    }
    login_from(app, [203, 0, 113, 200], typed, PASSPHRASE)
        .await
        .assert_problem(429, "too-many-requests");
}

#[tokio::test]
async fn failed_logins_of_strangers_never_hold_back_the_owners_session() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    // The owner is on the move: no address of hers is known for the account.
    let begun = write_from(&app, [192, 0, 2, 1], &browser, TOTP, &json!({})).await;
    assert_eq!(begun.status.as_u16(), 201, "{}", begun.text());
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    strangers_trip_the_account_rule(&app, "alice").await;
    let code = json!({"code": now_digits(&app, &secret)});
    let confirmed = write_from(&app, [192, 0, 2, 2], &browser, CONFIRM, &code).await;
    assert_eq!(confirmed.status.as_u16(), 200, "{}", confirmed.text());
    let recovery = confirmed.json()["codes"][0].clone();
    let browser = rotated(&browser, &confirmed);
    // The confirmation is no login and forgets nothing: the account still waits, the step-up
    // does not.
    let body = json!({"password": PASSPHRASE, "code": recovery});
    let stepped = write_from(&app, [192, 0, 2, 3], &browser, STEP_UP, &body).await;
    let browser = rotated(&browser, &stepped);
    // The same for the password change.
    strangers_trip_the_account_rule(&app, "alice@example.com").await;
    let body = json!({"current_password": PASSPHRASE, "new_password": "a brand new passphrase"});
    let changed = write_from(&app, [192, 0, 2, 4], &browser, PASSWORD, &body).await;
    assert_eq!(changed.status.as_u16(), 204, "{}", changed.text());
}

/// The other side: whoever holds a stolen session cannot guess the password without end, from
/// however many addresses, and the three routes share the one count.
#[tokio::test]
async fn a_stolen_session_gets_the_guesses_of_the_account_rule_and_no_more() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let home = [192, 0, 2, 1];
    // The owner's address is known for the account.
    assert_eq!(
        login_from(&app, home, "alice", PASSPHRASE)
            .await
            .status
            .as_u16(),
        200
    );
    let stolen = app.session_for(user.id);
    let begun = post(&app, TOTP, &stolen.write_headers(), None).await;
    assert_eq!(begun.status.as_u16(), 201);
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    for n in 0..5 {
        let body = json!({"password": format!("guess number {n}")});
        write_from(&app, [203, 0, 113, n], &stolen, STEP_UP, &body)
            .await
            .assert_problem(422, "validation-failed");
        let body = json!({"current_password": format!("guess number {n}"), "new_password": "a brand new passphrase"});
        write_from(&app, [198, 51, 100, n], &stolen, PASSWORD, &body)
            .await
            .assert_problem(422, "validation-failed");
    }
    let wrong = json!({"code": wrong_now(&app, &secret)});
    write_from(&app, [203, 0, 113, 50], &stolen, CONFIRM, &wrong)
        .await
        .assert_problem(422, "validation-failed");
    // Eleven were checked. The next one waits on every route and from every address, the known
    // one of the owner included, right or wrong.
    let password = json!({"password": PASSPHRASE});
    let change = json!({"current_password": PASSPHRASE, "new_password": "a brand new passphrase"});
    let code = json!({"code": now_digits(&app, &secret)});
    for from in [[203, 0, 113, 99], home] {
        for (path, body) in [(STEP_UP, &password), (PASSWORD, &change), (CONFIRM, &code)] {
            let waiting = write_from(&app, from, &stolen, path, body).await;
            waiting.assert_problem(429, "too-many-requests");
            assert_eq!(waiting.header("retry-after"), Some("1"), "{path}");
        }
    }
    // A backoff, not a lockout: after the wait the right password is checked.
    app.clock.advance(1000);
    let stepped = write_from(&app, home, &stolen, STEP_UP, &password).await;
    let _browser = rotated(&stolen, &stepped);
}

/// The rolling cap of #289 holds for a step-up from any number of sessions and addresses:
/// ten wrong codes in a day, then no code is checked.
#[tokio::test]
async fn wrong_codes_from_sessions_still_end_at_the_rolling_cap() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    for n in 0..10 {
        app.clock.advance(2 * 3_600_000);
        let browser = app.session_for(alice.user.id);
        let body = json!({"password": PASSPHRASE, "code": wrong_now(&app, &alice.secret)});
        write_from(&app, [203, 0, 113, n], &browser, STEP_UP, &body)
            .await
            .assert_problem(422, "validation-failed");
    }
    let browser = app.session_for(alice.user.id);
    let body = json!({"password": PASSPHRASE, "code": now_digits(&app, &alice.secret)});
    let capped = write_from(&app, [203, 0, 113, 99], &browser, STEP_UP, &body).await;
    let problem = capped.problem(429, "too-many-requests");
    // The first wrong code is 18 hours old.
    assert_eq!(capped.header("retry-after"), Some("21600"), "{problem}");
}

/// Makes the statements of the app that match `event` fail until [`repair`].
fn break_statement(app: &TestApp, event: &str) {
    app.sql(&format!(
        "CREATE TRIGGER injected BEFORE {event} BEGIN SELECT RAISE(ABORT, 'injected failure'); END;"
    ));
}

fn repair(app: &TestApp) {
    app.sql("DROP TRIGGER injected;");
}

/// #327: the password change books an error of the server as little as the other checks of the own
/// password do.
#[tokio::test]
async fn a_password_change_that_fails_in_the_server_counts_nothing() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    let body = json!({"current_password": PASSPHRASE, "new_password": "a brand new passphrase"});
    app.sql("ALTER TABLE credentials RENAME TO hidden;");
    let failed = post(&app, PASSWORD, &browser.write_headers(), Some(&body)).await;
    assert_eq!(failed.status.as_u16(), 500, "{}", failed.text());
    assert_eq!(app.state.accounts().throttles().sizes(), [0, 0, 0, 0, 0]);
    app.sql("ALTER TABLE hidden RENAME TO credentials;");
    // The write fails after the right password.
    break_statement(&app, "UPDATE ON credentials");
    let failed = post(&app, PASSWORD, &browser.write_headers(), Some(&body)).await;
    assert_eq!(failed.status.as_u16(), 500, "{}", failed.text());
    assert_eq!(app.state.accounts().throttles().sizes(), [0, 0, 0, 0, 0]);
    repair(&app);
    let changed = post(&app, PASSWORD, &browser.write_headers(), Some(&body)).await;
    assert_eq!(changed.status.as_u16(), 204, "{}", changed.text());
}

#[tokio::test]
async fn a_login_that_fails_in_the_server_uses_no_code_up_and_counts_nothing() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(STEP_MS);
    let by_code = challenge_of(&app, "alice").await;
    let by_recovery = challenge_of(&app, "alice").await;
    let attempts = [
        (by_code, now_digits(&app, &alice.secret)),
        (by_recovery, alice.codes[0].clone()),
    ];
    let before = app.state.accounts().throttles().sizes();
    break_statement(&app, "INSERT ON sessions");
    for (challenge, code) in &attempts {
        let failed = second(&app, challenge, code).await;
        assert_eq!(failed.status.as_u16(), 500, "{}", failed.text());
        assert!(failed.set_cookies().is_empty(), "no cookie is set");
        assert!(!failed.text().contains("injected"), "{}", failed.text());
    }
    repair(&app);
    assert_eq!(failed_attempts(&app, alice.user.id), 0);
    assert_eq!(app.state.accounts().throttles().sizes(), before);
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), 1);
    // The same requests, sent again, log in.
    for (challenge, code) in &attempts {
        let done = second(&app, challenge, code).await;
        assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    }
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), 3);
}

#[tokio::test]
async fn a_step_up_or_a_confirmation_that_fails_in_the_server_costs_nothing() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    let begun = post(&app, TOTP, &browser.write_headers(), None).await;
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    let code = json!({"code": now_digits(&app, &secret)});
    break_statement(&app, "UPDATE OF token_hash ON sessions");
    let failed = post(&app, CONFIRM, &browser.write_headers(), Some(&code)).await;
    assert_eq!(failed.status.as_u16(), 500, "{}", failed.text());
    assert_eq!(state_of(&app, &browser).await["totp"], "pending");
    repair(&app);
    let confirmed = post(&app, CONFIRM, &browser.write_headers(), Some(&code)).await;
    let recovery = confirmed.json()["codes"][0].clone();
    let browser = rotated(&browser, &confirmed);
    let body = json!({"password": PASSPHRASE, "code": recovery});
    break_statement(&app, "UPDATE OF token_hash ON sessions");
    let failed = post(&app, STEP_UP, &browser.write_headers(), Some(&body)).await;
    assert_eq!(failed.status.as_u16(), 500, "{}", failed.text());
    assert!(failed.set_cookies().is_empty(), "no cookie is set");
    repair(&app);
    // The session lives with its old tokens, nothing was counted, and the code is still good.
    let state = state_of(&app, &browser).await;
    assert_eq!(state["recovery_codes_remaining"], 10);
    assert_eq!(state["failed_attempts"], 0);
    assert_eq!(app.state.accounts().throttles().sizes(), [0, 0, 0, 0, 0]);
    let granted = post(&app, STEP_UP, &browser.write_headers(), Some(&body)).await;
    assert_eq!(granted.json()["recovery_codes_remaining"], 9);
    let _browser = rotated(&browser, &granted);
}

#[tokio::test]
async fn a_step_up_after_the_clock_was_set_back_answers_and_counts() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    // 50 seconds back: before the login of the session, and close enough for it to go on (#43).
    app.clock.advance(-50_000);
    post(&app, RECOVERY, &alice.browser.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
    let granted = post(
        &app,
        STEP_UP,
        &alice.browser.write_headers(),
        Some(&json!({"password": PASSPHRASE, "code": alice.codes[0]})),
    )
    .await;
    // Not a 500 after the commit: the new tokens arrive, and the session is fresh as the answer
    // says, to the millisecond.
    let browser = rotated(&alice.browser, &granted);
    assert_eq!(granted.json()["expires_at"], "2025-11-19T00:04:10Z");
    app.clock.advance(STEP_UP_MS - 1);
    let fresh = post(&app, RECOVERY, &browser.write_headers(), None).await;
    assert_eq!(fresh.status.as_u16(), 200, "{}", fresh.text());
    app.clock.advance(1);
    post(&app, RECOVERY, &browser.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
}

/// #43: a session whose login lies further ahead has an age that nobody knows. It is over for reads and writes,
/// and stays over when the time of its login comes; the person logs in again.
#[tokio::test]
async fn a_session_from_the_future_does_nothing() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let unused = app.session_for(alice.user.id);
    let ten_minutes = 10 * 60_000;
    app.clock.advance(-ten_minutes);
    post(&app, RECOVERY, &alice.browser.write_headers(), None)
        .await
        .assert_problem(401, "unauthenticated");
    // Nobody presents the other one; the purge finds it.
    let _purged = stuffcloud_app::maintenance::purge_once(&app.state).await;
    assert_eq!(app.db.session_count(alice.user.id).unwrap(), 0);
    app.clock.advance(ten_minutes);
    for browser in [&alice.browser, &unused] {
        let headers = browser.read_headers();
        let state = app.call(Method::GET, SESSION, &headers, None).await.json();
        assert_eq!(state["authenticated"], false, "{state}");
    }
    let expired = app
        .audit_actions()
        .iter()
        .filter(|action| *action == "session.expired")
        .count();
    assert_eq!(expired, 2);
    let challenge = challenge_of(&app, "alice").await;
    let entered = second(&app, &challenge, &alice.codes[0]).await;
    assert_eq!(entered.status.as_u16(), 200, "{}", entered.text());
}

/// #43: the right password of an account with a second factor leaves a row, whoever gave it, and a wrong one
/// does not. The answer is the same whether a row was written or not.
#[tokio::test]
async fn a_login_that_stops_at_the_second_step_leaves_a_trace() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let traces = || {
        let log = app.db.audit_log().unwrap().into_iter();
        log.filter(|entry| entry.action == "login.second_step_started")
            .map(|entry| (entry.actor, entry.key))
            .collect::<Vec<_>>()
    };
    login(&app, "alice", "a wrong passphrase")
        .await
        .assert_problem(401, "invalid-credentials");
    assert_eq!(traces(), []);
    let id = alice.user.id;
    let row = (Some(format!("user:{id}")), id.to_string());
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let reply = login(&app, "alice", PASSPHRASE).await;
        assert_eq!(reply.status.as_u16(), 202, "{}", reply.text());
        let mut body = reply.json();
        body["challenge"] = Value::Null;
        shapes.push(body);
        assert_eq!(traces(), std::slice::from_ref(&row));
    }
    assert_eq!(shapes[0], shapes[1]);
    app.clock.advance(60_000);
    let _challenge = challenge_of(&app, "alice").await;
    assert_eq!(traces().len(), 2);
}

/// Eleven wrong step-ups from a stolen session of `user`: the next one from any session waits.
async fn a_thief_trips_the_session_rule(app: &TestApp, user: &User) {
    let stolen = app.session_for(user.id);
    for n in 0..11 {
        let body = json!({"password": format!("guess number {n}")});
        write_from(app, [203, 0, 113, n], &stolen, STEP_UP, &body)
            .await
            .assert_problem(422, "validation-failed");
    }
}

/// #331: the owner throws the thief out and logs in again. The wait the thief caused is not hers.
#[tokio::test]
async fn ending_every_session_ends_the_wait_a_stolen_one_caused() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let home = [192, 0, 2, 1];
    let right = json!({"password": PASSPHRASE});
    for query in ["", "?revoke_tokens=true"] {
        a_thief_trips_the_session_rule(&app, &user).await;
        let owner = app.session_for(user.id);
        write_from(&app, home, &owner, STEP_UP, &right)
            .await
            .assert_problem(429, "too-many-requests");
        // The end of one session is no reason: the others may be the thief's.
        let ended = app
            .call(Method::DELETE, SESSION, &owner.write_headers(), None)
            .await;
        assert_eq!(ended.status.as_u16(), 204, "{}", ended.text());
        let owner = app.session_for(user.id);
        write_from(&app, home, &owner, STEP_UP, &right)
            .await
            .assert_problem(429, "too-many-requests");
        let path = format!("/api/v1/auth/sessions{query}");
        let ended = app
            .call(Method::DELETE, &path, &owner.write_headers(), None)
            .await;
        assert_eq!(ended.status.as_u16(), 200, "{}", ended.text());
        let owner = app.session_for(user.id);
        let stepped = write_from(&app, home, &owner, STEP_UP, &right).await;
        let _owner = rotated(&owner, &stepped);
    }
}

#[tokio::test]
async fn a_password_reset_ends_the_wait_a_stolen_session_caused() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let admin = app.login("root", Role::Admin);
    let home = [192, 0, 2, 1];
    a_thief_trips_the_session_rule(&app, &user).await;
    let link = post(
        &app,
        "/api/v1/admin/users/alice/password-reset",
        &admin.write_headers(),
        None,
    )
    .await;
    assert_eq!(link.status.as_u16(), 201, "{}", link.text());
    let redeem = |token: Value| json!({"token": token, "password": "a brand new passphrase"});
    let reset = "/api/v1/auth/password-reset";
    let right = json!({"password": "a brand new passphrase"});
    // A link that is none changes nothing.
    post(
        &app,
        reset,
        &csrf_headers(),
        Some(&redeem(json!("0".repeat(64)))),
    )
    .await
    .assert_problem(422, "validation-failed");
    let owner = app.session_for(user.id);
    write_from(
        &app,
        home,
        &owner,
        STEP_UP,
        &json!({"password": PASSPHRASE}),
    )
    .await
    .assert_problem(429, "too-many-requests");
    let redeemed = post(
        &app,
        reset,
        &csrf_headers(),
        Some(&redeem(link.json()["token"].clone())),
    )
    .await;
    assert_eq!(redeemed.status.as_u16(), 204, "{}", redeemed.text());
    let owner = app.session_for(user.id);
    let stepped = write_from(&app, home, &owner, STEP_UP, &right).await;
    let _owner = rotated(&owner, &stepped);
}

/// #331: a session that began while the clock ran a little ahead is not fresh now, and does not become
/// fresh when the time of its login comes round.
#[tokio::test]
async fn a_login_from_the_future_never_becomes_a_fresh_proof() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    app.clock.advance(-60_000);
    let headers = alice.browser.write_headers();
    let state = app.call(Method::GET, SESSION, &headers, None).await.json();
    assert_eq!(state["authenticated"], true, "{state}");
    assert!(state["step_up_expires_at"].is_null(), "{state}");
    // The time of the login, and a minute later.
    for minutes in [1, 1] {
        app.clock.advance(minutes * 60_000);
        post(&app, RECOVERY, &headers, None)
            .await
            .assert_problem(403, "step-up-required");
    }
}
