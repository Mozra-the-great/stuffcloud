//! The time in which an account may lack the second factor the instance asks for (#566, ADR 0080), through the whole router with
//! real logins and the clock of the app:
//!
//! - up to the last moment a login leads to the set-up; after it the right password gets an answer that says to ask an admin and no
//!   session, and a wrong one gets what it always gets;
//! - a session from before can log out and nothing else, a token waits as before, and a reset link changes the password only;
//! - sites and edit links go on, and a passkey or an app is never asked;
//! - an admin sees the date and who is locked, and gives a new time; nobody does that for themselves, and no token does it.
//!
//! What counts and when is tested in `stuffcloud_db` (`factor_times_tests.rs`), every route in `authz.rs`.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::resource::rfc3339;
use stuffcloud_app::site_work::keep_time;
use stuffcloud_core::session::{HOUR_MS, Role};

use crate::accounts::login;
use crate::common::{Browser, EPOCH, Policy, Reply, TestApp, bearer, csrf_headers};
use crate::hosted::{GARDEN, Hosted};
use crate::required_factor::{ask_within, entered, person, read, set_up, use_up_the_time};
use crate::second_factor::{PASSPHRASE, enrol, post};
use crate::totp_secrets::broken;

const OVERDUE: &str = "second-factor-overdue";
const SETUP: &str = "second-factor-setup-required";
const SESSION: &str = "/api/v1/auth/session";
const SESSIONS: &str = "/api/v1/auth/sessions";
const STATE: &str = "/api/v1/account/second-factor";
const ALICE: &str = "/api/v1/admin/users/alice";
const RELEASE: &str = "/api/v1/admin/users/alice/second-factor/release";
const DAY: i64 = 24 * HOUR_MS;

/// The app runs for `ms`, with a look every hour.
async fn run(app: &TestApp, ms: i64) {
    let mut left = ms;
    while left > 0 {
        let step = left.min(HOUR_MS);
        app.clock.advance(step);
        keep_time(&app.state).await.unwrap();
        left -= step;
    }
}

/// What a query counts.
pub(crate) fn count(app: &TestApp, query: &str) -> i64 {
    rusqlite::Connection::open(app.dir.path().join("test.sqlite3"))
        .unwrap()
        .query_row(query, [], |row| row.get(0))
        .unwrap()
}

/// An instance that gives everybody a day, from now on, with the admin `root` who has a factor.
async fn instance() -> (TestApp, Browser) {
    let app = TestApp::frozen(Policy::Production);
    let root = enrol(&app, "root").await;
    app.sql("UPDATE users SET role = 'admin' WHERE login = 'root'");
    ask_within(&app, "everybody", 1);
    (app, root.browser)
}

/// A session of `root` that has just confirmed itself.
fn fresh(app: &TestApp) -> Browser {
    let login = stuffcloud_core::account::Login::parse("root").unwrap();
    app.session_for(app.db.user_by_login(&login).unwrap().unwrap().id)
}

async fn meta(app: &TestApp) -> Value {
    let reply = read(app, &fresh(app), ALICE).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    reply.json()["meta"].clone()
}

async fn release(app: &TestApp, browser: &Browser, query: &str) -> Reply {
    let path = format!("{RELEASE}{query}");
    post(app, &path, &browser.write_headers(), None).await
}

