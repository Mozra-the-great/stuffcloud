//! The optional mailer (A-10, acceptance criteria of #40):
//!
//! - with SMTP unset the app runs fully: `GET /features` says `mail: false`, asking for a reset
//!   link by e-mail is `409 mail-not-configured` for every account alike, and the admin's reset
//!   link still works;
//! - with it set, the password reset mail arrives at the transport with a link that redeems
//!   once, in German or English, to the address stored for the account and no other, after an
//!   answer that is the same for every login name or address;
//! - the throttles (per client address, one token per account and cool-down) and the full queue
//!   answer 429; retries and the end of the schedule are counted; a request never voids a valid
//!   link of an admin or of the operator's command line (#307);
//! - the `smtp` settings group follows the conventions of every settings group, takes the
//!   password as a reference (or a write-only value: `secrets.rs`) and refuses what could leak or inject.

use std::time::Duration;

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::state::Clock as _;
use stuffcloud_core::account::{Email, Login};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::token::Token;
use stuffcloud_db::{NewAccount, Registration, User, token_hash};
use stuffcloud_mail::{FailureKind, Outgoing, SendError};

use crate::common::{
    APP_ORIGIN, Browser, EPOCH, Policy, Reply, SMTP_PASSWORD, TestApp, bearer, csrf_headers,
};

pub(crate) const FEATURES: &str = "/api/v1/features";
pub(crate) const REQUEST: &str = "/api/v1/auth/password-reset/request";
const REDEEM: &str = "/api/v1/auth/password-reset";
const LOGIN: &str = "/api/v1/auth/login";
pub(crate) const SMTP: &str = "/api/v1/settings/smtp";
pub(crate) const METRICS: &str = "/metrics";

/// The whole answer of `GET /features`; the test apps have the default password policy.
pub(crate) fn features_body(mail: bool) -> Value {
    json!({"mail": mail, "password_min_length": 12, "passkeys": true, "retention": retention()})
}

/// The periods of the test apps (`common`).
pub(crate) fn retention() -> Value {
    json!({"audit_log_days": 365, "session_idle_minutes": 10, "session_max_minutes": 60})
}

pub(crate) fn smtp_body() -> Value {
    json!({
        "host": "smtp.example.com",
        "port": 587,
        "security": "starttls",
        "username": "stuffcloud",
        "password": {"ref": "STUFFCLOUD_SECRET_SMTP"},
        "from": "noreply@example.com",
        "from_name": "stuffcloud"
    })
}

pub(crate) async fn account(app: &TestApp, login: &str, email: Option<&str>, role: Role) -> User {
    let hash = app
        .state
        .accounts()
        .passwords()
        .hash("an old passphrase")
        .await
        .unwrap();
    let login = Login::parse(login).unwrap();
    let email = email.map(|text| Email::parse(text).unwrap());
    match app
        .db
        .register(
            &NewAccount {
                login: &login,
                email: email.as_ref(),
                role,
                password_hash: &hash,
            },
            None,
            EPOCH,
        )
        .unwrap()
    {
        Registration::Created(user) => user,
        other => panic!("{other:?}"),
    }
}

pub(crate) async fn admin(app: &TestApp) -> Browser {
    let admin = account(app, "admin", Some("admin@example.com"), Role::Admin).await;
    app.session_for(admin.id)
}

/// Sets mail up through the API, as an admin would.
pub(crate) async fn configure(app: &TestApp, admin: &Browser) {
    let reply = app
        .call(
            Method::PUT,
            SMTP,
            &admin.write_headers(),
            Some(&smtp_body()),
        )
        .await;
    assert_eq!(reply.status, 201, "{}", reply.text());
}

/// Asks from the client address `from`: one address may ask only so often.
async fn ask_from(app: &TestApp, from: [u8; 4], login: &str) -> Reply {
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri(REQUEST)
        .header("content-type", "application/json");
    for (name, value) in csrf_headers() {
        builder = builder.header(name, value);
    }
    let mut request = builder
        .body(Body::from(json!({"login": login}).to_string()))
        .unwrap();
    let _previous = request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((from, 40000))));
    app.send(request).await
}

pub(crate) async fn ask(app: &TestApp, login: &str) -> Reply {
    app.call(
        Method::POST,
        REQUEST,
        &csrf_headers(),
        Some(&json!({"login": login})),
    )
    .await
}

/// Waits (at most two seconds) until `done` holds.
pub(crate) async fn until(mut done: impl FnMut() -> bool) {
    for _ in 0..400 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the condition never held");
}

/// Gives the worker time to do what it would do after an answer: for the checks that something
/// does not happen.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

pub(crate) fn token_of(text: &str) -> String {
    let (_, rest) = text.split_once("/password-reset#token=").unwrap();
    rest.lines().next().unwrap().to_owned()
}

/// The mails with a reset link. The owner of an account also gets notices about changes of it, whenever the worker
/// finds them (ADR 0040), so a test that makes such a change cannot count all mails.
fn reset_mails(app: &TestApp) -> Vec<Outgoing> {
    let mut mails = app.mail.sent();
    mails.retain(|mail| mail.text.contains("/password-reset#token="));
    mails
}

