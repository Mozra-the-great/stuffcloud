//! The second factor an instance asks for (#514, ADR 0077), through the whole router with real logins:
//!
//! - with the setting on, an account that its password alone logs in to reads its own state, sets a factor up, logs out
//!   and deletes itself; nothing else, with a session or an API token, until it has one (every route: `authz.rs`);
//! - an authenticator app and a passkey both count, and after either the password alone logs in no more; recovery codes
//!   are not a factor of their own, and used-up ones take nothing away;
//! - the setting, a new role, a removed factor and a reset by the operator count at once, for sessions that are open and
//!   for a write that is running;
//! - whoever turns it on needs a factor, so that nobody locks the own account out; the dry run says how many have none;
//!   the host and the first start may, and the admin gets as far as the set-up;
//! - visitors, sites, edit links and service accounts notice nothing.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::totp::Secret;
use stuffcloud_db::{Preconditions, User, WriteContext};

use crate::accounts::{account, cookie, login};
use crate::authenticator::Authenticator;
use crate::common::{APP_ORIGIN, Browser, EPOCH, Policy, Reply, TestApp, bearer, csrf_headers};
use crate::ended::{json_request, while_waiting_to_write};
use crate::hosted::{GARDEN, Hosted};
use crate::passkeys::{log_in, register};
use crate::second_factor::{
    CONFIRM, Enrolled, PASSPHRASE, STEP_MS, STEP_UP, TOTP, challenge_of, enrol, now_digits, post,
    rotated, second,
};

const GROUP: &str = "/api/v1/settings/second-factor";
const SESSION: &str = "/api/v1/auth/session";
const ACCOUNT: &str = "/api/v1/account";
const STATE: &str = "/api/v1/account/second-factor";
const PASSKEYS: &str = "/api/v1/account/passkeys";
/// A route that every account may read, and that is closed to one without its factor.
const CLOSED: &str = "/api/v1/tokens";

const SETUP: &str = "second-factor-setup-required";
/// What only a browser session of the account reads.
const HAS_NONE: &str = "and it has none";

/// The text for an API token does not say that the account has no factor: whoever found the token would know that the password
/// alone opens it.
fn assert_told_less(answer: &str) {
    assert!(answer.contains("this API token waits"), "{answer}");
    assert!(!answer.contains(HAS_NONE), "{answer}");
}

/// The setting as the host or the first start writes it: nobody is asked for a factor of their own.
pub(crate) fn ask(app: &TestApp, whom: &str) {
    ask_within(app, whom, 30);
}

/// The same with a time of `days`.
pub(crate) fn ask_within(app: &TestApp, whom: &str, days: u16) {
    let body = json!({"required_for": whom, "deadline_days": days}).to_string();
    let ctx = WriteContext {
        now: EPOCH,
        actor: None,
        dry_run: false,
    };
    let _written = app
        .db
        .put(
            "settings",
            "second-factor",
            &body,
            &Preconditions::default(),
            &ctx,
        )
        .unwrap();
}

/// Uses up the whole time of everybody but `spared`.
pub(crate) fn use_up_the_time(app: &TestApp, spared: &str) {
    let login = stuffcloud_core::account::Login::parse(spared).unwrap();
    let spared = app.db.user_by_login(&login).unwrap().map(|user| user.id);
    app.sql(
        "INSERT OR REPLACE INTO factor_times (user_id, length_ms, used_ms, running_from)
         SELECT id, 86400000, 86400000, 0 FROM users WHERE kind = 'person'",
    );
    if let Some(id) = spared {
        app.sql(&format!("DELETE FROM factor_times WHERE user_id = {id}"));
    }
}

