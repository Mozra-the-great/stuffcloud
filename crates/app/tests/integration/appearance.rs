//! The settings group `appearance` (SPEC 12, #199): the season decoration of the web UI. Its read
//! is public (the web UI needs it before anyone logs in), every write needs
//! `admin:settings:write`, and only `auto`, `off` and kern's seventeen set ids are accepted.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::Role;
use stuffcloud_core::settings::SeasonChoice;

use crate::common::{Policy, Reply, TestApp, csrf_headers};

const PATH: &str = "/api/v1/settings/appearance";

fn pointers(reply: &Reply) -> Vec<String> {
    reply.problem(422, "validation-failed")["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| error["pointer"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn anyone_reads_it_and_only_an_admin_writes_it() {
    let app = TestApp::new(Policy::Production);
    let admin = app.login("admin", Role::Admin);
    let moderator = app.login("moderator", Role::Moderator);
    let user = app.login("user", Role::User);
    let body = json!({"season": "christmas"});

    // Never written: 404 for everyone, the defaults apply.
    let missing = app.get(PATH).await.problem(404, "not-found");
    assert_eq!(missing["detail"], "settings \"appearance\" does not exist");

    // Anonymous, a user and a moderator cannot write or reset it.
    let anonymous = app
        .call(Method::PUT, PATH, &csrf_headers(), Some(&body))
        .await;
    assert_eq!(anonymous.status, 401, "{}", anonymous.text());
    for browser in [&user, &moderator] {
        let put = app
            .call(Method::PUT, PATH, &browser.write_headers(), Some(&body))
            .await;
        put.assert_problem(403, "forbidden");
        let delete = app
            .call(Method::DELETE, PATH, &browser.write_headers(), None)
            .await;
        delete.assert_problem(403, "forbidden");
    }
    assert_eq!(app.get(PATH).await.status, 404);

    // The admin sets it; everyone, logged in or not, reads the same document.
    let created = app
        .call(Method::PUT, PATH, &admin.write_headers(), Some(&body))
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    assert_eq!(
        created.json()["diff"],
        json!([{"pointer": "/season", "after": "christmas"}])
    );
    let anonymous = app.get(PATH).await;
    assert_eq!(anonymous.status, 200);
    assert_eq!(anonymous.json()["season"], "christmas");
    assert_eq!(
        anonymous
            .json()
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["meta", "season"]
    );
    let as_user = app
        .call(Method::GET, PATH, &user.read_headers(), None)
        .await;
    assert_eq!(as_user.json(), anonymous.json());

    // The admin switches it off, then resets it to the defaults.
    let off = app
        .call(
            Method::PUT,
            PATH,
            &admin.write_headers(),
            Some(&json!({"season": "off"})),
        )
        .await;
    assert_eq!(off.status, 200, "{}", off.text());
    assert_eq!(off.json()["result"], "updated");
    assert_eq!(
        off.json()["diff"],
        json!([{"pointer": "/season", "before": "christmas", "after": "off"}])
    );
    let reset = app
        .call(Method::DELETE, PATH, &admin.write_headers(), None)
        .await;
    assert_eq!(reset.status, 200, "{}", reset.text());
    assert_eq!(app.get(PATH).await.status, 404);
    // Exactly the three admin writes changed the group; the refused writes changed nothing.
    let actions = app.audit_actions();
    let changes: Vec<&str> = actions
        .iter()
        .map(String::as_str)
        .filter(|action| ["created", "updated", "deleted"].contains(action))
        .collect();
    assert_eq!(changes, ["created", "updated", "deleted"], "{actions:?}");
}

#[tokio::test]
async fn every_choice_round_trips_and_a_dry_run_changes_nothing() {
    let app = TestApp::new(Policy::AllowAll);
    let dry = app
        .put_json(
            &format!("{PATH}?dry_run=true"),
            &json!({"season": "auto"}),
            &[],
        )
        .await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(dry.json()["dry_run"], true);
    assert_eq!(dry.json()["result"], "created");
    assert_eq!(app.get(PATH).await.status, 404);
    for choice in SeasonChoice::ALL {
        let name = choice.as_str();
        let put = app.put_json(PATH, &json!({"season": name}), &[]).await;
        assert!(
            put.status == 200 || put.status == 201,
            "{name}: {}",
            put.text()
        );
        let read = app.get(PATH).await.json();
        assert_eq!(read["season"], name);
        // A client may send the document it read back unchanged (`meta` is ignored).
        let again = app.put_json(PATH, &read, &[]).await;
        assert_eq!(again.json()["result"], "unchanged", "{name}");
    }
}

#[tokio::test]
async fn unknown_season_sets_and_other_fields_are_refused() {
    let app = TestApp::new(Policy::AllowAll);
    for bad in [
        json!("spring"),
        json!("summer"),
        json!("Christmas"),
        json!("new-year"),
        json!("<script>"),
        json!(""),
        Value::Null,
        json!(1),
    ] {
        let reply = app.put_json(PATH, &json!({"season": bad}), &[]).await;
        assert_eq!(pointers(&reply), ["/season"], "{bad}");
    }
    let extra = app
        .put_json(PATH, &json!({"season": "auto", "theme": "light"}), &[])
        .await;
    assert_eq!(pointers(&extra), ["/theme"]);
    let missing = app.put_json(PATH, &json!({}), &[]).await;
    assert_eq!(pointers(&missing), ["/season"]);
    // Nothing of that was stored.
    assert_eq!(app.get(PATH).await.status, 404);
}

#[tokio::test]
async fn the_bootstrap_file_takes_the_group() {
    let writes = stuffcloud_app::bootstrap::parse_file(
        json!({"version": 1, "settings": {"appearance": {"season": "off"}}})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        writes,
        vec![("settings", "appearance", r#"{"season":"off"}"#.to_owned())]
    );
    let refused = stuffcloud_app::bootstrap::parse_file(
        json!({"version": 1, "settings": {"appearance": {"season": "spring"}}})
            .to_string()
            .as_bytes(),
    );
    assert!(
        matches!(
            &refused,
            Err(stuffcloud_app::bootstrap::BootstrapError::Invalid(errors))
                if errors.len() == 1 && errors[0].pointer.as_str() == "/settings/appearance/season"
        ),
        "{refused:?}"
    );
}