#[tokio::test]
async fn the_last_moment_and_the_first_one_after_it() {
    let (app, _root) = instance().await;
    let (user, _browser) = person(&app, "alice", Role::User).await;
    keep_time(&app.state).await.unwrap();
    let end = rfc3339(EPOCH + DAY).unwrap();
    assert_eq!(meta(&app).await["second_factor_until"], json!(end));
    run(&app, DAY - 1).await;
    let reply = login(&app, "alice", PASSPHRASE).await;
    assert_eq!(reply.json()["second_factor_setup_required"], true);
    assert_eq!(reply.json()["second_factor_overdue"], false);
    let browser = entered(&app, &reply, &user);
    let before = entered(&app, &login(&app, "alice", PASSPHRASE).await, &user);
    let state = read(&app, &browser, STATE).await.json();
    assert_eq!(state["set_up_until"], json!(end));
    assert_eq!(meta(&app).await["second_factor_overdue"], false);

    run(&app, 1).await;
    let reply = login(&app, "alice", PASSPHRASE).await;
    let problem = reply.problem(403, OVERDUE);
    let detail = problem["detail"].as_str().unwrap();
    assert!(detail.contains("until an admin releases it"), "{detail}");
    assert_eq!(reply.set_cookies(), [""; 0]);
    let shown = meta(&app).await;
    assert_eq!(shown["second_factor_overdue"], true);
    // Whoever does not know the password learns nothing, neither from the status nor from the words.
    let wrong = login(&app, "alice", "not the passphrase").await;
    let nobody = login(&app, "nobody", "not the passphrase").await;
    assert_eq!(
        wrong.problem(401, "invalid-credentials"),
        nobody.problem(401, "invalid-credentials")
    );

    for browser in [&before, &browser] {
        read(&app, browser, STATE)
            .await
            .assert_problem(403, OVERDUE);
        let session = read(&app, browser, SESSION).await.json();
        assert_eq!(session["authenticated"], true);
        assert_eq!(session["second_factor_overdue"], true);
        for path in ["/api/v1/account/totp", "/api/v1/auth/step-up"] {
            let body = json!({"password": PASSPHRASE});
            post(&app, path, &browser.write_headers(), Some(&body))
                .await
                .assert_problem(403, OVERDUE);
        }
        app.call(
            Method::DELETE,
            "/api/v1/account",
            &browser.write_headers(),
            None,
        )
        .await
        .assert_problem(403, OVERDUE);
    }
    // Signing out everywhere takes nothing else along.
    for along in ["revoke_tokens=true", "end_edit_links=true"] {
        let path = format!("{SESSIONS}?{along}");
        app.call(Method::DELETE, &path, &before.write_headers(), None)
            .await
            .assert_problem(403, OVERDUE);
        assert_eq!(
            read(&app, &before, SESSION).await.json()["authenticated"],
            true
        );
    }
    let headers = browser.write_headers();
    let out = app.call(Method::DELETE, SESSION, &headers, None).await;
    assert!(out.status.is_success(), "{}", out.text());
    let headers = before.write_headers();
    let out = app.call(Method::DELETE, SESSIONS, &headers, None).await;
    assert!(out.status.is_success(), "{}", out.text());
    let denied = app.db.audit_log().unwrap();
    let count = |action: &str| denied.iter().filter(|row| row.action == action).count();
    assert_eq!(count("login.second_factor_overdue"), 1);
    assert_eq!(count("user.second_factor_overdue"), 1);
    let metrics = app.get("/metrics").await.text();
    assert!(metrics.contains("reason=\"second_factor_overdue\""));
}

/// The right password is not booked as a success either: a guesser who owns such an account would clear the count of failures.
#[tokio::test]
async fn the_answer_does_not_reset_the_count_of_wrong_passwords() {
    let (app, _root) = instance().await;
    let _alice = person(&app, "alice", Role::User).await;
    use_up_the_time(&app, "root");
    let mut refused = false;
    for _attempt in 0..40 {
        let wrong = login(&app, "alice", "not the passphrase").await;
        if wrong.status == 429 {
            refused = true;
            break;
        }
        let right = login(&app, "alice", PASSPHRASE).await;
        assert!([403, 429].contains(&right.status.as_u16()));
    }
    assert!(refused);
}

/// A token does what it did while the factor could be set up: nothing, and its answer says no more than then.
#[tokio::test]
async fn a_token_learns_nothing_new() {
    let (app, _root) = instance().await;
    let (user, _browser) = person(&app, "alice", Role::User).await;
    let secret = app.token_for(user.id, "backup", &["account:write"], None);
    let with = async || {
        app.call(Method::GET, STATE, &[bearer(&secret)], None)
            .await
            .problem(403, SETUP)
    };
    let before = with().await;
    use_up_the_time(&app, "root");
    assert_eq!(with().await, before);
}

