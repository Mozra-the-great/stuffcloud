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
//! - the audit log and the answers hold no secret, code or hash.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::second_factor::STEP_UP_MS;
use stuffcloud_core::totp::{Secret, code_at, step_at};
use stuffcloud_db::User;

use crate::accounts::{account, browser_of, cookie, login, login_from, request_from};
use crate::common::{Browser, EPOCH, Policy, Reply, TestApp, csrf_headers};
use stuffcloud_core::session::Role;

const TOTP: &str = "/api/v1/account/totp";
const CONFIRM: &str = "/api/v1/account/totp/confirm";
const STATE: &str = "/api/v1/account/second-factor";
const RECOVERY: &str = "/api/v1/account/recovery-codes";
const SECOND: &str = "/api/v1/auth/login/second-factor";
const STEP_UP: &str = "/api/v1/auth/step-up";
const PASSWORD: &str = "/api/v1/account/password";
const SESSION: &str = "/api/v1/auth/session";

const PASSPHRASE: &str = "alice's long passphrase";
const STEP_MS: i64 = 30_000;

/// The six digits the authenticator app shows at `at` (Unix milliseconds).
fn digits(secret: &Secret, at: i64) -> String {
    let step = u64::try_from(step_at(at / 1000)).unwrap();
    format!("{:06}", code_at(secret, step).value())
}

/// The code of the clock's current time.
fn now_digits(app: &TestApp, secret: &Secret) -> String {
    digits(secret, app.state.now_millis())
}

async fn post(
    app: &TestApp,
    path: &str,
    headers: &[(String, String)],
    body: Option<&Value>,
) -> Reply {
    app.call(Method::POST, path, headers, body).await
}

/// An account with a password, a fresh session of it, and the second factor enrolled: the
/// secret and the recovery codes that were shown. The code of the confirmation is used up.
struct Enrolled {
    user: User,
    browser: Browser,
    secret: Secret,
    codes: Vec<String>,
}

async fn enrol(app: &TestApp, name: &str) -> Enrolled {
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
    Enrolled {
        user,
        browser,
        secret,
        codes,
    }
}

/// The password step of an account: the challenge it answers with.
async fn challenge_of(app: &TestApp, name: &str) -> String {
    let reply = login(app, name, PASSPHRASE).await;
    assert_eq!(reply.status.as_u16(), 202, "{}", reply.text());
    reply.json()["challenge"].as_str().unwrap().to_owned()
}

