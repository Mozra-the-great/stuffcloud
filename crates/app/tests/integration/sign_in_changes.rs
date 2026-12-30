//! What the owner of an account is told about changes to the ways it is logged in to (#361, ADR 0040):
//! the list of `GET /account/sign-in-changes` and the mails.
//!
//! - every change is listed and mailed, whoever made it and by which route, the host commands too;
//! - nothing that changed nothing is: a refusal, a dry run, an enrolment nobody confirmed;
//! - a mail holds no secret, no name of a passkey and no link that acts;
//! - without a mailer or an address, and when the mail server fails, the change stands and is listed.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::mail::FailureJob;
use stuffcloud_core::second_factor::{FailureAlert, STEP_UP_MS};
use stuffcloud_core::session::Role;
use stuffcloud_core::sign_in_change::SignInChange;
use stuffcloud_core::token::Token;
use stuffcloud_db::{
    IdentityLink, IdentityUnlink, Preconditions, ProviderPerson, Rotation, Round, WriteContext,
    token_hash,
};
use stuffcloud_mail::{FailureKind, SendError};

use crate::authenticator::Authenticator;
use crate::common::{APP_ORIGIN, Browser, Policy, Reply, TestApp, bearer, csrf_headers};
use crate::mail::{account, admin, ask, configure, token_of, until, until_metric};
use crate::passkeys::register;
use crate::second_factor::{CONFIRM, PASSWORD, RECOVERY, TOTP, now_digits, post, rotated};

const CHANGES: &str = "/api/v1/account/sign-in-changes";
const PASSKEYS: &str = "/api/v1/account/passkeys";
const OLD_PASSWORD: &str = "an old passphrase";
const NEW_PASSWORD: &str = "a brand new passphrase";

async fn changes(app: &TestApp, browser: &Browser) -> Vec<Value> {
    let reply = app
        .call(Method::GET, CHANGES, &browser.read_headers(), None)
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    reply.json()["changes"].as_array().unwrap().clone()
}

async fn kinds(app: &TestApp, browser: &Browser) -> Vec<String> {
    changes(app, browser)
        .await
        .iter()
        .map(|change| change["kind"].as_str().unwrap().to_owned())
        .collect()
}

async fn delete(app: &TestApp, path: &str, browser: &Browser) -> Reply {
    app.call(Method::DELETE, path, &browser.write_headers(), None)
        .await
}

async fn ask_for_password(app: &TestApp, browser: &Browser, from: &str, to: &str) -> Reply {
    post(
        app,
        PASSWORD,
        &browser.write_headers(),
        Some(&json!({"current_password": from, "new_password": to})),
    )
    .await
}

/// Changes the password; the session stays as it is.
async fn change_password(app: &TestApp, browser: &Browser, from: &str, to: &str) {
    let reply = ask_for_password(app, browser, from, to).await;
    assert_eq!(reply.status, 204, "{}", reply.text());
}

/// Waits for the mail number `count` and gives its subject.
async fn subject(app: &TestApp, count: usize) -> String {
    until(|| app.mail.sent().len() >= count).await;
    app.mail.sent()[count - 1].subject.clone()
}

/// Sets a new password with the reset link of the mailer, which is the ninth mail.
async fn reset_by_mail(app: &TestApp) {
    assert_eq!(ask(app, "alice").await.status, 202);
    until(|| app.mail.sent().len() == 9).await;
    let token = token_of(&app.mail.sent()[8].text);
    let reset = post(
        app,
        "/api/v1/auth/password-reset",
        &csrf_headers(),
        Some(&json!({"token": token, "password": "yet another passphrase"})),
    )
    .await;
    assert_eq!(reset.status, 204, "{}", reset.text());
}

/// Makes an API token and gives it a new secret, as mails eleven and twelve; both secrets.
async fn tokens_by_session(app: &TestApp, browser: &Browser) -> [String; 2] {
    let token = "/api/v1/tokens/ci";
    let spec = json!({"scopes": ["sites:read"], "expires_at": null});
    let made = app
        .call(Method::PUT, token, &browser.write_headers(), Some(&spec))
        .await;
    assert_eq!(made.status, 201, "{}", made.text());
    let first = made.json()["secret"].as_str().unwrap().to_owned();
    assert!(subject(app, 11).await.contains("API token was created / "));
    let rotate = format!("{token}/rotate");
    let rotated = post(app, &rotate, &browser.write_headers(), None).await;
    assert_eq!(rotated.status, 200, "{}", rotated.text());
    let second = rotated.json()["secret"].as_str().unwrap().to_owned();
    assert!(subject(app, 12).await.contains("API token was changed / "));
    [first, second]
}