/// A new password from a reset link proves who has the mailbox, not a second factor.
#[tokio::test]
async fn a_reset_link_changes_the_password_and_opens_nothing() {
    let (app, root) = instance().await;
    let _alice = person(&app, "alice", Role::User).await;
    use_up_the_time(&app, "root");
    let path = format!("{ALICE}/password-reset");
    let made = post(&app, &path, &root.write_headers(), None).await;
    assert_eq!(made.status, 201, "{}", made.text());
    let url = made.json()["link"].as_str().unwrap().to_owned();
    let token = url.split("#token=").nth(1).unwrap();
    let new = "a completely different passphrase";
    let body = json!({"token": token, "password": new});
    let path = "/api/v1/auth/password-reset";
    let changed = post(&app, path, &csrf_headers(), Some(&body)).await;
    assert!(changed.status.is_success(), "{}", changed.text());
    login(&app, "alice", new).await.assert_problem(403, OVERDUE);
}

#[tokio::test]
async fn an_admin_gives_a_new_time_of_the_same_length() {
    let (app, _root) = instance().await;
    let (user, _browser) = person(&app, "alice", Role::User).await;
    keep_time(&app.state).await.unwrap();
    run(&app, DAY - 1).await;
    let before = entered(&app, &login(&app, "alice", PASSPHRASE).await, &user);
    run(&app, 1).await;
    let dry = release(&app, &fresh(&app), "?dry_run=true").await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(dry.json()["dry_run"], true);
    // The one from before the end, and the first one, whose own time is over but whose row is still there.
    assert_eq!(dry.json()["ended_sessions"], 2);
    assert_eq!(
        dry.json()["resource"]["meta"]["second_factor_overdue"],
        false
    );
    assert_eq!(meta(&app).await["second_factor_overdue"], true);
    release(&app, &fresh(&app), "?dry=true")
        .await
        .assert_problem(400, "bad-request");

    let done = release(&app, &fresh(&app), "").await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(done.json()["result"], "updated");
    assert_eq!(done.json()["ended_sessions"], 2);
    let end = rfc3339(EPOCH + 2 * DAY).unwrap();
    assert_eq!(meta(&app).await["second_factor_until"], json!(end));
    assert_eq!(
        release(&app, &fresh(&app), "").await.json()["result"],
        "unchanged"
    );
    let released: Vec<_> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|row| row.action == "user.second_factor_released")
        .map(|row| (row.kind, row.key))
        .collect();
    assert_eq!(released, [("user".to_owned(), user.id.to_string())]);

    keep_time(&app.state).await.unwrap();
    run(&app, DAY - 1).await;
    assert_eq!(meta(&app).await["second_factor_overdue"], false);
    run(&app, 1).await;
    assert_eq!(meta(&app).await["second_factor_overdue"], true);
    let _done = release(&app, &fresh(&app), "").await;
    let reply = login(&app, "alice", PASSPHRASE).await;
    let entered = entered(&app, &reply, &user);
    let (_secret, _browser) = set_up(&app, &entered).await;
    let shown = meta(&app).await;
    assert_eq!(shown["second_factor_overdue"], false);
    assert_eq!(shown.get("second_factor_until"), None);
    // The session from before the end is none any more: it would have got the new time too.
    let session = read(&app, &before, SESSION).await.json();
    assert_eq!(session["authenticated"], false);
}