pub(crate) async fn person(app: &TestApp, name: &str, role: Role) -> (User, Browser) {
    let user = account(app, name, &format!("{name}@example.com"), role, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    (user, browser)
}

pub(crate) async fn read(app: &TestApp, browser: &Browser, path: &str) -> Reply {
    app.call(Method::GET, path, &browser.read_headers(), None)
        .await
}

/// Whether the account behind the session has to set a factor up first, as the session says and as a closed route does.
async fn is_held(app: &TestApp, browser: &Browser) -> bool {
    let session = read(app, browser, SESSION).await.json();
    assert_eq!(session["authenticated"], true, "{session}");
    let held = session["second_factor_setup_required"].as_bool().unwrap();
    let reply = read(app, browser, CLOSED).await;
    if held {
        reply.assert_problem(403, SETUP);
    } else {
        assert_eq!(reply.status, 200, "{}", reply.text());
    }
    held
}

/// Enrols an authenticator app from an open session.
pub(crate) async fn set_up(app: &TestApp, browser: &Browser) -> (Secret, Browser) {
    let begun = post(app, TOTP, &browser.write_headers(), None).await;
    assert_eq!(begun.status, 201, "{}", begun.text());
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    let code = json!({"code": now_digits(app, &secret)});
    let confirmed = post(app, CONFIRM, &browser.write_headers(), Some(&code)).await;
    assert_eq!(confirmed.status, 200, "{}", confirmed.text());
    (secret, rotated(browser, &confirmed))
}

/// The browser that a login left behind; `user` is whose.
pub(crate) fn entered(app: &TestApp, reply: &Reply, user: &User) -> Browser {
    assert_eq!(reply.status, 200, "{}", reply.text());
    let of = |name: &str| {
        stuffcloud_core::token::Token::parse(cookie(reply, name).unwrap().as_bytes()).unwrap()
    };
    Browser {
        session: app.session_for(user.id).session,
        token: of("__Host-stuffcloud-session"),
        csrf: of("__Host-stuffcloud-csrf"),
    }
}

#[tokio::test]
async fn a_login_without_the_factor_gets_as_far_as_setting_one_up() {
    let app = TestApp::frozen(Policy::Production);
    let (user, _) = person(&app, "alice", Role::User).await;
    ask(&app, "everybody");
    let reply = login(&app, "alice", PASSPHRASE).await;
    assert_eq!(reply.json()["second_factor_setup_required"], true);
    let browser = entered(&app, &reply, &user);
    assert!(is_held(&app, &browser).await);
    let refused = read(&app, &browser, CLOSED).await.problem(403, SETUP);
    let detail = refused["detail"].as_str().unwrap();
    assert!(detail.contains("POST /api/v1/account/totp"), "{detail}");

    // What the page of the set-up reads.
    let state = read(&app, &browser, STATE).await;
    assert_eq!(state.status, 200, "{}", state.text());
    assert_eq!(state.json()["required"], true);
    assert_eq!(state.json()["totp"], "off");
    for path in [ACCOUNT, PASSKEYS, "/api/v1/account/identities"] {
        let reply = read(&app, &browser, path).await;
        assert_eq!(reply.status, 200, "{path}: {}", reply.text());
    }

    let (secret, browser) = set_up(&app, &browser).await;
    assert!(!is_held(&app, &browser).await);
    assert_eq!(read(&app, &browser, STATE).await.json()["required"], true);
    // From now on the password alone does not log in.
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "alice").await;
    let reply = second(&app, &challenge, &now_digits(&app, &secret)).await;
    assert_eq!(reply.json()["second_factor_setup_required"], false);
}

/// The older session has to confirm the password first, which stays possible; then it goes on.
#[tokio::test]
async fn an_older_session_confirms_itself_and_sets_one_up() {
    let app = TestApp::frozen(Policy::Production);
    let (_user, browser) = person(&app, "alice", Role::User).await;
    ask(&app, "everybody");
    app.clock
        .advance(stuffcloud_core::second_factor::STEP_UP_MS + 1);
    post(&app, TOTP, &browser.write_headers(), None)
        .await
        .assert_problem(403, "step-up-required");
    let body = json!({"password": PASSPHRASE});
    let granted = post(&app, STEP_UP, &browser.write_headers(), Some(&body)).await;
    let browser = rotated(&browser, &granted);
    let (_secret, browser) = set_up(&app, &browser).await;
    assert!(!is_held(&app, &browser).await);
}