async fn metrics(app: &TestApp) -> String {
    app.get(METRICS).await.text()
}

#[tokio::test]
async fn without_smtp_the_app_runs_and_says_why_there_is_no_mail() {
    let app = TestApp::with_mail(Policy::Production);
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let features = app.get(FEATURES).await;
    assert_eq!(features.status, 200);
    assert_eq!(features.json(), features_body(false));
    // The same answer for an account, an unknown name and rubbish: it depends on the instance only.
    let answers: Vec<Value> = [
        ask(&app, "alice").await,
        ask(&app, "nobody").await,
        ask(&app, "alice@example.org").await,
        ask(&app, "not a login!").await,
    ]
    .into_iter()
    .map(|reply| reply.problem(409, "mail-not-configured"))
    .collect();
    assert!(answers.iter().all(|answer| answer == &answers[0]));
    assert_eq!(
        answers[0]["detail"],
        "this instance sends no mail: ask an administrator for a reset link"
    );
    settle().await;
    assert_eq!(app.mail.attempts(), 0);
    // The admin's way still works.
    let admin = admin(&app).await;
    let link = app
        .call(
            Method::POST,
            "/api/v1/admin/users/alice/password-reset",
            &admin.write_headers(),
            None,
        )
        .await;
    assert_eq!(link.status, 201, "{}", link.text());
    // No token was issued by the requests.
    assert!(
        !app.audit_actions()
            .contains(&"password.reset_requested".to_owned())
    );
}

#[tokio::test]
async fn the_features_follow_the_settings() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    assert_eq!(app.get(FEATURES).await.json(), features_body(false));
    configure(&app, &admin).await;
    let features = app.get(FEATURES).await;
    assert_eq!(features.status, 200);
    assert_eq!(features.json(), features_body(true));
    let deleted = app
        .call(Method::DELETE, SMTP, &admin.write_headers(), None)
        .await;
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    assert_eq!(app.get(FEATURES).await.json(), features_body(false));
}