/// Who may do it: an admin with a fresh proof, for somebody else.
#[tokio::test]
async fn who_releases_whom() {
    let (app, root) = instance().await;
    let (_user, browser) = person(&app, "alice", Role::Admin).await;
    use_up_the_time(&app, "root");
    release(&app, &browser, "")
        .await
        .assert_problem(403, OVERDUE);
    let own = "/api/v1/admin/users/root/second-factor/release";
    post(&app, own, &root.write_headers(), None)
        .await
        .assert_problem(409, "own-account");
    for name in ["nobody", "robot", "-"] {
        let _robot = (name == "robot").then(|| app.service_token("robot", Role::User, &[]));
        let path = format!("/api/v1/admin/users/{name}/second-factor/release");
        post(&app, &path, &root.write_headers(), None)
            .await
            .assert_problem(404, "not-found");
    }
    let scoped = app.service_token("admin-robot", Role::Admin, &["admin:users:write"]);
    let mut headers = csrf_headers();
    headers.push(bearer(&scoped));
    post(&app, RELEASE, &headers, None)
        .await
        .assert_problem(403, "forbidden");
    app.clock
        .advance(stuffcloud_core::second_factor::STEP_UP_MS + 1);
    release(&app, &root, "")
        .await
        .assert_problem(403, "step-up-required");
    // Nobody but the operator is left to open the first one again, so the last admin is not locked.
    app.sql("UPDATE users SET disabled_at = 1 WHERE login = 'root'");
    assert_eq!(read(&app, &browser, STATE).await.status, 200);
    let session = read(&app, &browser, SESSION).await.json();
    assert_eq!(session["second_factor_overdue"], false);
    assert_eq!(session["second_factor_setup_required"], true);
}

/// The setting says how many it locks at once, when their time was used up before.
#[tokio::test]
async fn turning_it_on_again_says_who_is_locked() {
    let (app, root) = instance().await;
    let _alice = person(&app, "alice", Role::User).await;
    let _bob = person(&app, "bob", Role::User).await;
    use_up_the_time(&app, "bob");
    let body = json!({"required_for": "everybody", "deadline_days": 2});
    let path = "/api/v1/settings/second-factor?dry_run=true";
    let reply = app
        .call(Method::PUT, path, &root.write_headers(), Some(&body))
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(
        reply.json()["factor_demand"],
        json!({"to_set_up": 2, "without_password": 0, "locked": 1})
    );
    for (days, accepted) in [(0, false), (1, true), (365, true), (366, false)] {
        let body = json!({"required_for": "everybody", "deadline_days": days});
        let reply = app
            .call(Method::PUT, path, &root.write_headers(), Some(&body))
            .await;
        assert_eq!(reply.status == 200, accepted, "{days}: {}", reply.text());
    }
}

/// What the account hosts stays, and whoever has an edit link goes on writing.
#[tokio::test]
async fn sites_and_edit_links_of_a_locked_account_go_on() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let link = hosted.link(GARDEN).await;
    ask_within(&hosted.app, "everybody", 1);
    hosted.app.sql(
        "INSERT INTO credentials (user_id, kind, data, created_at)
         SELECT id, 'password', 'x', 0 FROM users WHERE login = 'alice'",
    );
    use_up_the_time(&hosted.app, "root");
    hosted.get(GARDEN).await.assert_problem(403, OVERDUE);
    // What the account hosts goes on, and so does whoever has an edit link.
    let changed = hosted
        .change_with(&link, &crate::edit_links::linked("two"))
        .await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    keep_time(&hosted.app.state).await.unwrap();
    let online = count(
        &hosted.app,
        "SELECT COUNT(*) FROM sites WHERE state = 'published'",
    );
    assert_eq!(online, 1);
}

/// While nobody can set up an authenticator app or a passkey, nobody loses time (ADR 0077, decision 9).
#[tokio::test]
async fn no_time_passes_while_nobody_can_set_up_a_factor() {
    // A passkey needs a domain name.
    for (origin, passkeys) in [
        ("https://app.example.com", true),
        ("https://192.0.2.7", false),
    ] {
        for key_works in [true, false] {
            let app = TestApp::at(origin);
            let _alice = person(&app, "alice", Role::User).await;
            ask_within(&app, "everybody", 1);
            let state = if key_works {
                app.state.clone()
            } else {
                app.state.clone().with_vault(broken())
            };
            for _hour in 0..=24 {
                keep_time(&state).await.unwrap();
                app.clock.advance(HOUR_MS);
            }
            let over = count(
                &app,
                "SELECT COUNT(*) FROM factor_times WHERE over_at IS NOT NULL",
            ) == 1;
            assert_eq!(over, key_works || passkeys, "{origin} {key_works}");
        }
    }
}
