//! Which answers clear the session cookie (#308), checked as a browser applies the `Set-Cookie`
//! headers: in order, and a clear (`Max-Age=0`) deletes the cookie of that name whatever its
//! value.
//!
//! - a login, a registration and the second login step that present a stale cookie (expired,
//!   unknown or malformed) leave the new session in the browser: the answer sets the new cookie
//!   and never clears it after;
//! - with nothing to replace it, an expired or malformed cookie is still cleared, an unknown one
//!   (a well-formed token that names no session) is left alone;
//! - a request still in flight with the old token when the session is rotated (step-up,
//!   confirming or switching off the authenticator app) or replaced (a new login) does not
//!   delete the new cookie the browser stored in the meantime.

use std::collections::BTreeMap;

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::Role;
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::Secret;

use crate::accounts::{account, cookie, login};
use crate::common::{APP_ORIGIN, Browser, CSRF, Policy, Reply, TIMEOUTS, TestApp};
use crate::second_factor::{PASSPHRASE, STEP_MS, challenge_of, enrol, now_digits};

const SESSION_NAME: &str = "__Host-stuffcloud-session";
const CSRF_NAME: &str = "__Host-stuffcloud-csrf";
const CLEAR: &str = "__Host-stuffcloud-session=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0";

const LOGIN: &str = "/api/v1/auth/login";
const REGISTER: &str = "/api/v1/auth/register";
const SECOND: &str = "/api/v1/auth/login/second-factor";
const SESSION: &str = "/api/v1/auth/session";
const STEP_UP: &str = "/api/v1/auth/step-up";
const ACCOUNT: &str = "/api/v1/account";
const TOTP: &str = "/api/v1/account/totp";
const CONFIRM: &str = "/api/v1/account/totp/confirm";
const SIGNUP: &str = "/api/v1/settings/signup";

/// A browser's cookie jar: it applies the `Set-Cookie` headers of an answer in order, as a
/// browser does.
#[derive(Debug, Clone, Default)]
struct Jar(BTreeMap<String, String>);

impl Jar {
    /// A jar with these cookies.
    fn with(cookies: &[(&str, &str)]) -> Self {
        Self(
            cookies
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        )
    }

    /// The jar of a logged-in browser.
    fn of(browser: &Browser) -> Self {
        Self::with(&[
            (SESSION_NAME, browser.token.to_hex().as_str()),
            (CSRF_NAME, browser.csrf.to_hex().as_str()),
        ])
    }

    /// Applies every `Set-Cookie` of `reply`, first to last.
    fn apply(&mut self, reply: &Reply) {
        for set in reply.set_cookies() {
            let pair = set.split(';').next().unwrap();
            let (name, value) = pair.split_once('=').unwrap();
            if set
                .split(';')
                .any(|attribute| attribute.trim() == "Max-Age=0")
            {
                let _removed = self.0.remove(name);
            } else {
                let _previous = self.0.insert(name.to_owned(), value.to_owned());
            }
        }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// The headers of a write from this browser: origin, the CSRF header from the CSRF cookie
    /// (the app hands the same token out in its bodies) and every cookie.
    fn headers(&self) -> Vec<(String, String)> {
        let cookies: Vec<String> = self
            .0
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        vec![
            ("origin".to_owned(), APP_ORIGIN.to_owned()),
            (
                "x-csrf-token".to_owned(),
                self.get(CSRF_NAME).unwrap_or_default().to_owned(),
            ),
            ("cookie".to_owned(), cookies.join("; ")),
        ]
    }
}

/// The kinds of a session cookie that names no valid session.
#[derive(Debug, Clone, Copy)]
enum Stale {
    /// The session existed and has passed its idle timeout.
    Expired,
    /// A well-formed token that names no session.
    Unknown,
    /// Not a token at all.
    Malformed,
}

const STALE: [Stale; 3] = [Stale::Expired, Stale::Unknown, Stale::Malformed];

impl Stale {
    /// A new cookie value of this kind. An expired one is a session of `user_id` whose idle
    /// timeout the clock is moved past (every other session of the app expires with it).
    fn value(self, app: &TestApp, user_id: i64) -> String {
        match self {
            Self::Expired => {
                let stale = app.session_for(user_id);
                app.clock.advance(TIMEOUTS.idle_ms + 1);
                stale.token.to_hex()
            }
            Self::Unknown => Token::from_bytes([0x42; 32]).to_hex(),
            Self::Malformed => "not-a-token".to_owned(),
        }
    }

    /// Whether an answer that sets no session cookie clears this one.
    const fn cleared_alone(self) -> bool {
        match self {
            Self::Expired | Self::Malformed => true,
            Self::Unknown => false,
        }
    }