/// Regression of #320: a leaked token with `admin:settings:write` pointed the `smtp` group at a
/// server of its own, asked for the reset mail of a person and redeemed the link: a lasting
/// session of a person from a token. Every write of the group needs a browser session that just
/// proved the password (ADR 0026), so the mail still goes to the operator's server. So does the notice to
/// the admin about the token, which goes out first (#487).
#[tokio::test]
async fn a_token_cannot_redirect_reset_mail() {
    let app = TestApp::with_notices(Policy::Production);
    let admin = admin(&app).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    configure(&app, &admin).await;
    let leaked = app.token_for(
        admin.session.user.id,
        "ops",
        &["admin:settings:write", "admin:settings:read"],
        None,
    );
    until(|| app.mail.sent().len() == 1).await;
    let token = [bearer(&leaked)];
    let mut rogue = smtp_body();
    rogue["host"] = json!("mail.attacker.test");
    rogue["port"] = json!(25);
    rogue["security"] = json!("none");
    rogue["username"] = Value::Null;
    rogue["password"] = Value::Null;
    // Neither a change nor a removal, not even as a dry run, whatever the token's scopes.
    for path in [SMTP.to_owned(), format!("{SMTP}?dry_run=true")] {
        app.call(Method::PUT, &path, &token, Some(&rogue))
            .await
            .assert_problem(403, "forbidden");
        app.call(Method::DELETE, &path, &token, None)
            .await
            .assert_problem(403, "forbidden");
    }
    // The token still reads the group: reading turns nobody into a session.
    let read = app.call(Method::GET, SMTP, &token, None).await;
    assert_eq!(read.status, 200, "{}", read.text());
    assert_eq!(read.json()["host"], "smtp.example.com");
    // Six minutes after its login the admin's session steps up first, and changes nothing.
    app.clock.advance(6 * 60_000);
    app.call(Method::PUT, SMTP, &admin.write_headers(), Some(&rogue))
        .await
        .assert_problem(403, "step-up-required");
    app.call(Method::DELETE, SMTP, &admin.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
    let stored = app.db.get("settings", "smtp").unwrap().unwrap().body;
    assert!(stored.contains("smtp.example.com"), "{stored}");
    assert!(!stored.contains("attacker"), "{stored}");
    // The reset mail goes to the operator's server, as configured by the session.
    assert_eq!(ask(&app, "alice").await.status, 202);
    until(|| app.mail.sent().len() == 2).await;
    let sent = app.mail.sent();
    assert_eq!(sent[0].to.as_str(), "admin@example.com");
    assert!(sent[0].subject.contains("an API token was created"));
    assert_eq!(sent[1].to.as_str(), "alice@example.org");
    assert_eq!(reset_mails(&app), sent[1..]);
    // Nor was any other server tried.
    assert_eq!(app.mail.attempts(), 2);
    let servers = app.mail.servers();
    let hosts: Vec<&str> = servers.iter().map(|server| server.host.as_str()).collect();
    assert_eq!(hosts, ["smtp.example.com"; 2]);
}

#[tokio::test]
async fn a_reset_mail_arrives_with_a_link_that_works_once() {
    let app = TestApp::with_notices(Policy::Production);
    let admin = admin(&app).await;
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    configure(&app, &admin).await;
    let answer = app
        .call(
            Method::POST,
            REQUEST,
            &csrf_headers(),
            Some(&json!({"login": "alice"})),
        )
        .await;
    assert_eq!(answer.status, 202, "{}", answer.text());
    assert_eq!(answer.body, Vec::<u8>::new());
    until(|| app.mail.sent().len() == 1).await;
    let mail = app.mail.sent().remove(0);
    assert_eq!(mail.to.as_str(), "alice@example.org");
    assert_eq!(mail.from.as_str(), "noreply@example.com");
    assert_eq!(mail.from_name.as_deref(), Some("stuffcloud"));
    assert_eq!(mail.subject, "stuffcloud: reset your password");
    assert!(mail.text.starts_with("Hello alice,"), "{}", mail.text);
    assert!(mail.text.contains("within 60 minutes"), "{}", mail.text);
    assert!(mail.text.contains(APP_ORIGIN));
    // The server the app talked to, with the password from the deployment configuration.
    let server = app.mail.servers().remove(0);
    assert_eq!(server.host, "smtp.example.com");
    assert_eq!(server.port, 587);
    assert_eq!(
        server.security,
        stuffcloud_core::smtp::SmtpSecurity::Starttls
    );
    let login = server.login.unwrap();
    assert_eq!(login.username, "stuffcloud");
    assert_eq!(login.password.expose(), SMTP_PASSWORD);
    until_metric(&app, "stuffcloud_mail_deliveries_total{result=\"sent\"} 1").await;
    // The link redeems once.
    let token = token_of(&mail.text);
    assert_eq!(token.len(), 64);
    let session = app.session_for(alice.id);
    let redeemed = app
        .call(
            Method::POST,
            REDEEM,
            &csrf_headers(),
            Some(&json!({"token": token, "password": "a brand new passphrase"})),
        )
        .await;
    assert_eq!(redeemed.status, 204, "{}", redeemed.text());
    // Every session of the account ended, the new password works, the old one does not.
    let account = app
        .call(
            Method::GET,
            "/api/v1/account",
            &session.read_headers(),
            None,
        )
        .await;
    assert_eq!(account.status, 401);
    let again = app
        .call(
            Method::POST,
            REDEEM,
            &csrf_headers(),
            Some(&json!({"token": token, "password": "yet another passphrase"})),
        )
        .await;
    again.assert_problem(422, "validation-failed");
    for (attempt, status) in [("a brand new passphrase", 200), ("an old passphrase", 401)] {
        let login = app
            .call(
                Method::POST,
                LOGIN,
                &csrf_headers(),
                Some(&json!({"login": "alice", "password": attempt})),
            )
            .await;
        assert_eq!(login.status, status, "{attempt}");
    }
    // No second link, only the notice that the password was reset.
    until(|| app.mail.sent().len() == 2).await;
    assert!(app.mail.sent()[1].subject.contains("password was reset"));
    assert_eq!(reset_mails(&app).len(), 1);
    // Audited by id, with no actor, and nothing personal in it.
    let rows = app.db.audit_log().unwrap();
    let requested = rows
        .iter()
        .find(|row| row.action == "password.reset_requested")
        .unwrap();
    assert_eq!(requested.actor, None);
    assert_eq!(requested.key, alice.id.to_string());
    for row in &rows {
        for text in [Some(&row.action), row.actor.as_ref(), Some(&row.key)]
            .into_iter()
            .flatten()
        {
            assert!(!text.contains("alice") && !text.contains(&token));
        }
    }
}

#[tokio::test]
async fn the_language_and_the_address_are_the_ones_asked_for_and_stored() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let _bob = account(&app, "bob", Some("bob@example.net"), Role::User).await;
    configure(&app, &admin).await;
    // By address, in capitals and with spaces around, in German.
    let reply = app
        .call(
            Method::POST,
            REQUEST,
            &csrf_headers(),
            Some(&json!({"login": "  Alice@Example.ORG ", "language": "de"})),
        )
        .await;
    assert_eq!(reply.status, 202);
    until(|| app.mail.sent().len() == 1).await;
    let mail = app.mail.sent().remove(0);
    assert_eq!(mail.to.as_str(), "alice@example.org");
    assert_eq!(mail.subject, "stuffcloud: Passwort zur\u{fc}cksetzen");
    assert!(mail.text.starts_with("Hallo alice,"));
    // English when the language is null; never an address from the request.
    let reply = app
        .call(
            Method::POST,
            REQUEST,
            &csrf_headers(),
            Some(&json!({"login": "bob", "language": null})),
        )
        .await;
    assert_eq!(reply.status, 202);
    until(|| app.mail.sent().len() == 2).await;
    let mail = app.mail.sent().remove(1);
    assert_eq!(mail.to.as_str(), "bob@example.net");
    assert_eq!(mail.subject, "stuffcloud: reset your password");
    // Any other language, extra member or missing login is refused as a document.
    for body in [
        json!({"login": "bob", "language": "fr"}),
        json!({"login": "bob", "email": "evil@example.com"}),
        json!({"language": "de"}),
        json!({"login": ""}),
    ] {
        let reply = app
            .call(Method::POST, REQUEST, &csrf_headers(), Some(&body))
            .await;
        reply.assert_problem(422, "validation-failed");
    }
    settle().await;
    assert_eq!(app.mail.sent().len(), 2);
}

