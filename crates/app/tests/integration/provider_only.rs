//! Accounts that log in through the sign-in provider only (#526, ADR 0081), through the whole router against a provider on a socket:
//!
//! - an admin restricts an account: what it had is gone, no request sets anything up again, and the provider still opens it;
//! - `access_days` after the last login there its sessions are over and its tokens wait, and the next login wakes the tokens;
//! - who cannot be restricted, and that nobody does it with an API token or an old session;
//! - accounts that a first login makes can be restricted from the start.
//!
//! The rules in every order of writes, and each way in for itself: `crates/db/src/provider_only_tests.rs`.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::state::Clock;
use stuffcloud_core::api_token::DAY_MS;
use stuffcloud_core::second_factor::STEP_UP_MS;
use stuffcloud_core::session::Role;

use crate::accounts::login;
use crate::common::{Browser, Policy, Reply, TestApp, bearer, csrf_headers};
use crate::mail::account;
use crate::oidc::{IDENTITIES, PASSPHRASE, STEP_UP, STEP_UP_OPTIONS, Sso, browser_of};
use crate::second_factor::{PASSWORD, TOTP, post, rotated};

const GROUP: &str = "/api/v1/settings/provider-only";
const ACCOUNT: &str = "/api/v1/account";
const TOKENS: &str = "/api/v1/tokens";
const WAITS: &str = "provider-login-required";
const RESTRICTED: &str = "provider-only";

fn sign_in_of(login: &str) -> String {
    format!("/api/v1/admin/users/{login}/sign-in")
}

async fn put(
    app: &TestApp,
    headers: &[(String, String)],
    path: &str,
    provider_only: bool,
) -> Reply {
    let body = json!({"provider_only": provider_only});
    app.call(Method::PUT, path, headers, Some(&body)).await
}

async fn read(app: &TestApp, headers: &[(String, String)], path: &str) -> Reply {
    app.call(Method::GET, path, headers, None).await
}

/// A session of the admin that just proved who it is.
fn admin(sso: &Sso) -> Browser {
    sso.app.session_for(sso.admin.session.user.id)
}

async fn restrict(sso: &Sso, login: &str) -> Value {
    let headers = admin(sso).write_headers();
    let reply = put(&sso.app, &headers, &sign_in_of(login), true).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    reply.json()
}