/// Links an account of a provider and removes it again, on the database: mails thirteen and fourteen.
async fn provider_on_the_database(app: &TestApp, user_id: i64) {
    let now = stuffcloud_app::state::Clock::now_millis(&*app.clock);
    let ctx = WriteContext {
        now,
        actor: None,
        dry_run: false,
    };
    let issuer = "https://id.example.com";
    let settings = json!({"issuer": issuer}).to_string();
    let nothing = Preconditions::default();
    let _written = app
        .db
        .put("settings", "oidc", &settings, &nothing, &ctx)
        .unwrap();
    let _browser = app.session_for(user_id);
    let session = app.db.session_ids(user_id).unwrap()[0];
    let person = ProviderPerson {
        issuer,
        subject: "alice-at-the-provider",
        role: None,
        proven_at: None,
    };
    let hash = |byte| token_hash(&Token::from_bytes([byte; 32]));
    let rotation = Rotation {
        token_hash: hash(1),
        csrf_hash: hash(2),
    };
    let linked = app
        .db
        .link_identity(user_id, &person, session, &rotation, now)
        .unwrap();
    let IdentityLink::Linked(identity) = linked else {
        panic!("not linked");
    };
    assert!(subject(app, 13).await.contains("was linked / "));
    let removed = app
        .db
        .unlink_identity(user_id, identity.id, &|_passkey| true, None, &ctx)
        .unwrap();
    assert!(matches!(removed, IdentityUnlink::Unlinked(_)));
    assert!(subject(app, 14).await.contains("was unlinked / "));
}

/// Every mail but the reset mail goes to the owner in both languages, without a secret, the name or
/// id of a passkey, or a link that acts.
fn assert_nothing_acts(app: &TestApp, id: &str, secrets: &[String]) {
    for (n, mail) in app.mail.sent().iter().enumerate() {
        assert_eq!(mail.to.as_str(), "alice@example.org");
        if n == 8 {
            continue;
        }
        assert!(mail.text.contains("Hello alice,\n"));
        assert!(mail.text.contains("\nHallo alice,\n"));
        for fragment in ["Telefon", "#token", "http://", "password-reset", id] {
            assert!(!mail.text.contains(fragment), "mail {n} has {fragment}");
        }
        for secret in secrets {
            assert!(!mail.text.contains(secret.as_str()), "mail {n}: a secret");
        }
        // The only address in it is the one of the app, without a path.
        for part in mail.text.split("https://").skip(1) {
            let word = part.split_whitespace().next().unwrap();
            assert_eq!(word, "app.example.com");
        }
    }
}