/// A passkey counts because the password alone does not log in to an account that has one, also without an app.
#[tokio::test]
async fn a_passkey_alone_is_a_factor_because_the_password_then_asks_for_it() {
    let app = TestApp::frozen(Policy::Production);
    let (user, _) = person(&app, "alice", Role::User).await;
    ask(&app, "everybody");
    let browser = entered(&app, &login(&app, "alice", PASSPHRASE).await, &user);
    assert!(is_held(&app, &browser).await);
    let mut key = Authenticator::synced(APP_ORIGIN);
    let (made, browser) = register(&app, &browser, &mut key, "Phone").await;
    assert_eq!(
        made["recovery_codes"]["codes"].as_array().unwrap().len(),
        10
    );
    assert!(!is_held(&app, &browser).await);
    let state = read(&app, &browser, STATE).await.json();
    assert_eq!(state["totp"], "off", "no authenticator app: {state}");

    // The right password: no session, a challenge that a passkey answers.
    let reply = login(&app, "alice", PASSPHRASE).await;
    assert_eq!(reply.status, 202, "{}", reply.text());
    assert_eq!(reply.set_cookies(), [""; 0]);
    let methods = reply.json()["methods"].clone();
    assert!(methods.as_array().unwrap().contains(&json!("passkey")));
    let reply = log_in(&app, &mut key).await;
    assert_eq!(reply.json()["second_factor_setup_required"], false);
}

/// Recovery codes stand in for a factor that was lost, for one login each. They are none of their own: the app or the
/// passkey they belong to counts, with ten of them left or none.
#[tokio::test]
async fn recovery_codes_neither_count_nor_take_the_factor_away() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    ask(&app, "everybody");
    for (index, code) in alice.codes.iter().enumerate() {
        let challenge = challenge_of(&app, "alice").await;
        let reply = second(&app, &challenge, code).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let state = reply.json();
        assert_eq!(state["recovery_codes_remaining"], 9 - index);
        assert_eq!(state["second_factor_setup_required"], false);
        let browser = entered(&app, &reply, &alice.user);
        assert!(!is_held(&app, &browser).await);
    }
    // Codes without what they belong to are nothing.
    app.sql("DELETE FROM credentials WHERE kind = 'totp'");
    assert!(is_held(&app, &app.session_for(alice.user.id)).await);
}

#[tokio::test]
async fn the_setting_counts_for_open_sessions_at_once_and_only_for_whom_it_names() {
    let app = TestApp::frozen(Policy::Production);
    let mut browsers = Vec::new();
    for (name, role) in [
        ("alice", Role::User),
        ("mod", Role::Moderator),
        ("root", Role::Admin),
    ] {
        browsers.push(person(&app, name, role).await.1);
    }
    let enrolled = enrol(&app, "carol").await;
    for (whom, held) in [
        ("nobody", [false, false, false]),
        ("administrators", [false, false, true]),
        ("everybody", [true, true, true]),
        ("nobody", [false, false, false]),
    ] {
        ask(&app, whom);
        for (browser, held) in browsers.iter().zip(held) {
            assert_eq!(is_held(&app, browser).await, held, "{whom}");
        }
        assert!(!is_held(&app, &enrolled.browser).await, "{whom}");
    }
}

/// A role that the setting names begins and ends it for the sessions that are open.
#[tokio::test]
async fn a_new_role_counts_at_once() {
    let app = TestApp::frozen(Policy::Production);
    let (_alice, browser) = person(&app, "alice", Role::User).await;
    ask(&app, "administrators");
    assert!(!is_held(&app, &browser).await);
    app.sql("UPDATE users SET role = 'admin' WHERE login = 'alice'");
    assert!(is_held(&app, &browser).await);
    app.sql("UPDATE users SET role = 'user' WHERE login = 'alice'");
    assert!(!is_held(&app, &browser).await);
}

/// The last factor may be removed: a lost phone or a new one is no reason to be stuck with it. What follows is the set-up.
#[tokio::test]
async fn whoever_removes_the_last_factor_sets_up_another() {
    let app = TestApp::frozen(Policy::Production);
    let Enrolled { browser, user, .. } = enrol(&app, "alice").await;
    ask(&app, "everybody");
    let off = app
        .call(Method::DELETE, TOTP, &browser.write_headers(), None)
        .await;
    assert_eq!(off.status, 200, "{}", off.text());
    let browser = rotated(&browser, &off);
    assert!(is_held(&app, &browser).await);
    let (_secret, _browser) = set_up(&app, &browser).await;
    assert!(!is_held(&app, &app.session_for(user.id)).await);
}