#[tokio::test]
async fn every_login_gets_the_same_answer_and_only_a_person_with_an_address_gets_mail() {
    let app = TestApp::with_mail(Policy::Production);
    let admin_session = admin(&app).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let _plain = account(&app, "plain", None, Role::User).await;
    let _boss = account(&app, "boss", Some("boss@example.org"), Role::Admin).await;
    let _robot = app
        .db
        .create_user("robot", UserKind::Service, Role::User, None, EPOCH)
        .unwrap();
    // Nor does a disabled account get one (#39).
    let gone = account(&app, "gone", Some("gone@example.org"), Role::User).await;
    app.disable(&gone.login);
    configure(&app, &admin_session).await;
    let mut answers = Vec::new();
    for (index, who) in [
        "alice",
        "nobody",
        "plain",
        "boss",
        "admin",
        "robot",
        "nobody@example.org",
        "boss@example.org",
        "gone",
        "gone@example.org",
        "not a login!",
        "a@b",
    ]
    .into_iter()
    .enumerate()
    {
        let reply = ask_from(&app, [198, 51, 100, u8::try_from(index).unwrap()], who).await;
        answers.push((
            reply.status,
            reply.body.clone(),
            reply.header("content-type").map(str::to_owned),
        ));
    }
    assert!(
        answers
            .iter()
            .all(|answer| answer == &(axum::http::StatusCode::ACCEPTED, Vec::new(), None)),
        "{answers:?}"
    );
    until(|| app.mail.sent().len() == 1).await;
    settle().await;
    let sent = app.mail.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to.as_str(), "alice@example.org");
    // Admin accounts get no link by mail, however they are named.
    let rows = app.db.audit_log().unwrap();
    assert_eq!(
        rows.iter()
            .filter(|row| row.action == "password.reset_requested")
            .count(),
        1
    );
}

#[tokio::test]
async fn an_account_gets_one_token_per_cooldown() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    configure(&app, &admin).await;
    for _ in 0..3 {
        assert_eq!(ask(&app, "alice").await.status, 202);
    }
    until(|| app.mail.sent().len() == 1).await;
    settle().await;
    assert_eq!(app.mail.sent().len(), 1);
    // The first link is still the account's token: the later requests did not replace it.
    let first = token_of(&app.mail.sent()[0].text);
    assert!(valid_token(&app, &first));
    // Five minutes later the next request is mailed, and its token replaces the first.
    app.clock.advance(5 * 60_000);
    assert_eq!(ask(&app, "alice").await.status, 202);
    until(|| app.mail.sent().len() == 2).await;
    let second = token_of(&app.mail.sent()[1].text);
    assert_ne!(first, second);
    assert!(!valid_token(&app, &first));
    assert!(valid_token(&app, &second));
}

