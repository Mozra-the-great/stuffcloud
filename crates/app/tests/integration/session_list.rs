//! The sessions of an account: the list, the end of a single one, and an admin who ends all of a person (#512, ADR 0075).

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::second_factor::STEP_UP_MS;
use stuffcloud_core::session::Role;

use crate::accounts::{account, login_from};
use crate::common::{Browser, Policy, Reply, TestApp, bearer};
use crate::second_factor::{PASSPHRASE, STEP_UP, rotated};

const LIST: &str = "/api/v1/account/sessions";
const EVERYWHERE: &str = "/api/v1/auth/sessions";
const BOBS: &str = "/api/v1/admin/users/bob/sessions";

/// The list as `browser` sees it.
pub(crate) async fn listed(app: &TestApp, browser: &Browser) -> Vec<Value> {
    let reply = app
        .call(Method::GET, LIST, &browser.read_headers(), None)
        .await;
    assert_eq!(reply.status.as_u16(), 200, "{}", reply.text());
    reply.json()["sessions"].as_array().unwrap().clone()
}

/// The id of the session of `browser`.
pub(crate) async fn id_of(app: &TestApp, browser: &Browser) -> String {
    let own: Vec<Value> = listed(app, browser)
        .await
        .into_iter()
        .filter(|session| session["current"] == true)
        .collect();
    assert_eq!(own.len(), 1, "{own:?}");
    own[0]["id"].as_str().unwrap().to_owned()
}

async fn delete(app: &TestApp, browser: &Browser, path: &str) -> Reply {
    app.call(Method::DELETE, path, &browser.write_headers(), None)
        .await
}

async fn end(app: &TestApp, browser: &Browser, id: &str) -> Reply {
    delete(app, browser, &format!("{LIST}/{id}")).await
}

async fn is_in(app: &TestApp, browser: &Browser) -> bool {
    let reply = app
        .call(
            Method::GET,
            "/api/v1/account",
            &browser.read_headers(),
            None,
        )
        .await;
    match reply.status.as_u16() {
        200 => true,
        401 => false,
        other => panic!("{other}: {}", reply.text()),
    }
}

#[tokio::test]
async fn the_owner_sees_the_sessions_and_ends_one() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let old = app.session_for(user.id);
    app.clock.advance(120_000);
    let new = app.session_for(user.id);
    let list = listed(&app, &new).await;
    let id = |at: usize| list[at]["id"].as_str().unwrap();
    // Nothing more is said than this.
    assert_eq!(
        list,
        [
            json!({
                "id": id(0),
                "created_at": "2025-11-19T00:02:00Z",
                "last_used_at": "2025-11-19T00:02:00Z",
                "signed_in_with": "password",
                "current": true,
            }),
            json!({
                "id": id(1),
                "created_at": "2025-11-19T00:00:00Z",
                "last_used_at": "2025-11-19T00:00:00Z",
                "signed_in_with": "password",
                "current": false,
            }),
        ]
    );
    // A use is there within a minute, and the other one sees itself as the current one.
    assert_eq!(id_of(&app, &old).await, id(1));
    assert_eq!(
        listed(&app, &new).await[1]["last_used_at"],
        "2025-11-19T00:02:00Z"
    );
    let ended = end(&app, &new, id(1)).await;
    assert_eq!((ended.status.as_u16(), ended.text().as_str()), (204, ""));
    assert_eq!(ended.set_cookies(), Vec::<String>::new());
    assert!(!is_in(&app, &old).await);
    assert!(is_in(&app, &new).await);
    end(&app, &new, id(1))
        .await
        .assert_problem(404, "not-found");
    assert_eq!(
        app.audit_actions().last().unwrap(),
        "session.ended_remotely"
    );
}

#[tokio::test]
async fn an_id_of_somebody_else_looks_like_an_unknown_one() {
    let app = TestApp::frozen(Policy::Production);
    let alice = app.login("alice", Role::User);
    let bob = app.login("bob", Role::User);
    let bobs = id_of(&app, &bob).await;
    let mut answers = Vec::new();
    for id in [
        bobs.as_str(),
        "00000000000000000000000000000000",
        "1",
        "%00",
    ] {
        answers.push(end(&app, &alice, id).await.problem(404, "not-found")["detail"].clone());
    }
    assert!(answers.iter().all(|detail| *detail == answers[0]));
    assert!(is_in(&app, &bob).await);
}