    /// A browser that holds a stale session cookie of this kind and the default CSRF cookie.
    fn jar(self, app: &TestApp, user_id: i64) -> Jar {
        let value = self.value(app, user_id);
        Jar::with(&[(SESSION_NAME, value.as_str()), (CSRF_NAME, CSRF)])
    }
}

/// Asserts that `reply` started a session and set exactly its two cookies, the session cookie
/// first and no clear after them; returns the new session token.
fn assert_sets_new_session(reply: &Reply, kind: Stale) -> String {
    let cookies = reply.set_cookies();
    assert_eq!(cookies.len(), 2, "{kind:?}: {cookies:?}");
    assert!(
        cookies[0].starts_with(&format!("{SESSION_NAME}=")) && !cookies[0].contains("Max-Age=0"),
        "{kind:?}: {cookies:?}"
    );
    assert!(
        cookies[1].starts_with(&format!("{CSRF_NAME}=")),
        "{kind:?}: {cookies:?}"
    );
    assert!(
        !cookies.contains(&CLEAR.to_owned()),
        "{kind:?}: {cookies:?}"
    );
    let token = cookie(reply, SESSION_NAME).unwrap();
    assert!(Token::parse(token.as_bytes()).is_ok(), "{kind:?}");
    token
}

/// Asserts that the jar holds the session `token` and that the session works with it.
async fn assert_logged_in(app: &TestApp, jar: &Jar, token: &str, case: &str) {
    assert_eq!(jar.get(SESSION_NAME), Some(token), "{case}");
    let read = app.call(Method::GET, ACCOUNT, &jar.headers(), None).await;
    assert_eq!(read.status.as_u16(), 200, "{case}: {}", read.text());
}

async fn post(app: &TestApp, path: &str, jar: &Jar, body: &Value) -> Reply {
    app.call(Method::POST, path, &jar.headers(), Some(body))
        .await
}

#[tokio::test]
async fn a_login_with_a_stale_cookie_keeps_the_new_session() {
    let app = TestApp::new(Policy::Production);
    let alice = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let right = json!({"login": "alice", "password": PASSPHRASE});
    for kind in STALE {
        let mut jar = kind.jar(&app, alice.id);
        let reply = post(&app, LOGIN, &jar, &right).await;
        assert_eq!(reply.status.as_u16(), 200, "{kind:?}: {}", reply.text());
        assert_eq!(reply.json()["authenticated"], true, "{kind:?}");
        let token = assert_sets_new_session(&reply, kind);
        jar.apply(&reply);
        assert_logged_in(&app, &jar, &token, &format!("{kind:?}")).await;
    }
}

#[tokio::test]
async fn a_failed_login_clears_an_expired_or_malformed_cookie_but_not_an_unknown_one() {
    let app = TestApp::new(Policy::Production);
    let alice = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let wrong = json!({"login": "alice", "password": "not the passphrase"});
    for kind in STALE {
        let mut jar = kind.jar(&app, alice.id);
        let stale = jar.get(SESSION_NAME).unwrap().to_owned();
        let reply = post(&app, LOGIN, &jar, &wrong).await;
        reply.assert_problem(401, "invalid-credentials");
        jar.apply(&reply);
        if kind.cleared_alone() {
            assert_eq!(reply.set_cookies(), [CLEAR], "{kind:?}");
            assert_eq!(jar.get(SESSION_NAME), None, "{kind:?}");
        } else {
            assert_eq!(reply.set_cookies(), Vec::<String>::new(), "{kind:?}");
            assert_eq!(jar.get(SESSION_NAME), Some(stale.as_str()), "{kind:?}");
        }
    }
}

#[tokio::test]
async fn a_registration_with_a_stale_cookie_keeps_the_new_session() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("admin", Role::Admin);
    let open = app
        .call(
            Method::PUT,
            SIGNUP,
            &admin.write_headers(),
            Some(&json!({"mode": "open"})),
        )
        .await;
    assert!(open.status.is_success(), "{}", open.text());
    let old = app.login("old", Role::User);
    for (kind, name) in STALE.into_iter().zip(["bob", "carol", "dave"]) {
        let mut jar = kind.jar(&app, old.session.user.id);
        let reply = post(
            &app,
            REGISTER,
            &jar,
            &json!({
                "login": name,
                "email": format!("{name}@example.com"),
                "password": format!("{name}'s own passphrase"),
            }),
        )
        .await;
        assert_eq!(reply.status.as_u16(), 201, "{kind:?}: {}", reply.text());
        assert_eq!(reply.json()["user"]["login"], name, "{kind:?}");
        let token = assert_sets_new_session(&reply, kind);
        jar.apply(&reply);
        assert_logged_in(&app, &jar, &token, &format!("{kind:?}")).await;
    }
}

