//! The settings group `tools` (A-09, ADR 0038): the tools an admin switched off. Its read is public
//! (the web app needs it before anyone logs in), every write needs `admin:settings:write`, and only
//! ids of tools are accepted.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::Role;
use stuffcloud_core::tool_switches::TOOL_IDS;

use crate::common::{Policy, TestApp, csrf_headers};

const PATH: &str = "/api/v1/settings/tools";

#[tokio::test]
async fn anyone_reads_it_and_only_an_admin_writes_it() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("admin", Role::Admin);
    let moderator = app.login("moderator", Role::Moderator);
    let body = json!({"disabled": ["jwt"]});
    let missing = app.get(PATH).await.problem(404, "not-found");
    assert_eq!(missing["detail"], "settings \"tools\" does not exist");

    let anonymous = app
        .call(Method::PUT, PATH, &csrf_headers(), Some(&body))
        .await;
    assert_eq!(anonymous.status, 401, "{}", anonymous.text());
    for (method, sent) in [(Method::PUT, Some(&body)), (Method::DELETE, None)] {
        app.call(method, PATH, &moderator.write_headers(), sent)
            .await
            .assert_problem(403, "forbidden");
    }
    assert_eq!(app.get(PATH).await.status, 404);

    let created = app
        .call(Method::PUT, PATH, &admin.write_headers(), Some(&body))
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    assert_eq!(
        created.json()["diff"],
        json!([{"pointer": "/disabled", "after": ["jwt"]}])
    );
    let read = app.get(PATH).await;
    assert_eq!(read.status, 200);
    assert_eq!(read.json()["disabled"], json!(["jwt"]));
    assert_eq!(
        read.json().as_object().unwrap().keys().collect::<Vec<_>>(),
        ["disabled", "meta"]
    );
    let reset = app
        .call(Method::DELETE, PATH, &admin.write_headers(), None)
        .await;
    assert_eq!(reset.status, 200, "{}", reset.text());
    assert_eq!(app.get(PATH).await.status, 404);
}

#[tokio::test]
async fn ids_of_tools_only_and_a_dry_run_changes_nothing() {
    let app = TestApp::new(Policy::AllowAll);
    let refused = app
        .put_json(PATH, &json!({"disabled": ["jwt", "jwtt", "jwt"]}), &[])
        .await
        .problem(422, "validation-failed");
    let found: Vec<(&str, &str)> = refused["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| {
            (
                error["pointer"].as_str().unwrap(),
                error["code"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("/disabled/1", "invalid_value"),
            ("/disabled/2", "duplicate")
        ]
    );
    for wrong in [
        json!({}),
        json!({"disabled": null}),
        json!({"disabled": "jwt"}),
        json!({"disabled": [1]}),
        json!({"disabled": [], "enabled": []}),
    ] {
        app.put_json(PATH, &wrong, &[])
            .await
            .assert_problem(422, "validation-failed");
    }
    let dry = app
        .put_json(
            &format!("{PATH}?dry_run=true"),
            &json!({"disabled": TOOL_IDS.to_vec()}),
            &[],
        )
        .await;
    assert_eq!(dry.json()["result"], "created", "{}", dry.text());
    assert_eq!(app.get(PATH).await.status, 404);
    // Every tool can be switched off, and the document that was read is one to write.
    let _ = app
        .put_json(PATH, &json!({"disabled": TOOL_IDS.to_vec()}), &[])
        .await;
    let read = app.get(PATH).await.json();
    let again = app.put_json(PATH, &read, &[]).await;
    assert_eq!(again.json()["result"], "unchanged");
}

/// A tool that a newer version dropped stays in a stored list until the next write.
#[tokio::test]
async fn a_stored_id_that_is_no_tool_any_more_still_reads() {
    let app = TestApp::new(Policy::AllowAll);
    let _ = app.put_json(PATH, &json!({"disabled": ["jwt"]}), &[]).await;
    app.sql(r#"UPDATE resources SET body = '{"disabled":["dropped","jwt"]}' WHERE key = 'tools'"#);
    let read = app.get(PATH).await;
    assert_eq!(read.status, 200, "{}", read.text());
    assert_eq!(read.json()["disabled"], json!(["dropped", "jwt"]));
    app.put_json(PATH, &read.json(), &[])
        .await
        .assert_problem(422, "validation-failed");
    let written = app.put_json(PATH, &json!({"disabled": ["jwt"]}), &[]).await;
    assert_eq!(
        written.json()["diff"],
        json!([{"pointer": "/disabled", "before": ["dropped", "jwt"], "after": ["jwt"]}])
    );
}

#[tokio::test]
async fn the_bootstrap_file_takes_the_group() {
    let parse = |document: Value| {
        stuffcloud_app::bootstrap::parse_file(
            json!({"version": 1, "settings": {"tools": document}})
                .to_string()
                .as_bytes(),
        )
    };
    assert_eq!(
        parse(json!({"disabled": ["jwt"]})).unwrap(),
        vec![("settings", "tools", r#"{"disabled":["jwt"]}"#.to_owned())]
    );
    let refused = parse(json!({"disabled": ["nope"]}));
    assert!(
        matches!(
            &refused,
            Err(stuffcloud_app::bootstrap::BootstrapError::Invalid(errors))
                if errors.len() == 1 && errors[0].pointer.as_str() == "/settings/tools/disabled/0"
        ),
        "{refused:?}"
    );
}