/// After `2fa-reset` the password alone logs in, and to nothing else than the set-up.
#[tokio::test]
async fn a_reset_by_the_operator_leads_to_the_set_up() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    ask(&app, "everybody");
    assert!(app.db.reset_second_factor(alice.user.id, EPOCH).unwrap());
    read(&app, &alice.browser, ACCOUNT)
        .await
        .assert_problem(401, "unauthenticated");
    let reply = login(&app, "alice", PASSPHRASE).await;
    let browser = entered(&app, &reply, &alice.user);
    assert!(is_held(&app, &browser).await);
    let (_secret, browser) = set_up(&app, &browser).await;
    assert!(!is_held(&app, &browser).await);
}

/// Leaving stays possible, with the proof it needs from everybody.
#[tokio::test]
async fn whoever_does_not_want_one_logs_out_or_leaves() {
    let app = TestApp::frozen(Policy::Production);
    let (_root, _) = person(&app, "root", Role::Admin).await;
    let (user, browser) = person(&app, "alice", Role::User).await;
    let second = app.session_for(user.id);
    ask(&app, "everybody");
    let out = app
        .call(Method::DELETE, SESSION, &second.write_headers(), None)
        .await;
    assert!(out.status.is_success(), "{}", out.text());
    read(&app, &second, ACCOUNT)
        .await
        .assert_problem(401, "unauthenticated");

    let delete = async |browser: &Browser| {
        let mut headers = browser.write_headers();
        let plan = format!("{ACCOUNT}?dry_run=true");
        let plan = app.call(Method::DELETE, &plan, &headers, None).await;
        if let Some(etag) = plan.header("etag") {
            headers.push(("if-match".into(), etag.to_owned()));
        }
        app.call(Method::DELETE, ACCOUNT, &headers, None).await
    };
    app.clock
        .advance(stuffcloud_core::second_factor::STEP_UP_MS + 1);
    delete(&browser)
        .await
        .assert_problem(403, "step-up-required");
    let body = json!({"password": PASSPHRASE});
    let granted = post(&app, STEP_UP, &browser.write_headers(), Some(&body)).await;
    let gone = delete(&rotated(&browser, &granted)).await;
    assert!(gone.status.is_success(), "{}", gone.text());
    assert_eq!(app.db.user(user.id).unwrap(), None);
}

/// The tokens of the account wait: they do what they did as soon as there is a factor.
#[tokio::test]
async fn the_tokens_of_the_account_wait_for_the_factor() {
    let app = TestApp::frozen(Policy::Production);
    let (user, browser) = person(&app, "alice", Role::User).await;
    let secret = app.token_for(user.id, "backup", &["tokens:write", "account:write"], None);
    let robot = app.service_token("robot", Role::Admin, &["admin:users:read"]);
    ask(&app, "everybody");
    let with = async |path: &str| app.call(Method::GET, path, &[bearer(&secret)], None).await;
    for path in [CLOSED, ACCOUNT, STATE] {
        let reply = with(path).await;
        reply.assert_problem(403, SETUP);
        assert_told_less(&reply.text());
    }
    // Its owner is told what to do.
    let own = read(&app, &browser, CLOSED).await.text();
    assert!(own.contains(HAS_NONE), "{own}");
    assert_eq!(with("/api/v1/features").await.status, 200);
    // A service account has nobody who could set one up.
    let reply = app
        .call(Method::GET, "/api/v1/admin/users", &[bearer(&robot)], None)
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());

    let _done = set_up(&app, &browser).await;
    for path in [CLOSED, ACCOUNT, STATE] {
        let reply = with(path).await;
        assert_eq!(reply.status, 200, "{path}: {}", reply.text());
    }
}