#[tokio::test]
async fn ending_the_own_session_is_a_logout() {
    let app = TestApp::frozen(Policy::Production);
    let alice = app.login("alice", Role::User);
    let id = id_of(&app, &alice).await;
    let reply = end(&app, &alice, &id).await;
    assert_eq!(reply.status.as_u16(), 204);
    let cookies = reply.set_cookies();
    assert_eq!(cookies.len(), 2, "{cookies:?}");
    assert!(cookies.iter().all(|cookie| cookie.contains("Max-Age=0")));
    assert!(!is_in(&app, &alice).await);
    assert_eq!(app.audit_actions().last().unwrap(), "session.ended");
}

/// A thief with an older session can end nobody's session but by signing out everywhere, which ends their own too.
#[tokio::test]
async fn a_session_that_is_not_fresh_ends_no_other_one() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let stolen = app.session_for(user.id);
    app.clock.advance(STEP_UP_MS);
    let owner = app.session_for(user.id);
    let id = id_of(&app, &owner).await;
    end(&app, &stolen, &id)
        .await
        .assert_problem(403, "step-up-required");
    // Not even whether there is such a session.
    end(&app, &stolen, "1")
        .await
        .assert_problem(403, "step-up-required");
    assert!(is_in(&app, &owner).await);
    let everywhere = delete(&app, &stolen, EVERYWHERE).await;
    assert_eq!(everywhere.json()["ended"], 2);
    assert!(!is_in(&app, &owner).await && !is_in(&app, &stolen).await);
}

/// The thief fails step-ups until nobody can confirm any more. That holds up neither an owner who has just logged in nor signing out
/// everywhere, and after that the confirmation works again.
#[tokio::test]
async fn a_thief_who_blocks_the_confirmation_does_not_stay() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let right = json!({"password": PASSPHRASE});
    let wrong = json!({"password": "a wrong passphrase"});
    let step_up = async |browser: &Browser, body| {
        app.call(Method::POST, STEP_UP, &browser.write_headers(), Some(body))
            .await
    };
    let stolen = app.session_for(user.id);
    let older = app.session_for(user.id);
    app.clock.advance(STEP_UP_MS);
    for _ in 0..11 {
        let reply = step_up(&stolen, &wrong).await;
        assert_eq!(reply.status.as_u16(), 422, "{}", reply.text());
    }
    step_up(&older, &right)
        .await
        .assert_problem(429, "too-many-requests");
    // Whoever has just logged in needs no confirmation. Whether a login gets through is another matter: see the next test.
    let fresh = app.session_for(user.id);
    let id = id_of(&app, &stolen).await;
    assert_eq!(end(&app, &fresh, &id).await.status.as_u16(), 204);
    assert!(!is_in(&app, &stolen).await);
    // An older session signs out everywhere, which needs none either.
    let everywhere = delete(&app, &older, EVERYWHERE).await;
    assert_eq!(everywhere.json()["ended"], 2);
    let again = app.session_for(user.id);
    let _confirmed = rotated(&again, &step_up(&again, &right).await);
}

/// Wrong confirmations slow the login with the password down too (ADR 0027): from an address that has not logged in before, the right one is
/// refused like a wrong one, also after signing out everywhere. A known address gets through, and so does everybody after the wait.
#[tokio::test]
async fn a_thief_can_hold_up_the_login_from_a_new_address() {
    const KNOWN: [u8; 4] = [192, 0, 2, 1];
    const NEW: [u8; 4] = [198, 51, 100, 1];
    const LONGEST_WAIT_MS: i64 = 15 * 60_000;
    for from_known in [true, false] {
        let app = TestApp::frozen(Policy::Production);
        let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
        let login = async |from| {
            login_from(&app, from, "alice", PASSPHRASE)
                .await
                .status
                .as_u16()
        };
        assert_eq!(login(KNOWN).await, 200);
        let stolen = app.session_for(user.id);
        let owner = app.session_for(user.id);
        let wrong = json!({"password": "a wrong passphrase"});
        for _ in 0..11 {
            let reply = app
                .call(Method::POST, STEP_UP, &stolen.write_headers(), Some(&wrong))
                .await;
            assert_eq!(reply.status.as_u16(), 422, "{}", reply.text());
        }
        assert_eq!(login(NEW).await, 401);
        assert_eq!(
            delete(&app, &owner, EVERYWHERE).await.json()["ended"],
            3,
            "the thief is out all the same"
        );
        assert_eq!(login(NEW).await, 401);
        if from_known {
            // This proves the owner and clears the count for everybody.
            assert_eq!(login(KNOWN).await, 200);
        } else {
            app.clock.advance(LONGEST_WAIT_MS);
        }
        assert_eq!(login(NEW).await, 200);
    }
}