/// #388, #399: what a demotion does to the ways in, through the API: no reset mail, and the
/// invitations and the token beyond the new role are gone, also after the next promotion. The service
/// account stays, and the answer names it.
#[tokio::test]
async fn a_demotion_locks_the_reset_mail_and_ends_what_the_role_gave() {
    let app = TestApp::with_notices(Policy::Production);
    let admin = admin(&app).await;
    let alice = account(&app, "alice", Some("alice@example.org"), Role::Admin).await;
    let _bob = account(&app, "bob", Some("bob@example.org"), Role::User).await;
    configure(&app, &admin).await;
    let hers = app.session_for(alice.id);
    let send = async |browser: &Browser, method: Method, path: &str, body: Value| {
        let reply = app
            .call(method, path, &browser.write_headers(), Some(&body))
            .await;
        assert!(reply.status.is_success(), "{path}: {}", reply.text());
        reply.json()
    };
    for (path, role) in [
        ("robot", "admin"),
        ("helper", "moderator"),
        ("reader", "user"),
    ] {
        let path = format!("/api/v1/admin/service-accounts/{path}");
        let _made = send(&hers, Method::PUT, &path, json!({"role": role})).await;
    }
    let invitations = "/api/v1/admin/invitations";
    let _invited = send(&hers, Method::POST, invitations, json!({})).await;
    let wide = app.token_for(alice.id, "wide", &["admin:users:read"], None);
    let narrow = app.token_for(alice.id, "narrow", &["sites:read"], None);
    // She is told of the tokens; what she must not get is a reset link.
    until(|| !app.mail.sent().is_empty()).await;

    let role = async |role: &str, query: &str| {
        let path = format!("/api/v1/admin/users/alice{query}");
        let body = json!({"role": role, "state": "active"});
        send(&admin, Method::PUT, &path, body).await
    };
    let planned = role("user", "?dry_run=true").await;
    let demoted = role("user", "").await;
    for answer in [&planned, &demoted] {
        assert_eq!(
            answer["ended"],
            json!({"sessions": 1, "tokens": 1, "invitations": 1, "reset_links": 0})
        );
        assert_eq!(
            answer["service_accounts_to_check"],
            json!(["helper", "robot"])
        );
    }

    // Twice: as a former admin, and as an admin again.
    for _ in 0..2 {
        assert_eq!(ask(&app, "alice").await.status, 202);
        settle().await;
        assert!(reset_mails(&app).is_empty(), "no link is mailed");
        let left = app
            .call(Method::GET, invitations, &admin.read_headers(), None)
            .await;
        assert_eq!(left.json()["invitations"], json!([]));
        for (secret, status) in [(&wide, 401), (&narrow, 200)] {
            let reply = app
                .call(Method::GET, "/api/v1/features", &[bearer(secret)], None)
                .await;
            assert_eq!(reply.status.as_u16(), status, "{}", reply.text());
        }
        let promoted = role("admin", "").await;
        assert!(promoted.get("service_accounts_to_check").is_none());
    }
    // Mail does work, and it reaches her again once the operator allows it.
    assert_eq!(ask(&app, "bob").await.status, 202);
    until(|| reset_mails(&app).len() == 1).await;
    let _demoted = role("user", "").await;
    let _allowed = app
        .db
        .allow_reset_links(
            &Login::parse("alice").unwrap(),
            &stuffcloud_db::WriteContext {
                now: app.clock.now_millis(),
                actor: None,
                dry_run: false,
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(ask(&app, "alice").await.status, 202);
    until(|| reset_mails(&app).len() == 2).await;
    let links = reset_mails(&app);
    assert_eq!(links[0].to.as_str(), "bob@example.org");
    assert_eq!(links[1].to.as_str(), "alice@example.org");
}

/// #307: the link the operator issued on the host has no issuing admin either, and a request
/// by anybody who names the login replaced it once the cool-down was over. It stands until it
/// expires, like an admin's; then the owner may ask again.
#[tokio::test]
async fn the_operators_link_is_not_voided_by_a_request() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    configure(&app, &admin).await;
    let operator = Token::from_bytes([9; 32]);
    let now = app.clock.now_millis();
    let _ = app
        .db
        .issue_password_reset(
            &Login::parse("alice").unwrap(),
            &token_hash(&operator),
            None,
            now + 60 * 60_000,
            now,
        )
        .unwrap();
    // Long after the cool-down: the answer is the usual 202, and nothing is mailed or replaced.
    app.clock.advance(30 * 60_000);
    assert_eq!(ask(&app, "alice").await.status, 202);
    settle().await;
    assert!(app.mail.sent().is_empty(), "nothing is mailed");
    assert!(valid_token(&app, &operator.to_hex()));
    // Once it has expired the owner gets a link of their own.
    app.clock.advance(31 * 60_000);
    assert!(!valid_token(&app, &operator.to_hex()));
    assert_eq!(ask(&app, "alice").await.status, 202);
    until(|| app.mail.sent().len() == 1).await;
    assert!(valid_token(&app, &token_of(&app.mail.sent()[0].text)));
}

/// Whether the reset token (as in a link) is the account's valid one now.
fn valid_token(app: &TestApp, token: &str) -> bool {
    let hash = token_hash(&Token::parse(token.as_bytes()).unwrap());
    app.db
        .password_reset_target(&hash, app.clock.now_millis())
        .unwrap()
        .is_some()
}

#[tokio::test]
async fn a_client_is_throttled_after_five_free_requests_whoever_it_asks_about() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    for index in 0..6 {
        let reply = ask(&app, &format!("nobody{index}")).await;
        assert_eq!(reply.status, 202, "request {index}");
    }
    let refused = ask(&app, "nobody-else").await;
    let problem = refused.problem(429, "too-many-requests");
    assert!(
        problem["detail"]
            .as_str()
            .unwrap()
            .starts_with("too many attempts; try again in "),
        "{problem}"
    );
    let wait: u64 = refused.header("retry-after").unwrap().parse().unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
    assert!(
        metrics(&app)
            .await
            .contains("stuffcloud_auth_rejections_total{reason=\"throttled\"} 1")
    );
}

#[tokio::test]
async fn a_full_queue_refuses_the_request_and_nothing_else() {
    let app = TestApp::with_stalled_mail(Policy::Production, 2);
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    for index in 0..2 {
        assert_eq!(ask(&app, "alice").await.status, 202, "{index}");
    }
    let refused = ask(&app, "alice").await;
    let problem = refused.problem(429, "too-many-requests");
    assert_eq!(
        problem["detail"],
        "the server has too many mails waiting; try again in 60 seconds"
    );
    assert_eq!(refused.header("retry-after"), Some("60"));
}

