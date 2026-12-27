//! Passwords that are easy to guess are refused without a file of the operator (#513, ADR 0076): on every way to set one,
//! with the default rules. The first admin is in `cli.rs`, the command for sites in `cli_sites_tests.rs`.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::account::PasswordProblem;
use stuffcloud_core::session::Role;

use crate::accounts::{account, browser_of, login};
use crate::common::{Browser, Policy, Reply, TestApp, csrf_headers};
use crate::hosted::{GARDEN, Hosted};

/// A common one, and those that somebody tries who knows the software, the instance (`app.example.com`) or the account.
const EASY: [&str; 5] = [
    "password1234",
    "Stuffcloud-2026!",
    "app.example.com",
    "alicealice12",
    "Alice@Example 1",
];

/// Refused for this reason alone, and the answer repeats nothing of the password.
fn assert_easy(reply: &Reply, pointer: &str) {
    let errors = reply.problem(422, "validation-failed")["errors"].clone();
    assert_eq!(
        errors,
        json!([{"pointer": pointer, "code": "invalid_value", "detail": PasswordProblem::Easy.to_string()}])
    );
}

async fn post(app: &TestApp, path: &str, headers: &[(String, String)], body: Value) -> Reply {
    app.call(Method::POST, path, headers, Some(&body)).await
}

async fn admin(app: &TestApp) -> Browser {
    let admin = account(
        app,
        "root",
        "root@example.com",
        Role::Admin,
        "a passphrase for the test",
    )
    .await;
    app.session_for(admin.id)
}

#[tokio::test]
async fn sign_up_and_invitation() {
    let app = TestApp::new(Policy::Production);
    let admin = admin(&app).await;
    let invited = post(
        &app,
        "/api/v1/admin/invitations",
        &admin.write_headers(),
        json!({}),
    )
    .await;
    let invitation = invited.json()["token"].clone();
    let form = |password: &str, invitation: &Value| {
        let mut form =
            json!({"login": "alice", "email": "alice@example.com", "password": password});
        if !invitation.is_null() {
            form["invitation"] = invitation.clone();
        }
        form
    };
    let register = "/api/v1/auth/register";
    for password in &EASY[..2] {
        let reply = post(&app, register, &csrf_headers(), form(password, &invitation)).await;
        assert_easy(&reply, "/password");
    }
    let opened = app
        .call(
            Method::PUT,
            "/api/v1/settings/signup",
            &admin.write_headers(),
            Some(&json!({"mode": "open"})),
        )
        .await;
    assert!(opened.status.is_success(), "{}", opened.text());
    for password in &EASY[2..] {
        let reply = post(
            &app,
            register,
            &csrf_headers(),
            form(password, &Value::Null),
        )
        .await;
        assert_easy(&reply, "/password");
    }
}

#[tokio::test]
async fn an_easy_password_goes_on_working_and_no_other_is_set() {
    let app = TestApp::new(Policy::Production);
    let old = "password1234";
    let _alice = account(&app, "alice", "alice@example.com", Role::User, old).await;
    let session = login(&app, "alice", old).await;
    assert_eq!(session.status.as_u16(), 200, "{}", session.text());
    let headers = browser_of(&session);
    let step_up = post(
        &app,
        "/api/v1/auth/step-up",
        &headers,
        json!({"password": old}),
    )
    .await;
    assert!(step_up.status.is_success(), "{}", step_up.text());
    let headers = browser_of(&login(&app, "alice", old).await);
    let change = |password: &str| json!({"current_password": old, "new_password": password});
    let path = "/api/v1/account/password";
    for password in EASY {
        assert_easy(
            &post(&app, path, &headers, change(password)).await,
            "/new_password",
        );
    }
    let changed = post(&app, path, &headers, change("password marmalade")).await;
    assert!(changed.status.is_success(), "{}", changed.text());
}

#[tokio::test]
async fn reset() {
    let app = TestApp::new(Policy::Production);
    let admin = admin(&app).await;
    let _alice = account(
        &app,
        "alice",
        "alice@example.com",
        Role::User,
        "tomatoes in may",
    )
    .await;
    let issued = app
        .call(
            Method::POST,
            "/api/v1/admin/users/alice/password-reset",
            &admin.write_headers(),
            None,
        )
        .await;
    let token = issued.json()["token"].clone();
    let path = "/api/v1/auth/password-reset";
    for password in EASY {
        let body = json!({"token": token, "password": password});
        assert_easy(&post(&app, path, &csrf_headers(), body).await, "/password");
    }
    // The link still works for a better one.
    let body = json!({"token": token, "password": "tomatoes in the rain"});
    let done = post(&app, path, &csrf_headers(), body).await;
    assert_eq!(done.status.as_u16(), 204, "{}", done.text());
}

/// Eight characters are enough here, so more words are too.
#[tokio::test]
async fn the_password_of_a_site() {
    let hosted = Hosted::new().await;
    hosted.publish(GARDEN, b"one").await;
    let path = format!("{GARDEN}/password");
    for password in [
        "sunshine",
        "app.example.com",
        "stuffcloud",
        // Two ordinary words, of which one is the name of the site or its owner.
        "garden-monkey",
        "alice-monkey",
    ] {
        let reply = hosted
            .ask(
                &hosted.alice,
                Method::PUT,
                &path,
                Some(json!({"password": password})),
            )
            .await;
        assert_easy(&reply, "/password");
    }
}