#[tokio::test]
async fn a_confirmation_changes_the_tokens_and_not_the_id() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let alice = app.session_for(user.id);
    let before = listed(&app, &alice).await;
    let body = json!({"password": PASSPHRASE});
    let reply = app
        .call(Method::POST, STEP_UP, &alice.write_headers(), Some(&body))
        .await;
    let alice = rotated(&alice, &reply);
    assert_eq!(listed(&app, &alice).await, before);
}

#[tokio::test]
async fn an_admin_ends_the_sessions_of_a_person_and_nothing_else() {
    let app = TestApp::frozen(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let user = account(&app, "bob", "bob@example.com", Role::User, PASSPHRASE).await;
    let _robot = app.service_token("robot", Role::User, &["sites:read"]);
    let token = app.token_for(user.id, "ci", &["account:read"], None);
    let works = async || {
        app.call(Method::GET, "/api/v1/account", &[bearer(&token)], None)
            .await
            .status
            .is_success()
    };
    let nothing = json!({"ended": 0, "revoked_tokens": 0, "ended_edit_links": 0});
    let reply = delete(&app, &admin, BOBS).await;
    assert_eq!((reply.status.as_u16(), reply.json()), (200, nothing));
    let bobs = [app.session_for(user.id), app.session_for(user.id)];
    // What was tried in them does not hold back the next one.
    for _ in 0..11 {
        let wrong = json!({"password": "a wrong passphrase"});
        let _refused = app
            .call(
                Method::POST,
                STEP_UP,
                &bobs[0].write_headers(),
                Some(&wrong),
            )
            .await;
    }
    let reply = delete(&app, &admin, BOBS).await;
    assert_eq!(
        reply.json(),
        json!({"ended": 2, "revoked_tokens": 0, "ended_edit_links": 0})
    );
    assert_eq!(reply.set_cookies(), Vec::<String>::new());
    for browser in &bobs {
        assert!(!is_in(&app, browser).await);
    }
    assert!(works().await && is_in(&app, &admin).await);
    let last = app.db.audit_log().unwrap().pop().unwrap();
    assert_eq!(
        (last.actor, last.action, last.kind, last.key),
        (
            Some(format!("user:{}/session", admin.session.user.id)),
            "session.ended_all".to_owned(),
            "user".to_owned(),
            user.id.to_string(),
        )
    );
    let again = app.session_for(user.id);
    let right = json!({"password": PASSPHRASE});
    let reply = app
        .call(Method::POST, STEP_UP, &again.write_headers(), Some(&right))
        .await;
    let _again = rotated(&again, &reply);

    let both = format!("{BOBS}?revoke_tokens=true&end_edit_links=true");
    let reply = delete(&app, &admin, &both).await;
    assert_eq!(
        reply.json(),
        json!({"ended": 1, "revoked_tokens": 1, "ended_edit_links": 0})
    );
    assert!(!works().await);
}

#[tokio::test]
async fn an_admin_is_refused_what_makes_no_sense() {
    let app = TestApp::frozen(Policy::Production);
    let admin = app.login("root", Role::Admin);
    let _robot = app.service_token("robot", Role::User, &["sites:read"]);
    let of = |login: &str| format!("/api/v1/admin/users/{login}/sessions");
    let own = delete(&app, &admin, &of("root")).await;
    let detail = own.problem(409, "own-account")["detail"].clone();
    assert!(detail.as_str().unwrap().contains(EVERYWHERE), "{detail}");
    // As for the other rules of an account (ADR 0033): one row and one count.
    let row = app.db.audit_log().unwrap().pop().unwrap();
    assert_eq!(
        (row.actor, row.action, row.kind, row.key),
        (
            Some(format!("user:{}", admin.session.user.id)),
            "access.denied".to_owned(),
            "admin:users".to_owned(),
            "write:own_account".to_owned(),
        )
    );
    let metrics = app.get("/metrics").await.text();
    let line = "stuffcloud_auth_rejections_total{reason=\"own_account\"} 1";
    assert!(metrics.lines().any(|found| found == line));
    let service = delete(&app, &admin, &of("robot")).await;
    let detail = service.problem(404, "not-found")["detail"].clone();
    assert!(detail.as_str().unwrap().contains("service account"));
    delete(&app, &admin, &of("nobody"))
        .await
        .assert_problem(404, "not-found");
    delete(&app, &admin, &format!("{BOBS}?revoke_token=true"))
        .await
        .assert_problem(400, "bad-request");
    assert!(is_in(&app, &admin).await);
    app.clock.advance(STEP_UP_MS);
    delete(&app, &admin, BOBS)
        .await
        .assert_problem(403, "step-up-required");
}