#[tokio::test]
async fn retries_carry_the_mail_through_and_the_end_of_the_schedule_is_counted() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let _bob = account(&app, "bob", Some("bob@example.net"), Role::User).await;
    let _carol = account(&app, "carol", Some("carol@example.com"), Role::User).await;
    configure(&app, &admin).await;
    // Two transient failures, then success: one mail, three attempts.
    app.mail.fail_next(SendError::new(FailureKind::Connection));
    app.mail
        .fail_next(SendError::answered(FailureKind::Deferred, 451));
    assert_eq!(ask(&app, "alice").await.status, 202);
    until(|| app.mail.sent().len() == 1).await;
    assert_eq!(app.mail.attempts(), 3);
    // A refusal for good is one attempt.
    app.mail
        .fail_next(SendError::answered(FailureKind::Rejected, 550));
    assert_eq!(ask(&app, "bob").await.status, 202);
    until(|| metrics_has(&app, "failed", 1)).await;
    assert_eq!(app.mail.attempts(), 4);
    // Five transient failures use up the schedule of four waits.
    for _ in 0..5 {
        app.mail.fail_next(SendError::new(FailureKind::Timeout));
    }
    assert_eq!(ask(&app, "carol").await.status, 202);
    until(|| metrics_has(&app, "failed", 2)).await;
    assert_eq!(app.mail.attempts(), 9);
    assert_eq!(app.mail.sent().len(), 1);
    let text = metrics(&app).await;
    assert!(
        text.contains("stuffcloud_mail_deliveries_total{result=\"retry\"} 6"),
        "{text}"
    );
    assert!(text.contains("stuffcloud_mail_deliveries_total{result=\"sent\"} 1"));
}

fn metrics_has(app: &TestApp, result: &str, count: u32) -> bool {
    // Read straight from the state: no request needed.
    let text = app.state.metrics().render().unwrap();
    text.contains(&format!(
        "stuffcloud_mail_deliveries_total{{result=\"{result}\"}} {count}"
    ))
}

#[tokio::test]
async fn the_smtp_group_follows_the_conventions_and_never_holds_a_secret() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    // Never written: 404 for an admin, 401 and 403 for the others (the group is not public).
    assert_eq!(
        app.call(Method::GET, SMTP, &admin.read_headers(), None)
            .await
            .status,
        404
    );
    assert_eq!(app.get(SMTP).await.status, 401);
    let user = app.login("user", Role::User);
    let forbidden = app
        .call(Method::GET, SMTP, &user.read_headers(), None)
        .await;
    assert_eq!(forbidden.status, 403);
    let forbidden = app
        .call(Method::PUT, SMTP, &user.write_headers(), Some(&smtp_body()))
        .await;
    assert_eq!(forbidden.status, 403);
    // A dry run changes nothing and shows the diff.
    let dry = app
        .call(
            Method::PUT,
            &format!("{SMTP}?dry_run=true"),
            &admin.write_headers(),
            Some(&smtp_body()),
        )
        .await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(dry.json()["dry_run"], true);
    assert_eq!(dry.json()["result"], "created");
    assert_eq!(app.get(FEATURES).await.json(), features_body(false));
    configure(&app, &admin).await;
    let read = app
        .call(Method::GET, SMTP, &admin.read_headers(), None)
        .await;
    assert_eq!(read.status, 200);
    let document = read.json();
    for (field, value) in smtp_body().as_object().unwrap() {
        assert_eq!(&document[field], value, "{field}");
    }
    assert!(document["meta"]["etag"].is_string());
    // Only the name of the variable is stored; the value never is, in any answer or the log.
    let text = format!(
        "{document} {}",
        app.db.get("settings", "smtp").unwrap().unwrap().body
    );
    assert!(!text.contains(SMTP_PASSWORD));
    let rows = format!("{:?}", app.db.audit_log().unwrap());
    assert!(!rows.contains(SMTP_PASSWORD));
    // The same document again is unchanged.
    let same = app
        .call(
            Method::PUT,
            SMTP,
            &admin.write_headers(),
            Some(&smtp_body()),
        )
        .await;
    assert_eq!(same.status, 200);
    assert_eq!(same.json()["result"], "unchanged");
}