#[tokio::test]
async fn the_second_login_step_with_a_stale_cookie_keeps_the_new_session() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    for kind in STALE {
        // Every round is a new code window: a code is accepted once.
        app.clock.advance(STEP_MS);
        let mut jar = kind.jar(&app, alice.user.id);
        let challenge = challenge_of(&app, "alice").await;
        let code = now_digits(&app, &alice.secret);
        let reply = post(
            &app,
            SECOND,
            &jar,
            &json!({"challenge": challenge, "code": code}),
        )
        .await;
        assert_eq!(reply.status.as_u16(), 200, "{kind:?}: {}", reply.text());
        assert_eq!(reply.json()["authenticated"], true, "{kind:?}");
        let token = assert_sets_new_session(&reply, kind);
        jar.apply(&reply);
        assert_logged_in(&app, &jar, &token, &format!("{kind:?}")).await;
    }
}

/// Requests the browser sent with the cookies of `old` before it stored the new ones, answered
/// after the answer that rotated or replaced the session: none of them sets or clears a cookie.
async fn in_flight(app: &TestApp, old: &Jar) -> Vec<Reply> {
    let mut replies = Vec::new();
    for (method, path, body) in [
        (Method::GET, SESSION, None),
        (Method::GET, ACCOUNT, None),
        (Method::POST, STEP_UP, Some(json!({"password": PASSPHRASE}))),
        (Method::DELETE, SESSION, None),
    ] {
        let reply = app
            .call(method.clone(), path, &old.headers(), body.as_ref())
            .await;
        assert!(
            reply.set_cookies().is_empty(),
            "{method} {path}: {:?}",
            reply.set_cookies()
        );
        replies.push(reply);
    }
    replies[1].assert_problem(401, "unauthenticated");
    replies
}

/// The browser that sent `old`'s requests in flight while `fresh` rotated or replaced the
/// session: it applies `fresh` first and the answers in flight after it, and is still logged in
/// with the new token.
async fn assert_survives_the_race(app: &TestApp, old: &Jar, fresh: &Reply, case: &str) {
    assert_eq!(fresh.status.as_u16(), 200, "{case}: {}", fresh.text());
    let token = cookie(fresh, SESSION_NAME).unwrap();
    assert_ne!(Some(token.as_str()), old.get(SESSION_NAME), "{case}");
    let mut jar = old.clone();
    jar.apply(fresh);
    for reply in in_flight(app, old).await {
        jar.apply(&reply);
    }
    assert_logged_in(app, &jar, &token, case).await;
}

#[tokio::test]
async fn a_request_in_flight_does_not_undo_a_step_up() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let old = Jar::of(&app.session_for(user.id));
    let granted = post(&app, STEP_UP, &old, &json!({"password": PASSPHRASE})).await;
    assert_survives_the_race(&app, &old, &granted, "step-up").await;
}

#[tokio::test]
async fn a_request_in_flight_does_not_undo_confirming_the_authenticator() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let old = Jar::of(&app.session_for(user.id));
    let begun = app.call(Method::POST, TOTP, &old.headers(), None).await;
    assert_eq!(begun.status.as_u16(), 201, "{}", begun.text());
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    let confirmed = post(
        &app,
        CONFIRM,
        &old,
        &json!({"code": now_digits(&app, &secret)}),
    )
    .await;
    assert_survives_the_race(&app, &old, &confirmed, "confirm").await;
}

#[tokio::test]
async fn a_request_in_flight_does_not_undo_switching_the_authenticator_off() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let old = Jar::of(&alice.browser);
    let removed = app.call(Method::DELETE, TOTP, &old.headers(), None).await;
    assert_survives_the_race(&app, &old, &removed, "switch off").await;
}

#[tokio::test]
async fn a_request_in_flight_does_not_undo_a_new_login() {
    let app = TestApp::new(Policy::Production);
    let _alice = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let first = login(&app, "alice", PASSPHRASE).await;
    assert_eq!(first.status.as_u16(), 200, "{}", first.text());
    let mut old = Jar::with(&[(CSRF_NAME, CSRF)]);
    old.apply(&first);
    // Logging in again from the same browser replaces its session (no fixation) ...
    let again = post(
        &app,
        LOGIN,
        &old,
        &json!({"login": "alice", "password": PASSPHRASE}),
    )
    .await;
    let _token = assert_sets_new_session(&again, Stale::Unknown);
    // ... so the old token names no session any more, and its requests in flight leave the new
    // cookie alone.
    assert_survives_the_race(&app, &old, &again, "new login").await;
}
