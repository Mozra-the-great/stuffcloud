//! The encrypted TOTP secrets (#350, ADR 0020 addendum "encrypted TOTP secrets"), end to end:
//!
//! - with a secrets key no secret is ever in the database file or the write-ahead log, pending or
//!   active, and the ones from before the key are encrypted and gone from the file;
//! - without the right key a code is not judged: `503 second-factor-unavailable`, nothing is counted
//!   anywhere, a recovery code and the operator's reset work, and a stranger sees no difference;
//! - a new key takes the secrets over while people log in.
//!
//! No assertion prints a secret: a failed one would put it in the log of the CI.

use std::sync::Arc;
use std::time::Instant;

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::config::MapEnvironment;
use stuffcloud_app::secrets::{Vault, protect_totp};
use stuffcloud_app::state::TOTP_SECRET_LOG_INTERVAL;
use stuffcloud_core::session::Role;
use stuffcloud_core::totp::Secret;
use stuffcloud_db::WriteContext;

use crate::accounts::{account, login};
use crate::common::{Browser, EPOCH, KEYS, Policy, Reply, TestApp, vault};
use crate::second_factor::{
    CONFIRM, PASSPHRASE, PASSWORD, RECOVERY, STATE, STEP_MS, STEP_UP, TOTP, challenge_of, enrol,
    failed_attempts, now_digits, post, rotated, second,
};

const REWRAP: &str = "/api/v1/admin/secrets/rewrap";
const STATUS: &str = "/api/v1/admin/secrets";
const UNAVAILABLE: &str = "second-factor-unavailable";

/// Whether any file of the database holds this secret.
fn on_disk(app: &TestApp, secret: &Secret) -> bool {
    let text = secret.to_base32();
    std::fs::read_dir(app.dir.path()).unwrap().any(|entry| {
        std::fs::read(entry.unwrap().path())
            .unwrap_or_default()
            .windows(text.len())
            .any(|window| window == text.as_bytes())
    })
}

fn broken() -> Vault {
    Vault::from_env(&MapEnvironment::default().with("STUFFCLOUD_SECRETS_KEY", "not a key file"))
}

fn operator() -> WriteContext {
    WriteContext {
        now: EPOCH,
        actor: None,
        dry_run: false,
    }
}

#[tokio::test]
async fn a_secret_is_never_in_the_file_when_there_is_a_key() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    // A pending one too, and the one it replaced.
    let bob = account(&app, "bob", "bob@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(bob.id);
    for _ in 0..2 {
        let begun = post(&app, TOTP, &browser.write_headers(), None).await;
        assert_eq!(begun.status.as_u16(), 201);
        let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
        assert!(!on_disk(&app, &secret));
    }
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "alice").await;
    let done = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    assert_eq!(done.status.as_u16(), 200);
    assert!(!on_disk(&app, &alice.secret));

    // The search finds one that is there: an instance without a key.
    let app = app.restarted(Vault::without_key());
    let carol = enrol(&app, "carol").await;
    assert!(on_disk(&app, &carol.secret));
    // The key is back: the start encrypts it and leaves nothing behind.
    let encrypted = protect_totp(&app.db, &vault(&KEYS), &operator()).unwrap();
    assert_eq!(encrypted, 1);
    assert!(!on_disk(&app, &carol.secret));
    let app = app.restarted(vault(&KEYS));
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "carol").await;
    let done = second(&app, &challenge, &now_digits(&app, &carol.secret)).await;
    assert_eq!(done.status.as_u16(), 200);
}

#[tokio::test]
async fn without_the_right_key_no_code_is_judged_and_a_recovery_code_works() {
    let mut app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    for (index, keys) in [
        Vault::without_key(),
        broken(),
        vault(&[("k2", 2)]),
        vault(&[("k1", 9)]),
    ]
    .into_iter()
    .enumerate()
    {
        app = app.restarted(keys);
        app.clock.advance(STEP_MS);
        let challenge = challenge_of(&app, "alice").await;
        let right = now_digits(&app, &alice.secret);
        // More than an address has free failures and a challenge has tries, right and wrong alike.
        for attempt in 0..30 {
            let code = if attempt % 2 == 0 { &right } else { "000000" };
            let problem = second(&app, &challenge, code)
                .await
                .problem(503, UNAVAILABLE);
            let detail = problem["detail"].as_str().unwrap();
            assert!(detail.contains("nothing was counted: use a recovery code"));
            assert!(!detail.contains("key"), "the reason is for the log");
        }
        let step_up = app
            .call(
                Method::POST,
                STEP_UP,
                &alice.browser.write_headers(),
                Some(&json!({"password": PASSPHRASE, "code": right})),
            )
            .await;
        step_up.assert_problem(503, UNAVAILABLE);
        assert_eq!(failed_attempts(&app, alice.user.id), 0);
        assert!(
            !app.audit_actions()
                .iter()
                .any(|action| action.contains("second_factor_failed"))
        );
        // The same challenge is still good for a recovery code.
        let done = second(&app, &challenge, &alice.codes[index]).await;
        assert_eq!(done.status.as_u16(), 200);
        assert_eq!(done.json()["recovery_codes_remaining"], json!(9 - index));
    }
    // The key is back: the app works as if nothing had happened.
    app = app.restarted(vault(&KEYS));
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "alice").await;
    let done = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    assert_eq!(done.status.as_u16(), 200);
}