#[tokio::test]
async fn the_smtp_group_refuses_misshapen_secrets_plain_credentials_and_injection() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let put = |body: Value| {
        let headers = admin.write_headers();
        let app = &app;
        async move { app.call(Method::PUT, SMTP, &headers, Some(&body)).await }
    };
    let pointers = |reply: &Reply| -> Vec<String> {
        reply.problem(422, "validation-failed")["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|error| error["pointer"].as_str().unwrap().to_owned())
            .collect()
    };
    let with = |field: &str, value: Value| {
        let mut body = smtp_body();
        body[field] = value;
        body
    };
    // "stored" needs something stored, and a value has a shape (#152; secrets.rs has the rest).
    for member in [
        json!({"value": "hunter2\u{0}"}),
        json!({"value": "hunter2", "ref": "STUFFCLOUD_SECRET_SMTP"}),
        json!({"stored": true}),
        json!("hunter2"),
        json!({"ref": "PATH"}),
        json!({"ref": "STUFFCLOUD_SECRET_SMTP_FILE"}),
        json!({"ref": "STUFFCLOUD_SECRETS_KEY_FILE"}),
    ] {
        let reply = put(with("password", member.clone())).await;
        let found = pointers(&reply);
        assert!(
            found.iter().any(|pointer| pointer.starts_with("/password")),
            "{member}: {found:?}"
        );
        assert!(!reply.text().contains("hunter2"), "{}", reply.text());
    }
    // A login over a plain connection, an unreachable host, a header injection.
    let plain = put(with("security", json!("none"))).await;
    assert_eq!(pointers(&plain), ["/security"]);
    let injected_host = put(with(
        "host",
        json!("smtp.example.com\r\nRCPT TO:<x@example.com>"),
    ))
    .await;
    assert_eq!(pointers(&injected_host), ["/host"]);
    let injected_name = put(with("from_name", json!("x\r\nBcc: victim@example.net"))).await;
    assert_eq!(pointers(&injected_name), ["/from_name"]);
    let injected_from = put(with(
        "from",
        json!("a@example.com\r\nBcc: victim@example.net"),
    ))
    .await;
    assert_eq!(pointers(&injected_from), ["/from"]);
    let port = put(with("port", json!(0))).await;
    assert_eq!(pointers(&port), ["/port"]);
    let big_port = put(with("port", json!(70000))).await;
    assert_eq!(pointers(&big_port), ["/port"]);
    // Nothing of that was stored.
    assert_eq!(app.get(FEATURES).await.json(), features_body(false));
    // A plain connection without a login is the local mail catcher.
    let mut catcher = smtp_body();
    catcher["host"] = json!("mailpit");
    catcher["port"] = json!(1025);
    catcher["security"] = json!("none");
    catcher["username"] = Value::Null;
    catcher["password"] = Value::Null;
    catcher["from_name"] = Value::Null;
    assert_eq!(put(catcher).await.status, 201);
}