#[tokio::test]
async fn every_change_is_listed_and_mailed() {
    let app = TestApp::with_notices(Policy::Production);
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let browser = app.session_for(alice.id);
    assert_eq!(changes(&app, &browser).await, Vec::<Value>::new());

    change_password(&app, &browser, OLD_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(
        subject(&app, 1).await,
        "stuffcloud: the password was changed / stuffcloud: das Passwort wurde ge\u{e4}ndert"
    );

    let begun = post(&app, TOTP, &browser.write_headers(), None).await;
    let secret = begun.json()["secret"].as_str().unwrap().to_owned();
    let digits = now_digits(
        &app,
        &stuffcloud_core::totp::Secret::parse(&secret).unwrap(),
    );
    let confirmed = post(
        &app,
        CONFIRM,
        &browser.write_headers(),
        Some(&json!({"code": digits})),
    )
    .await;
    let mut codes: Vec<String> = Vec::new();
    let mut remember = |reply: &Reply| {
        for code in reply.json()["codes"].as_array().unwrap() {
            codes.push(code.as_str().unwrap().to_owned());
        }
    };
    remember(&confirmed);
    let browser = rotated(&browser, &confirmed);
    assert!(subject(&app, 2).await.contains("app was set up / "));

    let renewed = post(&app, RECOVERY, &browser.write_headers(), None).await;
    assert_eq!(renewed.status, 200, "{}", renewed.text());
    remember(&renewed);
    assert!(subject(&app, 3).await.contains("codes were renewed / "));

    let mut phone = Authenticator::synced(APP_ORIGIN);
    let (added, browser) = register(&app, &browser, &mut phone, "Alices Telefon").await;
    assert!(subject(&app, 4).await.contains("a passkey was added / "));

    let browser = rotated(&browser, &delete(&app, TOTP, &browser).await);
    assert!(subject(&app, 5).await.contains("app was turned off / "));

    let id = added["passkey"]["meta"]["id"].as_str().unwrap();
    let removed = delete(&app, &format!("{PASSKEYS}/{id}"), &browser).await;
    let browser = rotated(&browser, &removed);
    assert!(subject(&app, 6).await.contains("a passkey was removed / "));

    // The operator on the host: no request of the app, and mailed all the same.
    let mut key = Authenticator::security_key(APP_ORIGIN);
    let (_added, _browser) = register(&app, &browser, &mut key, "Alices Telefon").await;
    assert!(subject(&app, 7).await.contains("a passkey was added / "));
    let now = stuffcloud_app::state::Clock::now_millis(&*app.clock);
    assert!(app.db.reset_second_factor(alice.id, now).unwrap());
    assert!(subject(&app, 8).await.contains("factor was reset / "));

    reset_by_mail(&app).await;
    assert!(subject(&app, 10).await.contains("password was reset / "));

    let browser = app.session_for(alice.id);
    codes.extend(tokens_by_session(&app, &browser).await);
    provider_on_the_database(&app, alice.id).await;

    let browser = app.session_for(alice.id);
    let list = changes(&app, &browser).await;
    let listed: Vec<&str> = list
        .iter()
        .map(|change| change["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        listed,
        [
            "provider_unlinked",
            "provider_linked",
            "api_token_changed",
            "api_token_created",
            "password_reset",
            "second_factor_reset",
            "passkey_added",
            "passkey_removed",
            "totp_off",
            "passkey_added",
            "recovery_codes_renewed",
            "totp_on",
            "password_changed",
        ]
    );
    // Only an admin does something to a token of a service account, or restricts an account to the provider: tests of their own, below.
    let elsewhere = [
        SignInChange::ProviderOnlyOn,
        SignInChange::ProviderOnlyOff,
        SignInChange::ServiceTokenCreated,
        SignInChange::ServiceTokenChanged,
    ];
    for kind in SignInChange::ALL {
        let has_case = listed.contains(&kind.as_str());
        assert_ne!(has_case, elsewhere.contains(&kind), "{kind}");
    }
    // What and when, nothing else.
    for change in &list {
        let keys: Vec<&String> = change.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["at", "kind"]);
        let at = change["at"].as_str().unwrap();
        assert!(at.starts_with("2025-11-") && at.ends_with('Z'), "{at}");
    }

    codes.push(secret);
    assert_nothing_acts(&app, id, &codes);
    // Nobody else was told, and nobody else sees it.
    assert_eq!(changes(&app, &admin).await, Vec::<Value>::new());
}

/// #526: whoever may log in through the provider only is told, and again when that is lifted.
#[tokio::test]
async fn a_restriction_to_the_provider_and_its_end_are_told() {
    let app = TestApp::with_notices(Policy::Production);
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    app.sql(
        "INSERT INTO oidc_identities (user_id, issuer, subject, created_at) SELECT id, 'https://id.example.com', 'alice', 1 FROM users WHERE login = 'alice';
         INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
         VALUES ('settings', 'oidc', '{\"issuer\":\"https://id.example.com\"}', 'x', 0, 0)",
    );
    let path = "/api/v1/admin/users/alice/sign-in";
    for (provider_only, count, said) in [
        (
            true,
            1,
            "you sign in through the sign-in provider only now / ",
        ),
        (
            true,
            1,
            "you sign in through the sign-in provider only now / ",
        ),
        (false, 2, "no longer restricted to the sign-in provider / "),
    ] {
        let body = json!({"provider_only": provider_only});
        let headers = admin.write_headers();
        let plan = format!("{path}?dry_run=true");
        for path in [&plan, path] {
            let reply = app.call(Method::PUT, path, &headers, Some(&body)).await;
            assert_eq!(reply.status, 200, "{}", reply.text());
        }
        assert!(subject(&app, count).await.contains(said), "{count}");
        assert_eq!(app.mail.sent().len(), count);
    }
    assert_nothing_acts(&app, "no passkey", &[]);
    let listed = kinds(&app, &app.session_for(alice.id)).await;
    assert_eq!(listed, ["provider_only_off", "provider_only_on"]);
}

/// #430: the mail about a token of a service account called it one of the own account, and a higher role that
/// woke such tokens was not told at all.
#[tokio::test]
async fn an_admin_is_told_of_the_tokens_of_a_service_account() {
    let app = TestApp::with_notices(Policy::Production);
    let root = admin(&app).await;
    configure(&app, &root).await;
    let carol = account(&app, "carol", Some("carol@example.org"), Role::Admin).await;
    let browser = app.session_for(carol.id);
    let put = async |path: &str, body: Value| {
        let reply = app
            .call(Method::PUT, path, &browser.write_headers(), Some(&body))
            .await;
        assert!(reply.status.is_success(), "{}", reply.text());
        reply.json()
    };
    let path = "/api/v1/admin/service-accounts/robot";
    let _made = put(path, json!({"role": "admin"})).await;
    let spec = json!({"scopes": ["admin:audit:read"], "expires_at": "2025-12-01T00:00:00Z"});
    let token = "/api/v1/admin/users/robot/tokens/ci";
    let _made = put(token, spec).await;
    assert!(
        subject(&app, 1)
            .await
            .contains("an API token of a service account was created / ")
    );
    // The role goes down and up again: the token sleeps and wakes, and only that is told.
    let lower = put(path, json!({"role": "user"})).await;
    assert!(lower.get("woken_tokens").is_none());
    let higher = put(path, json!({"role": "admin"})).await;
    assert_eq!(higher["woken_tokens"][0]["meta"]["name"], "ci");
    assert!(
        subject(&app, 2)
            .await
            .contains("an API token of a service account was changed / ")
    );
    for mail in app.mail.sent() {
        assert_eq!(mail.to.as_str(), "carol@example.org");
        assert!(mail.text.contains("belongs to the service account"));
        // The names are for the page, not for a mailbox somebody else may read.
        assert!(!mail.text.contains("robot"), "{}", mail.text);
    }
    assert_eq!(
        kinds(&app, &browser).await,
        ["service_token_changed", "service_token_created"]
    );
    assert_eq!(app.mail.sent().len(), 2);
}

/// #430: an error of the database while the address is read is not "there is no address".
#[tokio::test]
async fn a_change_whose_address_cannot_be_read_is_tried_again() {
    let app = TestApp::with_notices(Policy::Production);
    let root = admin(&app).await;
    configure(&app, &root).await;
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    // A new token needs the table as well. The worker does not run before this test waits for something.
    let _secret = app.token_for(alice.id, "ci", &["sites:read"], None);
    app.sql("ALTER TABLE credentials RENAME TO hidden;");
    let count = |result: &str, count: u32| {
        format!("stuffcloud_mail_deliveries_total{{result=\"{result}\"}} {count}")
    };
    until_metric(&app, &count("retry", 1)).await;
    // A notice that waits only in memory has no second chance, but it leaves a trace.
    app.state
        .mailer()
        .submit_failure(FailureJob {
            user_id: alice.id,
            alert: FailureAlert::Paused,
        })
        .unwrap();
    until_metric(&app, &count("failed", 1)).await;
    assert_eq!(app.mail.attempts(), 0);
    app.sql("ALTER TABLE hidden RENAME TO credentials;");
    // The clock stands still, so the retry is due when it moves on.
    app.clock.advance(60_000);
    assert!(subject(&app, 1).await.contains("API token was created / "));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(app.mail.attempts(), 1);
}

#[tokio::test]
async fn what_changed_nothing_is_no_change() {
    let app = TestApp::with_notices(Policy::Production);
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let browser = app.session_for(alice.id);
    let wrong = ask_for_password(&app, &browser, "not the passphrase", NEW_PASSWORD).await;
    assert!(wrong.status.is_client_error(), "{}", wrong.text());
    // An enrolment that no code confirms, and its end.
    let begun = post(&app, TOTP, &browser.write_headers(), None).await;
    assert_eq!(begun.status, 201);
    let browser = rotated(&browser, &delete(&app, TOTP, &browser).await);
    let none = post(&app, RECOVERY, &browser.write_headers(), None).await;
    assert!(none.status.is_client_error(), "{}", none.text());
    assert_eq!(changes(&app, &browser).await, Vec::<Value>::new());

    let mut phone = Authenticator::synced(APP_ORIGIN);
    let (added, browser) = register(&app, &browser, &mut phone, "Phone").await;
    let path = format!(
        "{PASSKEYS}/{}",
        added["passkey"]["meta"]["id"].as_str().unwrap()
    );
    let dry = delete(&app, &format!("{path}?dry_run=true"), &browser).await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    app.clock.advance(STEP_UP_MS + 1);
    delete(&app, &path, &browser)
        .await
        .assert_problem(403, "step-up-required");
    assert_eq!(kinds(&app, &browser).await, ["passkey_added"]);
    until(|| app.mail.sent().len() == 1).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(app.mail.sent().len(), 1);
}

#[tokio::test]
async fn a_flood_of_one_kind_does_not_swallow_the_mail_about_another() {
    let app = TestApp::with_notices(Policy::Production);
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let browser = app.session_for(alice.id);
    // Somebody with a copied session and the password makes noise, then adds a passkey.
    let (mut from, mut to) = (OLD_PASSWORD, NEW_PASSWORD);
    for _ in 0..6 {
        change_password(&app, &browser, from, to).await;
        std::mem::swap(&mut from, &mut to);
    }
    let mut phone = Authenticator::synced(APP_ORIGIN);
    let (_added, browser) = register(&app, &browser, &mut phone, "Phone").await;
    until(|| app.mail.sent().len() == 4).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let sent = app.mail.sent();
    assert_eq!(sent.len(), 4);
    let of = |word: &str| -> Vec<bool> {
        sent.iter()
            .filter(|mail| mail.subject.contains(word))
            .map(|mail| {
                mail.text
                    .contains("the last mail about a change of this kind")
            })
            .collect()
    };
    let mut passwords = of("the password was changed");
    passwords.sort_unstable();
    assert_eq!(passwords, [false, false, true]);
    assert_eq!(of("a passkey was added"), [false]);
    // The page still has the newest ones of each kind.
    let mut expected = vec!["passkey_added"];
    expected.extend(["password_changed"; 6]);
    assert_eq!(kinds(&app, &browser).await, expected);
}

#[tokio::test]
async fn a_mail_that_cannot_go_out_holds_nothing_up() {
    // The server refuses it: the change stands and is listed.
    let app = TestApp::with_notices(Policy::Production);
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let browser = app.session_for(alice.id);
    app.mail
        .fail_next(SendError::answered(FailureKind::Rejected, 550));
    change_password(&app, &browser, OLD_PASSWORD, NEW_PASSWORD).await;
    until(|| app.mail.attempts() == 1).await;
    assert_eq!(kinds(&app, &browser).await, ["password_changed"]);

    // No address, or no mailer at all: the list is what there is.
    let bob = account(&app, "bob", None, Role::User).await;
    let browser = app.session_for(bob.id);
    change_password(&app, &browser, OLD_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(kinds(&app, &browser).await, ["password_changed"]);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(app.mail.attempts(), 1);

    let app = TestApp::new(Policy::Production);
    let carol = account(&app, "carol", Some("carol@example.org"), Role::User).await;
    let browser = app.session_for(carol.id);
    change_password(&app, &browser, OLD_PASSWORD, NEW_PASSWORD).await;
    assert_eq!(kinds(&app, &browser).await, ["password_changed"]);
}

/// A copied session that filled the queue of the reset mails could otherwise drop the notice.
#[tokio::test]
async fn a_change_waits_in_the_database_until_the_mailer_looks() {
    let app = TestApp::with_stalled_mail(Policy::Production, 1);
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let browser = app.session_for(alice.id);
    change_password(&app, &browser, OLD_PASSWORD, NEW_PASSWORD).await;
    let now = stuffcloud_app::state::Clock::now_millis(&*app.clock);
    let due = app.db.due_notices(Round::First, 10, now).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].user_id, alice.id);
    assert_eq!(due[0].change.kind, SignInChange::PasswordChanged);
}

#[tokio::test]
async fn a_token_reads_the_changes_of_its_own_account_with_the_scope_only() {
    let app = TestApp::new(Policy::Production);
    let alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let browser = app.session_for(alice.id);
    change_password(&app, &browser, OLD_PASSWORD, NEW_PASSWORD).await;
    let reads = app.token_for(alice.id, "reads", &["account:read"], None);
    let list = app
        .call(Method::GET, CHANGES, &[bearer(&reads)], None)
        .await;
    assert_eq!(list.status, 200, "{}", list.text());
    // Newest first: the token itself, made by the operator, then the password.
    assert_eq!(list.json()["changes"][0]["kind"], "api_token_created");
    assert_eq!(list.json()["changes"][1]["kind"], "password_changed");
    let sites = app.token_for(alice.id, "sites", &["sites:read"], None);
    app.call(Method::GET, CHANGES, &[bearer(&sites)], None)
        .await
        .assert_problem(403, "forbidden");
    app.call(Method::GET, CHANGES, &[], None)
        .await
        .assert_problem(401, "unauthenticated");
}