/// #373: what an account can still do when the key is lost: everything but use the app.
#[tokio::test]
async fn with_a_lost_key_an_account_manages_itself_with_recovery_codes() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let app = app.restarted(vault(&[("k2", 2)]));
    // Longer than the confirmation of the enrolment counts as a step-up.
    app.clock.advance(6 * 60_000);
    let stale = post(&app, RECOVERY, &alice.browser.write_headers(), None).await;
    stale.assert_problem(403, "step-up-required");
    let step_up = json!({"password": PASSPHRASE, "code": alice.codes[0]});
    let granted = post(
        &app,
        STEP_UP,
        &alice.browser.write_headers(),
        Some(&step_up),
    )
    .await;
    assert_eq!(granted.json()["recovery_codes_remaining"], 9);
    let browser = rotated(&alice.browser, &granted);
    // New codes need no secret of the app; the old ones are void.
    let renewed = post(&app, RECOVERY, &browser.write_headers(), None).await;
    assert_eq!(renewed.status.as_u16(), 200, "{}", renewed.status);
    let code = renewed.json()["codes"][0].as_str().unwrap().to_owned();
    let challenge = challenge_of(&app, "alice").await;
    second(&app, &challenge, &alice.codes[1])
        .await
        .assert_problem(401, "invalid-credentials");
    assert_eq!(second(&app, &challenge, &code).await.status.as_u16(), 200);
    // The password can be changed, and the second factor stays on.
    let change = json!({"current_password": PASSPHRASE, "new_password": "a brand new passphrase"});
    let changed = post(&app, PASSWORD, &browser.write_headers(), Some(&change)).await;
    assert!(changed.status.is_success(), "{}", changed.status);
    let first_step = login(&app, "alice", "a brand new passphrase").await;
    assert_eq!(first_step.status.as_u16(), 202);
    // The way back: the old app goes, a new one is set up under the new key.
    let removed = app
        .call(Method::DELETE, TOTP, &browser.write_headers(), None)
        .await;
    assert!(removed.status.is_success(), "{}", removed.status);
}

/// The `Retry-After` header of an answer to an attempt that no key can judge.
fn held(reply: &crate::common::Reply) -> Option<String> {
    reply.assert_problem(503, UNAVAILABLE);
    reply.header("retry-after").map(str::to_owned)
}

/// #373: such attempts cost nobody anything, so whoever had the password could open write
/// transactions without end. From the sixth on they are answered without one, per account.
#[tokio::test]
async fn attempts_that_no_key_can_judge_are_held_back_per_account_and_lock_nobody_out() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let bob = enrol(&app, "bob").await;
    let app = app.restarted(vault(&[("k2", 2)]));
    let challenge = challenge_of(&app, "alice").await;
    for _ in 0..6 {
        assert_eq!(held(&second(&app, &challenge, "000000").await), None);
    }
    // The reason stood in the log once: the other five were held back, and so is this question.
    let log = app.state.totp_secret_log();
    assert_eq!(log.admit(), None);
    let later = Instant::now() + TOTP_SECRET_LOG_INTERVAL;
    assert_eq!(log.admit_at(later), Some(6));
    // Held back: this needs no write transaction, so it is answered while another process has the only
    // one. The step-up shares the count.
    let one = Some("1".to_owned());
    let writer = rusqlite::Connection::open(app.dir.path().join("test.sqlite3")).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(held(&second(&app, &challenge, "000000").await), one);
    writer.execute_batch("ROLLBACK").unwrap();
    let step_up = |code: &str| json!({"password": PASSPHRASE, "code": code});
    let headers = alice.browser.write_headers();
    let asked = post(&app, STEP_UP, &headers, Some(&step_up("000000"))).await;
    assert_eq!(held(&asked), one);
    // Others behind the same address, and the account itself with a recovery code, are free.
    let others = challenge_of(&app, "bob").await;
    assert_eq!(held(&second(&app, &others, "000000").await), None);
    assert_eq!(
        second(&app, &others, &bob.codes[0]).await.status.as_u16(),
        200
    );
    assert_eq!(
        second(&app, &challenge, &alice.codes[0])
            .await
            .status
            .as_u16(),
        200
    );
    let granted = post(&app, STEP_UP, &headers, Some(&step_up(&alice.codes[1]))).await;
    let browser = rotated(&alice.browser, &granted);
    // A wait is over by itself, and the next one is twice as long.
    app.clock.advance(1000);
    let challenge = challenge_of(&app, "alice").await;
    assert_eq!(held(&second(&app, &challenge, "000000").await), None);
    assert_eq!(
        held(&second(&app, &challenge, "000000").await).as_deref(),
        Some("2")
    );
    // A new app under the key there is: its codes are judged at once.
    let headers = browser.write_headers();
    let removed = app.call(Method::DELETE, TOTP, &headers, None).await;
    assert!(removed.status.is_success(), "{}", removed.status);
    let browser = rotated(&browser, &removed);
    let headers = browser.write_headers();
    let begun = post(&app, TOTP, &headers, None).await;
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    let confirm = json!({"code": now_digits(&app, &secret)});
    let confirmed = post(&app, CONFIRM, &headers, Some(&confirm)).await;
    assert_eq!(confirmed.status.as_u16(), 200, "{}", confirmed.status);
}