/// Everything a person or an admin can ask for to get another way in.
#[tokio::test]
async fn only_the_provider_opens_a_restricted_account() {
    let sso = Sso::new().await;
    let app = &sso.app;
    let (id, before) = sso.linked("alice", Role::User, "alice").await;
    let _token = app.token_for(id, "backup", &["tokens:read"], None);
    let root = admin(&sso).write_headers();
    let path = sign_in_of("alice");
    let free = read(app, &root, &path).await;
    assert_eq!(free.status, 200, "{}", free.text());
    let tag = free.header("etag").unwrap().to_owned();
    assert_eq!(
        free.json(),
        json!({"provider_only": false, "meta": {"etag": tag, "login": "alice"}})
    );

    let plan = put(app, &root, &format!("{path}?dry_run=true"), true).await;
    assert_eq!(plan.status, 200, "{}", plan.text());
    assert_eq!(login(app, "alice", PASSPHRASE).await.status, 200);
    let mut with_tag = root.clone();
    with_tag.push(("if-match".to_owned(), tag.clone()));
    let done = put(app, &with_tag, &path, true).await;
    assert_eq!(done.status, 200, "{}", done.text());
    put(app, &with_tag, &path, true)
        .await
        .assert_problem(412, "precondition-failed");
    let (plan, done) = (plan.json(), done.json());
    assert_eq!(
        (&plan["dry_run"], &done["dry_run"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(plan["removed"], done["removed"]);
    assert_eq!(
        done["removed"],
        json!({"password": true, "authenticator": false, "recovery_codes": 0, "passkeys": 0, "reset_link": false})
    );
    assert_eq!(
        done["diff"],
        json!([{"pointer": "/provider_only", "before": false, "after": true}])
    );
    // The one from the link, and that of the login after the plan.
    assert_eq!(
        (&plan["ended_sessions"], &done["ended_sessions"]),
        (&json!(1), &json!(2))
    );
    assert_eq!(done["waiting_tokens"], 0);
    assert_eq!(done["second_factor_left_to_provider"], false);
    assert!(done.get("affected_tokens").is_none());
    let resource = read(app, &root, &path).await;
    assert_ne!(resource.header("etag").unwrap(), tag);
    assert_eq!(resource.json(), done["resource"]);
    let account = read(app, &root, "/api/v1/admin/users/alice").await.json();
    assert_eq!(
        (
            &account["meta"]["provider_only_since"],
            &account["meta"]["provider_access_until"]
        ),
        (
            &done["resource"]["meta"]["since"],
            &done["resource"]["meta"]["access_until"]
        )
    );

    read(app, &before.read_headers(), ACCOUNT)
        .await
        .assert_problem(401, "unauthenticated");
    login(app, "alice", PASSPHRASE)
        .await
        .assert_problem(401, "invalid-credentials");
    let link = "/api/v1/admin/users/alice/password-reset";
    post(app, link, &root, None)
        .await
        .assert_problem(409, RESTRICTED);

    let alice = sso
        .enters(&json!({"sub": "alice", "auth_time": sso.provider.now()}))
        .await;
    let profile = read(app, &alice.read_headers(), ACCOUNT).await.json();
    assert_eq!(profile["provider_only"], true);
    assert_eq!(profile["has_password"], false);
    assert_eq!(
        profile["provider_access_until"],
        account["meta"]["provider_access_until"]
    );
    for path in [TOTP, "/api/v1/account/passkeys/options"] {
        post(app, path, &alice.write_headers(), None)
            .await
            .assert_problem(409, RESTRICTED);
    }
    let identity = app.db.identities(id).unwrap()[0].id;
    app.call(
        Method::DELETE,
        &format!("{IDENTITIES}/{identity}"),
        &alice.write_headers(),
        None,
    )
    .await
    .assert_problem(409, "last-login-method");
    let change = json!({"current_password": PASSPHRASE, "new_password": "a brand new passphrase"});
    let refused = post(app, PASSWORD, &alice.write_headers(), Some(&change)).await;
    assert!(refused.status.is_client_error(), "{}", refused.text());
    assert!(app.db.password_hash(id).unwrap().is_none());
}

/// The confirmation before something important goes through the provider too, and counts as a login there.
#[tokio::test]
async fn the_confirmation_goes_through_the_provider() {
    let sso = Sso::new().await;
    let (_id, _browser) = sso.linked("alice", Role::User, "alice").await;
    let _done = restrict(&sso, "alice").await;
    let alice = sso
        .enters(&json!({"sub": "alice", "auth_time": sso.provider.now()}))
        .await;
    sso.app.clock.advance(STEP_UP_MS + 1);
    let spec = json!({"scopes": ["sites:read"], "expires_at": null});
    let make = async |browser: &Browser| {
        let path = format!("{TOKENS}/new");
        let headers = browser.write_headers();
        sso.app
            .call(Method::PUT, &path, &headers, Some(&spec))
            .await
    };
    make(&alice).await.assert_problem(403, "step-up-required");
    let body = json!({"password": PASSPHRASE});
    let password = "/api/v1/auth/step-up";
    let refused = post(&sso.app, password, &alice.write_headers(), Some(&body)).await;
    refused.assert_problem(422, "validation-failed");
    let claims = json!({"sub": "alice", "auth_time": sso.provider.now()});
    let answer = sso.answer_for(STEP_UP_OPTIONS, &alice, &claims).await;
    let granted = post(&sso.app, STEP_UP, &alice.write_headers(), Some(&answer)).await;
    let alice = rotated(&alice, &granted);
    assert_eq!(make(&alice).await.status, 201);
}

/// Somebody leaves: locked at the provider, the account is closed here after the days, whatever is open or automated.
#[tokio::test]
async fn whoever_is_locked_at_the_provider_is_out_after_the_days() {
    let sso = Sso::new().await;
    let app = &sso.app;
    let (id, _browser) = sso.linked("alice", Role::User, "alice").await;
    let secret = app.token_for(id, "backup", &["tokens:read", "account:read"], None);
    let service = app.service_token("robot", Role::User, &["sites:read"]);
    let _done = restrict(&sso, "alice").await;
    let days = json!({"access_days": 2, "new_accounts": false});
    let headers = admin(&sso).write_headers();
    let set = app.call(Method::PUT, GROUP, &headers, Some(&days)).await;
    assert_eq!(set.status, 201, "{}", set.text());
    let alice = sso.enters(&json!({"sub": "alice"})).await;
    let token = [bearer(&secret)];
    // Sessions are over after minutes without use here: so the login is made older instead of the clock later.
    let database = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
    let older = database
        .execute(
            "UPDATE users SET provider_seen_at = provider_seen_at - ?1 WHERE id = ?2",
            (2 * DAY_MS - 1, id),
        )
        .unwrap();
    assert_eq!(older, 1);
    for headers in [&alice.read_headers()[..], &token] {
        let reply = read(app, headers, ACCOUNT).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
    }

    app.clock.advance(1);
    read(app, &alice.read_headers(), ACCOUNT)
        .await
        .assert_problem(401, "unauthenticated");
    for path in [ACCOUNT, TOKENS] {
        let problem = read(app, &token, path).await.problem(403, WAITS);
        assert_eq!(
            problem["detail"],
            "this API token waits: its owner has to log in through the sign-in provider in a browser, then the token works again; nothing was changed"
        );
    }
    assert_eq!(read(app, &token, "/api/v1/features").await.status, 200);
    // Automation that must not depend on a person has an account of its own.
    let reply = read(app, &[bearer(&service)], "/api/v1/sites").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    // The admin sees it, with the time that has passed.
    let root = admin(&sso).read_headers();
    let state = read(app, &root, &sign_in_of("alice")).await.json();
    assert!(state["meta"]["access_until"].is_string());

    // She was only on holiday.
    let _alice = sso.enters(&json!({"sub": "alice"})).await;
    assert_eq!(read(app, &token, ACCOUNT).await.status, 200);
}

/// The clock was 30 days ahead when she logged in, and she is locked at the provider since. Nothing works, also when that day comes: the
/// next request with her token forgets the login, or else the cleaning.
#[tokio::test]
async fn a_login_from_the_future_does_not_count_when_its_day_comes() {
    for cleaned in [false, true] {
        let sso = Sso::new().await;
        let app = &sso.app;
        let (id, _browser) = sso.linked("alice", Role::User, "alice").await;
        let secret = app.token_for(id, "backup", &["account:read"], None);
        let _done = restrict(&sso, "alice").await;
        let database = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
        let ahead = database
            .execute(
                "UPDATE users SET provider_seen_at = provider_seen_at + ?1 WHERE id = ?2",
                (30 * DAY_MS, id),
            )
            .unwrap();
        assert_eq!(ahead, 1);
        // It is no time until which she had access.
        let root = admin(&sso).read_headers();
        let state = read(app, &root, &sign_in_of("alice")).await.json();
        assert!(state["meta"]["since"].is_string(), "{state}");
        assert!(state["meta"].get("access_until").is_none(), "{state}");
        let person = read(app, &root, "/api/v1/admin/users/alice").await.json();
        let until = person["meta"].get("provider_access_until");
        assert!(until.is_none(), "{person}");

        let token = [bearer(&secret)];
        if cleaned {
            let _purged = stuffcloud_app::maintenance::purge_once(&app.state).await;
        } else {
            let _waits = read(app, &token, ACCOUNT).await.problem(403, WAITS);
        }
        app.clock.advance(30 * DAY_MS);
        let _waits = read(app, &token, ACCOUNT).await.problem(403, WAITS);
        let _alice = sso.enters(&json!({"sub": "alice"})).await;
        assert_eq!(read(app, &token, ACCOUNT).await.status, 200);
    }
}

/// Lifted while the token did not wait: it goes on without an end, and the dry run and the answer say so.
#[tokio::test]
async fn lifting_counts_the_tokens_that_go_on() {
    let sso = Sso::new().await;
    let app = &sso.app;
    let (id, _browser) = sso.linked("alice", Role::User, "alice").await;
    let secret = app.token_for(id, "backup", &["account:read"], None);
    let done = restrict(&sso, "alice").await;
    assert_eq!(done["continuing_tokens"], 0);
    let headers = admin(&sso).write_headers();
    let dry = format!("{}?dry_run=true", sign_in_of("alice"));
    for (path, dry_run) in [(dry, true), (sign_in_of("alice"), false)] {
        let lifted = put(app, &headers, &path, false).await;
        assert_eq!(lifted.status, 200, "{}", lifted.text());
        let answer = lifted.json();
        assert_eq!(answer["dry_run"], dry_run);
        assert_eq!(answer["continuing_tokens"], 1);
        assert_eq!(answer["waiting_tokens"], 0);
        assert!(answer.get("affected_tokens").is_none(), "{answer}");
    }
    app.clock.advance(400 * DAY_MS);
    let reply = read(app, &[bearer(&secret)], ACCOUNT).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
}

/// Lifted while the token waited: nobody logged in for it, so it does not work again.
#[tokio::test]
async fn lifting_names_the_tokens_it_revokes_and_leads_to_a_password() {
    let sso = Sso::new().await;
    let app = &sso.app;
    let (id, _browser) = sso.linked("alice", Role::User, "alice").await;
    let secret = app.token_for(id, "backup", &["tokens:read"], None);
    let _done = restrict(&sso, "alice").await;
    app.clock.advance(7 * DAY_MS);
    let headers = admin(&sso).write_headers();
    let same = put(app, &headers, &sign_in_of("alice"), true).await;
    assert_eq!(same.json()["result"], "unchanged");
    assert_eq!(same.json()["waiting_tokens"], 1);
    let lifted = put(app, &headers, &sign_in_of("alice"), false).await;
    assert_eq!(lifted.status, 200, "{}", lifted.text());
    let answer = lifted.json();
    assert_eq!(answer["affected_tokens"][0]["meta"]["name"], "backup");
    assert_eq!(answer["continuing_tokens"], 0);
    assert_eq!(answer["resource"]["provider_only"], false);
    assert!(answer["resource"]["meta"].get("since").is_none());
    assert!(!lifted.text().contains(secret.expose().as_str()));
    read(app, &[bearer(&secret)], TOKENS)
        .await
        .assert_problem(401, "unauthenticated");
    let link = "/api/v1/admin/users/alice/password-reset";
    let made = post(app, link, &headers, None).await;
    assert_eq!(made.status, 201, "{}", made.text());
}

#[tokio::test]
async fn who_cannot_be_restricted_and_by_whom() {
    let sso = Sso::new().await;
    let app = &sso.app;
    let _alice = sso.linked("alice", Role::User, "alice").await;
    let _bob = account(app, "bob", None, Role::User).await;
    let service = app.service_token("robot", Role::Admin, &["admin:users:write"]);
    let root = admin(&sso);
    let _linked = sso.link(&root, &json!({"sub": "root"})).await;
    let headers = admin(&sso).write_headers();
    for (login, status, slug) in [
        ("nobody", 404, "not-found"),
        ("No-Login", 404, "not-found"),
        ("robot", 404, "not-found"),
        ("bob", 409, "no-linked-provider"),
        ("root", 409, "last-admin"),
    ] {
        put(app, &headers, &sign_in_of(login), true)
            .await
            .assert_problem(status, slug);
    }
    let second = account(app, "second", None, Role::Admin).await;
    for wanted in [true, false] {
        let own = put(app, &headers, &sign_in_of("root"), wanted).await;
        if wanted {
            own.assert_problem(409, "own-account");
        } else {
            assert_eq!(own.json()["result"], "unchanged");
        }
    }
    let by_second = app.session_for(second.id).write_headers();
    let other = put(app, &by_second, &sign_in_of("root"), true).await;
    assert_eq!(other.status, 200, "{}", other.text());
    // Now the second one is the last with a password.
    put(app, &by_second, &sign_in_of("second"), true)
        .await
        .assert_problem(409, "last-admin");

    let mut by_token = csrf_headers();
    by_token.push(bearer(&service));
    put(app, &by_token, &sign_in_of("alice"), true)
        .await
        .assert_problem(403, "forbidden");
    for body in [
        json!({}),
        json!({"provider_only": "yes"}),
        json!({"provider_only": true, "x": 1}),
    ] {
        let path = sign_in_of("alice");
        let reply = app.call(Method::PUT, &path, &by_second, Some(&body)).await;
        reply.assert_problem(422, "validation-failed");
    }
    // Last: it ends the sessions that began after it.
    let old = app
        .session_created_at(second.id, app.clock.now_millis() - STEP_UP_MS - 1)
        .write_headers();
    put(app, &old, &sign_in_of("alice"), true)
        .await
        .assert_problem(403, "step-up-required");
}

/// A second factor that the instance asks for is the business of the provider now, and the answer says so.
#[tokio::test]
async fn the_answer_says_that_no_second_factor_is_asked_any_more() {
    let sso = Sso::new().await;
    let _alice = sso.linked("alice", Role::User, "alice").await;
    let (_id, root) = sso.linked("second", Role::Admin, "second").await;
    let (_secret, root) = crate::required_factor::set_up(&sso.app, &root).await;
    crate::required_factor::ask(&sso.app, "everybody");
    let path = sign_in_of("alice");
    let done = put(&sso.app, &root.write_headers(), &path, true).await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(done.json()["second_factor_left_to_provider"], true);
    let (_begun, reply) = sso.log_in(&json!({"sub": "alice"})).await;
    assert_eq!(reply.json()["second_factor_setup_required"], false);
}

#[tokio::test]
async fn new_accounts_begin_restricted_when_the_setting_says_so() {
    let sso = Sso::new().await;
    let app = &sso.app;
    for (name, new_accounts) in [("alice", false), ("bob", true)] {
        let headers = admin(&sso).write_headers();
        let body = json!({"access_days": 7, "new_accounts": new_accounts});
        let set = app.call(Method::PUT, GROUP, &headers, Some(&body)).await;
        assert!(set.status.is_success(), "{}", set.text());
        let claims = json!({"sub": name, "preferred_username": name});
        let browser = sso.enters(&claims).await;
        let profile = read(app, &browser.read_headers(), ACCOUNT).await.json();
        assert_eq!(profile["provider_only"], new_accounts, "{name}");
        assert_eq!(profile.get("provider_access_until").is_some(), new_accounts);
    }
}

/// The group refuses what no instance should have, and no token writes it.
#[tokio::test]
async fn the_group_has_bounds_and_wants_a_person() {
    let sso = Sso::new().await;
    let app = &sso.app;
    let headers = admin(&sso).write_headers();
    for (days, status) in [(0, 422), (1, 201), (90, 200), (91, 422)] {
        let body = json!({"access_days": days, "new_accounts": false});
        let reply = app.call(Method::PUT, GROUP, &headers, Some(&body)).await;
        assert_eq!(reply.status, status, "{days}: {}", reply.text());
    }
    let service = app.service_token("robot", Role::Admin, &["admin:settings:write"]);
    let mut by_token = csrf_headers();
    by_token.push(bearer(&service));
    let body = json!({"access_days": 90, "new_accounts": false});
    for method in [Method::PUT, Method::DELETE] {
        let body = (method == Method::PUT).then_some(&body);
        let reply = app.call(method, GROUP, &by_token, body).await;
        reply.assert_problem(403, "forbidden");
    }
    let gone = app.call(Method::DELETE, GROUP, &headers, None).await;
    assert!(gone.status.is_success(), "{}", gone.text());
}

/// The copy of the account says since when, and when the provider last vouched for the person.
#[tokio::test]
async fn the_copy_of_the_account_says_it() {
    let sso = Sso::new().await;
    let _alice = sso.linked("alice", Role::User, "alice").await;
    let done = restrict(&sso, "alice").await;
    let claims = json!({"sub": "alice", "auth_time": sso.provider.now()});
    let (_begun, reply) = sso.log_in(&claims).await;
    let alice = browser_of(&sso.app, &reply).await;
    let path = "/api/v1/account/export";
    let copy = post(&sso.app, path, &alice.write_headers(), None).await;
    assert_eq!(copy.status, 200, "{}", copy.text());
    let profile = &copy.json()["profile"];
    assert_eq!(
        profile["provider_only_since"],
        done["resource"]["meta"]["since"]
    );
    assert!(profile["provider_seen_at"].is_string());
}

/// Without a provider in the settings the resource can be read and lifted; the way back in is a reset link.
#[tokio::test]
async fn a_provider_that_is_gone_leaves_the_way_of_an_admin() {
    let sso = Sso::new().await;
    let app = &sso.app;
    let _alice = sso.linked("alice", Role::User, "alice").await;
    let _done = restrict(&sso, "alice").await;
    let headers = admin(&sso).write_headers();
    let settings = "/api/v1/settings/oidc";
    let gone = app.call(Method::DELETE, settings, &headers, None).await;
    assert!(gone.status.is_success(), "{}", gone.text());
    let link = "/api/v1/admin/users/alice/password-reset";
    post(app, link, &headers, None)
        .await
        .assert_problem(409, RESTRICTED);
    let lifted = put(app, &headers, &sign_in_of("alice"), false).await;
    assert_eq!(lifted.status, 200, "{}", lifted.text());
    assert_eq!(post(app, link, &headers, None).await.status, 201);
}

/// The mail with a reset link goes to nobody who could not use it, and the answer is the same as ever.
#[tokio::test]
async fn no_reset_link_is_mailed() {
    let app = TestApp::with_mail(Policy::Production);
    let root = crate::mail::admin(&app).await;
    crate::mail::configure(&app, &root).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let _bob = account(&app, "bob", Some("bob@example.org"), Role::User).await;
    app.sql(
        "INSERT INTO oidc_identities (user_id, issuer, subject, created_at) SELECT id, 'https://id.example.com', 'alice', 1 FROM users WHERE login = 'alice';
         INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
         VALUES ('settings', 'oidc', '{\"issuer\":\"https://id.example.com\"}', 'x', 0, 0)",
    );
    let done = put(&app, &root.write_headers(), &sign_in_of("alice"), true).await;
    assert_eq!(done.status, 200, "{}", done.text());
    let (for_alice, for_bob) = (
        crate::mail::ask(&app, "alice").await,
        crate::mail::ask(&app, "bob").await,
    );
    assert_eq!(
        (for_alice.status, for_alice.text()),
        (for_bob.status, for_bob.text())
    );
    crate::mail::until(|| !app.mail.sent().is_empty()).await;
    let to: Vec<String> = app
        .mail
        .sent()
        .iter()
        .map(|mail| mail.to.to_string())
        .collect();
    assert_eq!(to, ["bob@example.org"]);
}