/// The setting turns on while a request of a session and one of a token wait for the database: neither writes, and both
/// leave a trace like a refusal by the guard.
#[tokio::test]
async fn a_write_that_runs_when_it_begins_is_refused() {
    let app = TestApp::frozen(Policy::Production);
    let (user, browser) = person(&app, "alice", Role::User).await;
    let secret = app.token_for(user.id, "backup", &["tokens:write"], None);
    let body = json!({"scopes": [], "expires_at": null});
    let mut with_token = csrf_headers();
    with_token.push(bearer(&secret));
    let on = "INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
              VALUES ('settings', 'second-factor', '{\"required_for\":\"everybody\"}', 'x', 0, 0)";
    for (headers, by_token) in [(browser.write_headers(), false), (with_token, true)] {
        app.sql("DELETE FROM resources WHERE key = 'second-factor'");
        let request = json_request(Method::PUT, "/api/v1/tokens/new", &headers, &body);
        let (status, text) = while_waiting_to_write(&app, request, on).await;
        assert_eq!(status, 403, "{text}");
        assert!(text.contains(SETUP), "{text}");
        if by_token {
            assert_told_less(&text);
        } else {
            assert!(text.contains(HAS_NONE), "{text}");
        }
        assert_eq!(app.db.token(user.id, "new", EPOCH).unwrap(), None);
    }
    let denied: Vec<(String, String)> = app
        .db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|row| row.action == "access.denied")
        .map(|row| (row.kind, row.key))
        .collect();
    let row = ("account".to_owned(), "use:second_factor_missing".to_owned());
    assert_eq!(denied, [row]);
    let metrics = app.get("/metrics").await.text();
    let count = "stuffcloud_auth_rejections_total{reason=\"second_factor_missing\"} 2";
    assert!(metrics.contains(count), "{metrics}");
}

async fn put(app: &TestApp, browser: &Browser, query: &str, whom: &str) -> Reply {
    let body = json!({"required_for": whom, "deadline_days": 30});
    let path = format!("{GROUP}{query}");
    app.call(Method::PUT, &path, &browser.write_headers(), Some(&body))
        .await
}

/// Nobody turns it on for the own account without having a factor, and the plan says for how many it is a surprise.
#[tokio::test]
async fn an_admin_without_a_factor_turns_it_on_only_for_nobody() {
    let app = TestApp::frozen(Policy::Production);
    let (_root, root) = person(&app, "root", Role::Admin).await;
    let _alice = person(&app, "alice", Role::User).await;
    let _carol = enrol(&app, "carol").await;
    let _invited = app
        .db
        .create_user("dave", UserKind::Person, Role::User, None, EPOCH)
        .unwrap();
    let _robot = app.service_token("robot", Role::Admin, &[]);
    for query in ["?dry_run=true", ""] {
        for whom in ["administrators", "everybody"] {
            put(&app, &root, query, whom)
                .await
                .assert_problem(409, "own-second-factor-missing");
        }
    }
    assert_eq!(app.db.get("settings", "second-factor").unwrap(), None);
    let nobody = put(&app, &root, "", "nobody").await;
    assert_eq!(nobody.status, 201, "{}", nobody.text());
    assert_eq!(
        nobody.json()["factor_demand"],
        json!({"to_set_up": 0, "without_password": 0, "locked": 0})
    );

    let (_secret, root) = set_up(&app, &root).await;
    let demand = async |query: &str, whom: &str| {
        let reply = put(&app, &root, query, whom).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        reply.json()["factor_demand"].clone()
    };
    let nobody = json!({"to_set_up": 0, "without_password": 0, "locked": 0});
    assert_eq!(demand("?dry_run=true", "administrators").await, nobody);
    let some = json!({"to_set_up": 1, "without_password": 1, "locked": 0});
    assert_eq!(demand("?dry_run=true", "everybody").await, some);
    // The plan changed nothing.
    assert!(
        app.db
            .get("settings", "second-factor")
            .unwrap()
            .unwrap()
            .body
            .contains("nobody")
    );
    assert_eq!(demand("", "everybody").await, some);
    assert!(!is_held(&app, &root).await);
}