/// The same for starting and confirming an enrolment while the key is not valid; the two do not hold
/// each other back.
#[tokio::test]
async fn enrolments_that_no_key_can_encrypt_are_held_back_per_account() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let headers = app.session_for(user.id).write_headers();
    let begun = post(&app, TOTP, &headers, None).await;
    assert_eq!(begun.status.as_u16(), 201);
    let app = app.restarted(broken());
    let confirm = json!({"code": "000000"});
    let start = async || held(&post(&app, TOTP, &headers, None).await);
    let confirmed = async || held(&post(&app, CONFIRM, &headers, Some(&confirm)).await);
    for _ in 0..6 {
        assert_eq!(start().await, None);
    }
    assert_eq!(start().await.as_deref(), Some("1"));
    for _ in 0..6 {
        assert_eq!(confirmed().await, None);
    }
    assert_eq!(confirmed().await.as_deref(), Some("1"));
    app.clock.advance(1000);
    assert_eq!(start().await, None);
    assert_eq!(start().await.as_deref(), Some("2"));
}

/// Sends `count` starts of an enrolment at the same moment and returns the answers.
async fn starts_at_once(app: &Arc<TestApp>, browser: &Browser, count: usize) -> Vec<Reply> {
    let tasks: Vec<_> = (0..count)
        .map(|_| {
            let app = Arc::clone(app);
            let headers = browser.write_headers();
            tokio::spawn(async move { post(&app, TOTP, &headers, None).await })
        })
        .collect();
    let mut replies = Vec::with_capacity(count);
    for task in tasks {
        replies.push(task.await.unwrap());
    }
    replies
}

/// #395: the limit was asked before the work and counted after it, so starts that arrived together all
/// passed, each with a write transaction; with a key that works nothing counted them at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn enrolments_at_the_same_moment_pass_no_more_than_one_after_the_other() {
    for (keys, tried, held_as) in [
        (vault(&KEYS), 201, 429),
        (Vault::without_key(), 201, 429),
        (broken(), 503, 503),
    ] {
        let app = Arc::new(TestApp::frozen(Policy::Production).restarted(keys));
        let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
        let bob = account(&app, "bob", "bob@example.com", Role::User, PASSPHRASE).await;
        let browser = app.session_for(user.id);
        // One that was not held has no `Retry-After`, and opened a write transaction.
        for (free, wait, seconds) in [(6, 0, "1"), (1, 1000, "2"), (1, 2000, "4")] {
            app.clock.advance(wait);
            let replies = starts_at_once(&app, &browser, 60).await;
            let (tries, others): (Vec<_>, Vec<_>) = replies
                .iter()
                .partition(|reply| reply.header("retry-after").is_none());
            assert_eq!(tries.len(), free, "{tried}");
            assert!(tries.iter().all(|reply| reply.status == tried));
            for other in others {
                assert_eq!(other.status, held_as);
                assert_eq!(other.header("retry-after"), Some(seconds));
            }
        }
        // Somebody else is not held back, and nor is the account by its password.
        let other = post(&app, TOTP, &app.session_for(bob.id).write_headers(), None).await;
        assert_eq!(other.status, tried);
        assert_eq!(login(&app, "alice", PASSPHRASE).await.status, 200);
        // Ending every session ends the wait: whoever is in now is not who used it up.
        let everywhere = "/api/v1/auth/sessions";
        let ended = app
            .call(Method::DELETE, everywhere, &browser.write_headers(), None)
            .await;
        assert!(ended.status.is_success(), "{}", ended.text());
        let fresh = app.session_for(user.id);
        let again = post(&app, TOTP, &fresh.write_headers(), None).await;
        assert_eq!(again.status, tried);
        assert_eq!(again.header("retry-after"), None);
    }
}