#[tokio::test]
async fn the_dev_stack_bootstrap_sets_mail_up_for_the_catcher() {
    let raw = include_bytes!("../../../../docker/app/bootstrap.dev.json");
    let writes = stuffcloud_app::bootstrap::parse_file(raw).unwrap();
    let smtp = writes
        .iter()
        .find(|(_kind, key, _body)| *key == "smtp")
        .expect("bootstrap.dev.json has no smtp group");
    let parsed: stuffcloud_core::smtp::Smtp = serde_json::from_str(&smtp.2).unwrap();
    // The compose service is reached by its name, in plain text, without a login.
    assert_eq!(parsed.host, "mailpit");
    assert_eq!(parsed.port, 1025);
    assert_eq!(parsed.security, stuffcloud_core::smtp::SmtpSecurity::None);
    assert_eq!((parsed.username, parsed.password), (None, None));
    assert_eq!(parsed.from, "noreply@stuff.localhost");
    // The stack lets the smoke test register an account to ask for a reset mail.
    let signup = writes
        .iter()
        .find(|(_kind, key, _body)| *key == "signup")
        .expect("bootstrap.dev.json has no signup group");
    assert_eq!(signup.2, r#"{"mode":"open"}"#);
}

/// An account with an authenticator and ten recovery codes, set up straight in the database.
fn with_second_factor(app: &TestApp, user: &User) {
    use stuffcloud_core::recovery::{CODE_BYTES, COUNT, set_from};
    use stuffcloud_core::totp::{Secret, code_at, step_at};
    let secret = Secret::from_bytes([5; 20]);
    let now = app.state.now_millis();
    let _started = app.db.begin_totp(user.id, &secret, None, now).unwrap();
    let step = u64::try_from(step_at(now / 1000)).unwrap();
    let hashes: Vec<_> = set_from(&std::array::from_fn::<_, COUNT, _>(|index| {
        [u8::try_from(index).unwrap(); CODE_BYTES]
    }))
    .iter()
    .enumerate()
    .map(|(index, code)| stuffcloud_db::recovery_entry(code, [u8::try_from(index).unwrap(); 16]))
    .collect();
    let _confirmed = app
        .db
        .confirm_totp(user.id, &code_at(&secret, step), &hashes, None, None, now)
        .unwrap();
}

/// A wrong recovery code at the second step of a login (always checked, whatever the standing of
/// the authenticator app), with the challenge `n` of the account.
async fn wrong_second_step(app: &TestApp, user: &User, n: u8) -> Reply {
    use stuffcloud_core::recovery::{CODE_BYTES, RecoveryCode};
    let token = Token::from_bytes([n; 32]);
    let _id = app
        .db
        .create_challenge(user.id, &token_hash(&token), app.state.now_millis())
        .unwrap();
    // Not one of the ten codes of `with_second_factor` (the bytes 0 to 9).
    let stranger = RecoveryCode::from_bytes([200; CODE_BYTES]).to_text();
    app.call(
        Method::POST,
        "/api/v1/auth/login/second-factor",
        &csrf_headers(),
        Some(&json!({"challenge": token.to_hex(), "code": stranger})),
    )
    .await
}

/// The wrong codes `from` to `to` of the account, straight through the database: the throttles
/// of the endpoint would make a test that gives 20 of them over HTTP wait.
fn wrong_in_db(app: &TestApp, user: &User, from: u8, to: u8) {
    use stuffcloud_core::recovery::{CODE_BYTES, RecoveryCode};
    use stuffcloud_core::second_factor::SecondFactor;
    let stranger = SecondFactor::Recovery(RecoveryCode::from_bytes([200; CODE_BYTES]));
    for n in from..=to {
        let hash = token_hash(&Token::from_bytes([n; 32]));
        let now = app.state.now_millis();
        let _outcome = app.second_step_in_db(user.id, &hash, &stranger, now);
    }
}

#[tokio::test]
async fn wrong_second_factor_codes_in_a_row_are_reported_to_the_owner_twice_at_most() {
    let app = TestApp::with_notices(Policy::Production);
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    with_second_factor(&app, &alice);
    // The first mail tells her that the app was set up.
    until(|| app.mail.sent().len() == 1).await;
    assert!(app.mail.sent()[0].subject.contains("was set up"));
    // Five wrong codes are free and silent.
    for n in 1..=2 {
        wrong_second_step(&app, &alice, n)
            .await
            .assert_problem(401, "invalid-credentials");
    }
    wrong_in_db(&app, &alice, 3, 5);
    settle().await;
    assert_eq!(app.mail.sent().len(), 1);
    // The sixth pauses the authenticator app and tells the owner, in both languages, with no
    // link, code or secret.
    wrong_second_step(&app, &alice, 6)
        .await
        .assert_problem(401, "invalid-credentials");
    until(|| app.mail.sent().len() == 2).await;
    let mail = app.mail.sent().remove(1);
    assert_eq!(mail.to.as_str(), "alice@example.org");
    assert_eq!(
        mail.subject,
        "stuffcloud: wrong codes for your second factor / stuffcloud: falsche Codes f\u{fc}r deinen zweiten Faktor"
    );
    assert!(mail.text.contains("Hello alice,"), "{}", mail.text);
    assert!(mail.text.contains("Hallo alice,"), "{}", mail.text);
    for fragment in ["AAAA", "token", "password-reset", "http://"] {
        assert!(!mail.text.contains(fragment), "{fragment} in {}", mail.text);
    }
    // More wrong ones up to the lock send nothing; the one that locks sends the second mail.
    wrong_in_db(&app, &alice, 7, 19);
    settle().await;
    assert_eq!(app.mail.sent().len(), 2);
    wrong_second_step(&app, &alice, 20)
        .await
        .assert_problem(401, "invalid-credentials");
    until(|| app.mail.sent().len() == 3).await;
    assert_eq!(
        app.mail.sent()[2].subject,
        "stuffcloud: your second factor is locked / stuffcloud: dein zweiter Faktor ist gesperrt"
    );
    // After the lock a wrong code is counted and audited but mails nobody again.
    wrong_second_step(&app, &alice, 21)
        .await
        .assert_problem(401, "invalid-credentials");
    settle().await;
    assert_eq!(app.mail.sent().len(), 3);
    assert!(
        metrics(&app)
            .await
            .contains("stuffcloud_mail_deliveries_total{result=\"sent\"} 3")
    );
}

#[tokio::test]
async fn an_account_without_an_address_or_a_mailer_still_counts_and_answers_the_same() {
    // No address: nothing to send, nothing breaks.
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    let carol = account(&app, "carol", None, Role::User).await;
    with_second_factor(&app, &carol);
    for n in 1..=6 {
        wrong_second_step(&app, &carol, n)
            .await
            .assert_problem(401, "invalid-credentials");
    }
    settle().await;
    assert_eq!(app.mail.attempts(), 0);
    // No mailer set up (the `smtp` group is empty): the same answers, the mail is dropped and
    // counted.
    let app = TestApp::with_mail(Policy::Production);
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    with_second_factor(&app, &alice);
    for n in 1..=6 {
        wrong_second_step(&app, &alice, n)
            .await
            .assert_problem(401, "invalid-credentials");
    }
    until_metric(
        &app,
        "stuffcloud_mail_deliveries_total{result=\"not_configured\"} 1",
    )
    .await;
    assert_eq!(app.mail.attempts(), 0);
    assert_eq!(
        app.db
            .second_factor_status(alice.id, app.state.now_millis())
            .unwrap()
            .failed_attempts,
        6
    );
}

/// Waits (at most two seconds) until the metrics text has `line`.
pub(crate) async fn until_metric(app: &TestApp, line: &str) {
    for _ in 0..400 {
        if metrics(app).await.contains(line) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the metrics never had {line}");
}