/// No API token writes the group, whatever its scopes: it could take the rule away that holds for its owner.
#[tokio::test]
async fn a_token_does_not_change_the_group() {
    let app = TestApp::frozen(Policy::Production);
    let robot = app.service_token("robot", Role::Admin, &["admin:settings:write"]);
    let mut headers = csrf_headers();
    headers.push(bearer(&robot));
    let body = json!({"required_for": "nobody", "deadline_days": 30});
    app.call(Method::PUT, GROUP, &headers, Some(&body))
        .await
        .assert_problem(403, "forbidden");
    app.call(Method::DELETE, GROUP, &headers, None)
        .await
        .assert_problem(403, "forbidden");
}

/// The first start has nobody whose factor it could ask for: the instance starts, and its admin gets to the set-up.
#[tokio::test]
async fn an_instance_that_starts_with_it_lets_its_admin_set_one_up() {
    let app = TestApp::frozen(Policy::Production);
    let file = app.dir.path().join("bootstrap.json");
    let text = json!({"version": 1, "settings": {"second-factor": {"required_for": "everybody", "deadline_days": 30}}});
    std::fs::write(&file, text.to_string()).unwrap();
    let hash = app
        .state
        .accounts()
        .passwords()
        .hash(PASSPHRASE)
        .await
        .unwrap();
    let admin = stuffcloud_core::account::Login::parse("root").unwrap();
    let admin = stuffcloud_db::NewAccount {
        login: &admin,
        email: None,
        role: Role::Admin,
        password_hash: &hash,
    };
    let _report =
        stuffcloud_app::bootstrap::run_with(&app.db, Some(&file), Some(&admin), None, None, EPOCH)
            .unwrap();
    let root = app.db.user_by_login(admin.login).unwrap().unwrap();
    let browser = entered(&app, &login(&app, "root", PASSPHRASE).await, &root);
    assert!(is_held(&app, &browser).await);
    let (_secret, browser) = set_up(&app, &browser).await;
    let group = read(&app, &browser, GROUP).await;
    assert_eq!(
        group.json()["required_for"],
        "everybody",
        "{}",
        group.text()
    );
}

/// Whoever signs up on such an instance begins with the set-up.
#[tokio::test]
async fn a_new_account_begins_with_the_set_up() {
    let app = TestApp::frozen(Policy::Production);
    ask(&app, "everybody");
    app.sql(
        "INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
         VALUES ('settings', 'signup', '{\"mode\":\"open\"}', 'x', 0, 0)",
    );
    let body = json!({"login": "alice", "email": "alice@example.com", "password": PASSPHRASE});
    let made = post(&app, "/api/v1/auth/register", &csrf_headers(), Some(&body)).await;
    assert!(made.status.is_success(), "{}", made.text());
    let login_name = stuffcloud_core::account::Login::parse("alice").unwrap();
    let user = app.db.user_by_login(&login_name).unwrap().unwrap();
    let browser = entered(&app, &login(&app, "alice", PASSPHRASE).await, &user);
    assert!(is_held(&app, &browser).await);
}

/// Sites stay online, and whoever has an edit link goes on writing: the rule is about who logs in.
#[tokio::test]
async fn sites_and_edit_links_of_the_account_go_on() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let link = hosted.link(GARDEN).await;
    hosted.app.sql(
        "INSERT INTO credentials (user_id, kind, data, created_at)
         SELECT id, 'password', 'x', 0 FROM users WHERE login = 'alice'",
    );
    let before = files_below(&hosted.app.routes_dir());
    assert_ne!(before, [""; 0], "the site is on");
    ask(&hosted.app, "everybody");
    let own: Value = hosted.get(GARDEN).await.problem(403, SETUP);
    assert_eq!(own["status"], 403);
    let changed = hosted
        .change_with(&link, &crate::edit_links::linked("two"))
        .await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    assert_eq!(files_below(&hosted.app.routes_dir()), before);
}

/// The names of the files below a folder, sorted.
fn files_below(folder: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_below(&path));
        } else {
            found.push(path.to_str().unwrap().to_owned());
        }
    }
    found.sort();
    found
}