#[tokio::test]
async fn a_stranger_learns_nothing_from_a_lost_key_and_the_operator_can_reset() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let app = app.restarted(vault(&[("k2", 2)]));
    let known = login(&app, "alice", "a wrong passphrase of a stranger").await;
    let unknown = login(&app, "nobody", "a wrong passphrase of a stranger").await;
    assert_eq!(
        known.problem(401, "invalid-credentials"),
        unknown.problem(401, "invalid-credentials")
    );
    // A challenge nobody was given, with any code.
    second(&app, &"ab".repeat(32), "000000")
        .await
        .assert_problem(401, "invalid-credentials");
    assert!(app.db.reset_second_factor(alice.user.id, EPOCH).unwrap());
    assert_eq!(
        login(&app, "alice", PASSPHRASE).await.status.as_u16(),
        200,
        "the password alone, until a new app is set up"
    );
}

#[tokio::test]
async fn an_enrolment_needs_a_key_that_works_or_none() {
    let app = TestApp::frozen(Policy::Production);
    let user = account(&app, "alice", "alice@example.com", Role::User, PASSPHRASE).await;
    let browser = app.session_for(user.id);
    let begun = post(&app, TOTP, &browser.write_headers(), None).await;
    let secret = Secret::parse(begun.json()["secret"].as_str().unwrap()).unwrap();
    // The key broke before the confirmation: the code is not judged and the enrolment waits.
    let app = app.restarted(broken());
    let confirm = json!({"code": now_digits(&app, &secret)});
    for _ in 0..30 {
        post(&app, CONFIRM, &browser.write_headers(), Some(&confirm))
            .await
            .assert_problem(503, UNAVAILABLE);
    }
    let refused = post(&app, TOTP, &browser.write_headers(), None).await;
    let problem = refused.problem(503, UNAVAILABLE);
    assert_eq!(
        problem["detail"],
        "the server cannot set up authenticator apps at the moment; ask the operator"
    );
    let state = app
        .call(Method::GET, STATE, &browser.read_headers(), None)
        .await;
    assert_eq!(state.json()["totp"], "pending");
    let app = app.restarted(vault(&KEYS));
    let confirmed = post(&app, CONFIRM, &browser.write_headers(), Some(&confirm)).await;
    assert_eq!(confirmed.status.as_u16(), 200);
}

#[tokio::test]
async fn the_admin_moves_the_secrets_to_a_new_key_while_people_log_in() {
    let app = TestApp::frozen(Policy::Production);
    let alice = enrol(&app, "alice").await;
    let app = app.restarted(vault(&[("k2", 2), ("k1", 1)]));
    let admin = account(
        &app,
        "admin",
        "admin@example.com",
        Role::Admin,
        "the admin's passphrase",
    )
    .await;
    let admin = app.session_for(admin.id);
    let status = async || -> Value {
        app.call(Method::GET, STATUS, &admin.read_headers(), None)
            .await
            .json()
    };
    let before = status().await;
    assert_eq!(before["keys"][1]["secrets"], 1);
    assert_eq!(before["totp"]["encrypted"], 1);
    app.clock.advance(STEP_MS);
    let challenge = challenge_of(&app, "alice").await;
    let code = now_digits(&app, &alice.secret);
    let headers = admin.write_headers();
    let (rewrapped, done) = tokio::join!(
        app.call(Method::POST, REWRAP, &headers, None),
        second(&app, &challenge, &code)
    );
    assert_eq!(done.status.as_u16(), 200);
    assert_eq!(
        rewrapped.json(),
        json!({"dry_run": false, "active_key": "k2", "rewrapped": 1, "failed": 0, "plain_text_in_file": false})
    );
    assert_eq!(status().await["keys"][1]["secrets"], 0);
    // The old key can go, and the used code stays used.
    let app = app.restarted(vault(&[("k2", 2)]));
    let challenge = challenge_of(&app, "alice").await;
    second(&app, &challenge, &code)
        .await
        .assert_problem(401, "invalid-credentials");
    app.clock.advance(STEP_MS);
    let done = second(&app, &challenge, &now_digits(&app, &alice.secret)).await;
    assert_eq!(done.status.as_u16(), 200);
    let metrics = app.get("/metrics").await.text();
    assert!(metrics.contains("\nstuffcloud_secrets_unavailable 0\n"));
    let app = app.restarted(vault(&KEYS));
    let metrics = app.get("/metrics").await.text();
    assert!(metrics.contains("\nstuffcloud_secrets_unavailable 1\n"));
}