async fn second(app: &TestApp, challenge: &str, code: &str) -> Reply {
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
        json!({"totp": "off", "recovery_codes_remaining": 0})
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
        json!({"totp": "pending", "recovery_codes_remaining": 0})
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
    for code in &codes {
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
    assert!(used.set_cookies().is_empty());
    // Half a minute later the next code works and starts a session like the password login.
    app.clock.advance(STEP_MS);
    let code = now_digits(&app, &alice.secret);
    let done = second(&app, &challenge, &code).await;
    assert_eq!(done.status.as_u16(), 200, "{}", done.text());
    assert_eq!(done.json()["authenticated"], true);
    assert_eq!(done.json()["user"]["login"], "alice");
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
        assert!(reply.set_cookies().is_empty());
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
    let wrong = digits(&alice.secret, app.state.now_millis() + 10 * STEP_MS);
    let right = now_digits(&app, &alice.secret);
    // The account's 10 free failures and the one check after them: three challenges of five.
    let challenges = [
        challenge_of(&app, "alice").await,
        challenge_of(&app, "alice").await,
        challenge_of(&app, "alice").await,
    ];
    for challenge in &challenges[..2] {
        for _ in 0..5 {
            second(&app, challenge, &wrong)
                .await
                .assert_problem(401, "invalid-credentials");
        }
    }
    // Failure number 11 is checked; the next attempt waits, whatever the code.
    second(&app, &challenges[2], &wrong)
        .await
        .assert_problem(401, "invalid-credentials");
    let waiting = second(&app, &challenges[2], &right).await;
    let problem = waiting.problem(429, "too-many-requests");
    assert_eq!(waiting.header("retry-after"), Some("1"), "{problem}");
    // The password step counts the same account: it is refused as a wrong password now.
    let blocked = login(&app, "alice", PASSPHRASE).await;
    blocked.assert_problem(401, "invalid-credentials");
    // After the wait the right code is checked, and a success forgets the failures.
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
            "this needs a recent confirmation of your password: POST /api/v1/auth/step-up first (account:write (step-up))",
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
    let granted = post(
        &app,
        STEP_UP,
        &browser.write_headers(),
        Some(&json!({"password": PASSPHRASE})),
    )
    .await;
    assert_eq!(granted.status.as_u16(), 200, "{}", granted.text());
    assert_eq!(
        granted.json(),
        json!({"expires_at": "2025-11-19T00:10:00Z"})
    );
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
    let headers = alice.browser.write_headers();
    let password = json!({"password": PASSPHRASE});
    // The password alone is not enough: a field error, and no failure is booked for it.
    let missing = post(&app, STEP_UP, &headers, Some(&password)).await;
    let problem = missing.problem(422, "validation-failed");
    assert_eq!(problem["errors"][0]["pointer"], "/code");
    assert_eq!(problem["errors"][0]["code"], "missing_field");
    // A wrong code is refused; so is the right code with a wrong password.
    let wrong_code = digits(&alice.secret, app.state.now_millis() + 10 * STEP_MS);
    let refused = post(
        &app,
        STEP_UP,
        &headers,
        Some(&json!({"password": PASSPHRASE, "code": wrong_code})),
    )
    .await;
    let problem = refused.problem(422, "validation-failed");
    assert_eq!(problem["errors"][0]["pointer"], "/code");
    let right = now_digits(&app, &alice.secret);
    post(
        &app,
        STEP_UP,
        &headers,
        Some(&json!({"password": "not the passphrase", "code": right})),
    )
    .await
    .assert_problem(422, "validation-failed");
    // The right pair steps up; the same code cannot step up again.
    let granted = post(
        &app,
        STEP_UP,
        &headers,
        Some(&json!({"password": PASSPHRASE, "code": right})),
    )
    .await;
    assert_eq!(granted.status.as_u16(), 200, "{}", granted.text());
    let replay = post(
        &app,
        STEP_UP,
        &headers,
        Some(&json!({"password": PASSPHRASE, "code": right})),
    )
    .await;
    assert_eq!(replay.status.as_u16(), 422);
    // A recovery code steps up too, once.
    app.clock.advance(STEP_UP_MS);
    let by_recovery = post(
        &app,
        STEP_UP,
        &headers,
        Some(&json!({"password": PASSPHRASE, "code": alice.codes[0]})),
    )
    .await;
    assert_eq!(by_recovery.status.as_u16(), 200, "{}", by_recovery.text());
    app.clock.advance(STEP_UP_MS);
    let used_up = post(
        &app,
        STEP_UP,
        &headers,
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
    assert_eq!(removed.status.as_u16(), 204, "{}", removed.text());
    assert_eq!(
        app.call(Method::GET, ACCOUNT_PATH, &other.read_headers(), None)
            .await
            .status
            .as_u16(),
        401
    );
    assert_eq!(
        app.call(
            Method::GET,
            ACCOUNT_PATH,
            &alice.browser.read_headers(),
            None
        )
        .await
        .status
        .as_u16(),
        200
    );
    app.call(Method::DELETE, TOTP, &alice.browser.write_headers(), None)
        .await
        .assert_problem(404, "not-found");
    let state = app
        .call(Method::GET, STATE, &alice.browser.read_headers(), None)
        .await;
    assert_eq!(
        state.json(),
        json!({"totp": "off", "recovery_codes_remaining": 0})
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
        post(&app, TOTP, &alice.browser.write_headers(), None)
            .await
            .status
            .as_u16(),
        201
    );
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
        .assert_problem(401, "invalid-credentials");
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
