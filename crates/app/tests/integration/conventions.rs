//! The shared resource conventions of ADR 0010 (acceptance criteria of A-01), exercised on
//! the settings group `reserved-names` through the full router and a temporary database.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::server::declared_routes;

use crate::common::{Policy, TestApp};

const PATH: &str = "/api/v1/settings/reserved-names";

fn etag_of(reply: &crate::common::Reply) -> String {
    reply.header("etag").unwrap().to_owned()
}

#[tokio::test]
async fn get_of_a_group_never_written_is_404() {
    let app = TestApp::new(Policy::AllowAll);
    let problem = app.get(PATH).await.problem(404, "not-found");
    assert_eq!(
        problem["detail"],
        "settings \"reserved-names\" does not exist"
    );
}

#[tokio::test]
async fn put_creates_and_get_returns_the_writable_shape_plus_meta() {
    let app = TestApp::new(Policy::AllowAll);
    let created = app
        .put_json(PATH, &json!({"names": ["intranet", "wiki"]}), &[])
        .await;
    assert_eq!(created.status.as_u16(), 201, "{}", created.text());
    let body = created.json();
    assert_eq!(body["result"], "created");
    assert_eq!(body["dry_run"], false);
    assert_eq!(
        body["diff"],
        json!([{"pointer": "/names", "after": ["intranet", "wiki"]}])
    );
    let etag = etag_of(&created);
    assert!(
        etag.starts_with('"') && etag.ends_with('"') && etag.len() == 34,
        "{etag}"
    );
    assert_eq!(body["resource"]["meta"]["etag"], etag);

    let read = app.get(PATH).await;
    assert_eq!(read.status.as_u16(), 200);
    assert_eq!(etag_of(&read), etag);
    let document = read.json();
    assert_eq!(document["names"], json!(["intranet", "wiki"]));
    let meta = &document["meta"];
    assert_eq!(meta["etag"], etag);
    assert_eq!(meta["created_at"], meta["updated_at"]);
    assert!(meta["id"].is_i64());
    assert_eq!(
        document.as_object().unwrap().keys().collect::<Vec<_>>(),
        vec!["meta", "names"]
    );
    assert_eq!(document, body["resource"]);
}

#[tokio::test]
async fn a_repeated_put_reports_unchanged_and_changes_nothing() {
    let app = TestApp::new(Policy::AllowAll);
    let document = json!({"names": ["intranet"]});
    let first = app.put_json(PATH, &document, &[]).await;
    let before = app.get(PATH).await.json();
    let audit_before = app.audit_actions();

    let again = app.put_json(PATH, &document, &[]).await;
    assert_eq!(again.status.as_u16(), 200);
    let body = again.json();
    assert_eq!(body["result"], "unchanged");
    assert_eq!(body["diff"], json!([]));
    assert_eq!(etag_of(&again), etag_of(&first));

    // The clock moved on, yet no timestamp changed and no audit row was written.
    assert_eq!(app.get(PATH).await.json(), before);
    assert_eq!(app.audit_actions(), audit_before);
    assert_eq!(audit_before, vec!["created"]);

    // Sending the GET document back unchanged (with meta) is unchanged too.
    let round_trip = app.put_json(PATH, &before, &[]).await;
    assert_eq!(round_trip.json()["result"], "unchanged");
}

#[tokio::test]
async fn an_update_changes_the_etag_and_updated_at_only() {
    let app = TestApp::new(Policy::AllowAll);
    let first = app
        .put_json(PATH, &json!({"names": ["intranet"]}), &[])
        .await;
    let created = app.get(PATH).await.json();
    let updated = app
        .put_json(PATH, &json!({"names": ["intranet", "vault"]}), &[])
        .await;
    assert_eq!(updated.status.as_u16(), 200);
    let body = updated.json();
    assert_eq!(body["result"], "updated");
    assert_eq!(
        body["diff"],
        json!([{"pointer": "/names", "before": ["intranet"], "after": ["intranet", "vault"]}])
    );
    assert_ne!(etag_of(&updated), etag_of(&first));
    let now = app.get(PATH).await.json();
    assert_eq!(now["meta"]["id"], created["meta"]["id"]);
    assert_eq!(now["meta"]["created_at"], created["meta"]["created_at"]);
    assert_ne!(now["meta"]["updated_at"], created["meta"]["updated_at"]);
    assert_eq!(app.audit_actions(), vec!["created", "updated"]);
}

#[tokio::test]
async fn a_stale_if_match_gives_412_and_changes_nothing() {
    let app = TestApp::new(Policy::AllowAll);
    let first = app
        .put_json(PATH, &json!({"names": ["intranet"]}), &[])
        .await;
    let etag = etag_of(&first);
    let _second = app.put_json(PATH, &json!({"names": ["vault"]}), &[]).await;
    let state = app.get(PATH).await.json();

    for path in [PATH.to_owned(), format!("{PATH}?dry_run=true")] {
        let refused_put = app
            .put_json(&path, &json!({"names": ["other"]}), &[("if-match", &etag)])
            .await;
        refused_put.assert_problem(412, "precondition-failed");
        let refused_delete = app.delete(&path, &[("if-match", &etag)]).await;
        refused_delete.assert_problem(412, "precondition-failed");
    }
    assert_eq!(app.get(PATH).await.json(), state);
    assert_eq!(app.audit_actions(), vec!["created", "updated"]);

    let current = state["meta"]["etag"].as_str().unwrap().to_owned();
    let fresh = app
        .put_json(
            PATH,
            &json!({"names": ["other"]}),
            &[("if-match", &current)],
        )
        .await;
    assert_eq!(fresh.json()["result"], "updated");
}

#[tokio::test]
async fn weak_and_wildcard_preconditions() {
    let app = TestApp::new(Policy::AllowAll);
    let document = json!({"names": ["intranet"]});
    // If-Match on a missing resource fails, even with `*`.
    app.put_json(PATH, &document, &[("if-match", "*")])
        .await
        .assert_problem(412, "precondition-failed");
    // If-None-Match: * creates only.
    let created = app
        .put_json(PATH, &document, &[("if-none-match", "*")])
        .await;
    assert_eq!(created.status.as_u16(), 201);
    app.put_json(PATH, &document, &[("if-none-match", "*")])
        .await
        .assert_problem(412, "precondition-failed");
    // A weak tag never satisfies If-Match.
    let weak = format!("W/{}", etag_of(&created));
    app.put_json(PATH, &document, &[("if-match", &weak)])
        .await
        .assert_problem(412, "precondition-failed");
    // `*` and a list containing the current tag do.
    let list = format!("\"0000\", {}", etag_of(&created));
    for condition in ["*", list.as_str()] {
        let reply = app
            .put_json(PATH, &document, &[("if-match", condition)])
            .await;
        assert_eq!(reply.json()["result"], "unchanged", "{condition}");
    }
}

#[tokio::test]
async fn a_dry_run_changes_nothing_and_returns_the_diff() {
    let app = TestApp::new(Policy::AllowAll);
    let dry = format!("{PATH}?dry_run=true");

    let would_create = app
        .put_json(&dry, &json!({"names": ["intranet"]}), &[])
        .await;
    assert_eq!(
        would_create.status.as_u16(),
        200,
        "dry runs never answer 201"
    );
    let body = would_create.json();
    assert_eq!(body["result"], "created");
    assert_eq!(body["dry_run"], true);
    assert_eq!(
        body["diff"],
        json!([{"pointer": "/names", "after": ["intranet"]}])
    );
    app.get(PATH).await.assert_problem(404, "not-found");
    assert_eq!(app.audit_actions(), Vec::<String>::new());

    let real = app
        .put_json(PATH, &json!({"names": ["intranet"]}), &[])
        .await;
    assert_eq!(
        etag_of(&would_create),
        etag_of(&real),
        "the dry run predicted the ETag"
    );
    let state = app.get(PATH).await.json();

    let would_update = app.put_json(&dry, &json!({"names": ["vault"]}), &[]).await;
    let body = would_update.json();
    assert_eq!(body["result"], "updated");
    assert_eq!(
        body["diff"],
        json!([{"pointer": "/names", "before": ["intranet"], "after": ["vault"]}])
    );
    assert_eq!(body["resource"]["names"], json!(["vault"]));

    let would_delete = app.delete(&dry, &[]).await;
    assert_eq!(would_delete.status.as_u16(), 200);
    let body = would_delete.json();
    assert_eq!(body["result"], "deleted");
    assert_eq!(body["dry_run"], true);
    assert_eq!(
        body["diff"],
        json!([{"pointer": "/names", "before": ["intranet"]}])
    );
    assert!(body.get("resource").is_none());

    assert_eq!(app.get(PATH).await.json(), state);
    assert_eq!(app.audit_actions(), vec!["created"]);
}

/// ADR 0010 addendum "managed as code": the mark is set and cleared by a parameter of the `PUT`,
/// shown in `meta`, and refuses nothing.
#[tokio::test]
async fn a_group_can_be_marked_as_managed_as_code() {
    let app = TestApp::new(Policy::AllowAll);
    let document = json!({"names": ["intranet"]});
    let set = format!("{PATH}?managed=true");
    let created = app.put_json(&set, &document, &[]).await;
    assert_eq!(created.status.as_u16(), 201, "{}", created.text());
    let mark = json!({"pointer": "/meta/managed", "after": true});
    assert_eq!(
        created.json()["diff"],
        json!([{"pointer": "/names", "after": ["intranet"]}, mark])
    );
    let etag = etag_of(&created);
    assert_eq!(app.get(PATH).await.json()["meta"]["managed"], true);
    let again = app.put_json(&set, &document, &[]).await;
    assert_eq!(again.json()["result"], "unchanged");
    assert_eq!(again.json()["diff"], json!([]));

    // By hand: accepted, and the mark stays, also when the document of a GET without it comes back.
    let by_hand = app
        .put_json(PATH, &json!({"names": ["wiki"], "meta": {}}), &[])
        .await;
    assert_eq!(by_hand.json()["result"], "updated");
    assert_eq!(by_hand.json()["resource"]["meta"]["managed"], true);
    let back = app.put_json(PATH, &document, &[]).await;
    assert_eq!(etag_of(&back), etag, "the mark is not in the tag");

    let clear = format!("{PATH}?managed=false");
    let cleared = json!([{"pointer": "/meta/managed", "before": true, "after": false}]);
    let dry = app
        .put_json(&format!("{clear}&dry_run=true"), &document, &[])
        .await
        .json();
    assert_eq!(
        (&dry["result"], &dry["diff"]),
        (&json!("updated"), &cleared)
    );
    assert_eq!(app.get(PATH).await.json()["meta"]["managed"], true);
    let real = app.put_json(&clear, &document, &[]).await.json();
    assert_eq!(real["diff"], cleared);
    assert!(real["resource"]["meta"].get("managed").is_none());
    assert!(app.get(PATH).await.json()["meta"].get("managed").is_none());
    assert_eq!(
        app.audit_actions(),
        [
            "created",
            "managed.set",
            "updated",
            "updated",
            "managed.cleared"
        ]
    );

    app.put_json(&format!("{PATH}?managed=yes"), &document, &[])
        .await
        .assert_problem(400, "bad-request");
    app.delete(&set, &[])
        .await
        .assert_problem(400, "bad-request");
}

/// #414: the mark goes with the group, and that is said and written down like every change of it.
#[tokio::test]
async fn deleting_a_marked_group_clears_the_mark() {
    let app = TestApp::new(Policy::AllowAll);
    let document = json!({"names": ["intranet"]});
    let names = json!({"pointer": "/names", "before": ["intranet"]});
    let mark = json!({"pointer": "/meta/managed", "before": true});
    let marked = app
        .put_json(&format!("{PATH}?managed=true"), &document, &[])
        .await;
    assert_eq!(marked.status.as_u16(), 201);
    for path in [format!("{PATH}?dry_run=true"), PATH.to_owned()] {
        let gone = app.delete(&path, &[]).await.json();
        assert_eq!(gone["diff"], json!([names, mark]), "{path}");
    }
    let _plain = app.put_json(PATH, &document, &[]).await;
    let gone = app.delete(PATH, &[]).await.json();
    assert_eq!(gone["diff"], json!([names]));
    assert_eq!(
        app.audit_actions(),
        [
            "created",
            "managed.set",
            "deleted",
            "managed.cleared",
            "created",
            "deleted"
        ]
    );
}

#[tokio::test]
async fn unknown_fields_other_than_meta_are_refused() {
    let app = TestApp::new(Policy::AllowAll);
    let problem = app
        .put_json(PATH, &json!({"names": [], "extra": true}), &[])
        .await
        .problem(422, "validation-failed");
    assert_eq!(
        problem["errors"],
        json!([{"pointer": "/extra", "code": "unknown_field", "detail": "unknown field \"extra\""}])
    );
    let with_meta = app
        .put_json(
            PATH,
            &json!({"names": [], "meta": {"etag": "\"x\"", "id": 99}}),
            &[],
        )
        .await;
    assert_eq!(with_meta.status.as_u16(), 201, "{}", with_meta.text());
    assert_eq!(with_meta.json()["resource"]["names"], json!([]));
}

#[tokio::test]
async fn all_field_errors_come_back_in_one_response() {
    let app = TestApp::new(Policy::AllowAll);
    let problem = app
        .put_json(
            PATH,
            &json!({"names": ["intranet", "Docs", "ab", "intranet"], "zzz": 1, "aaa": 2}),
            &[],
        )
        .await
        .problem(422, "validation-failed");
    let errors: Vec<(String, String)> = problem["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["pointer"].as_str().unwrap().to_owned(),
                e["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        errors,
        vec![
            ("/aaa".to_owned(), "unknown_field".to_owned()),
            ("/zzz".to_owned(), "unknown_field".to_owned()),
            ("/names/1".to_owned(), "invalid_value".to_owned()),
            ("/names/2".to_owned(), "invalid_value".to_owned()),
            ("/names/3".to_owned(), "duplicate".to_owned()),
        ]
    );
    assert_eq!(problem["detail"], "5 invalid fields");
    assert_eq!(app.audit_actions(), Vec::<String>::new());

    let missing = app
        .put_json(PATH, &json!({}), &[])
        .await
        .problem(422, "validation-failed");
    assert_eq!(missing["errors"][0]["code"], "missing_field");
    let wrong_type = app
        .put_json(PATH, &json!({"names": "intranet"}), &[])
        .await
        .problem(422, "validation-failed");
    assert_eq!(wrong_type["errors"][0]["pointer"], "/names");
    assert_eq!(wrong_type["errors"][0]["code"], "invalid_type");
}

#[tokio::test]
async fn delete_removes_and_a_missing_resource_is_404() {
    let app = TestApp::new(Policy::AllowAll);
    app.delete(PATH, &[]).await.assert_problem(404, "not-found");
    let created = app
        .put_json(PATH, &json!({"names": ["intranet"]}), &[])
        .await;
    let deleted = app.delete(PATH, &[("if-match", &etag_of(&created))]).await;
    assert_eq!(deleted.status.as_u16(), 200, "{}", deleted.text());
    assert_eq!(deleted.json()["result"], "deleted");
    app.get(PATH).await.assert_problem(404, "not-found");
    assert_eq!(app.audit_actions(), vec!["created", "deleted"]);
}

#[tokio::test]
async fn request_problems() {
    let app = TestApp::new(Policy::AllowAll);
    let send = |content_type: Option<&'static str>, body: &'static str| {
        let mut builder = axum::http::Request::put(PATH);
        for (name, value) in crate::common::csrf_headers() {
            builder = builder.header(name, value);
        }
        if let Some(value) = content_type {
            builder = builder.header("content-type", value);
        }
        builder.body(axum::body::Body::from(body)).unwrap()
    };
    let malformed = app
        .send(send(Some("application/json"), "{\"names\":"))
        .await;
    let json = malformed.problem(400, "malformed-body");
    assert!(
        json["detail"]
            .as_str()
            .unwrap()
            .starts_with("the body is not valid JSON")
    );
    app.send(send(Some("text/plain"), "{}"))
        .await
        .assert_problem(415, "unsupported-media-type");
    app.send(send(None, "{}"))
        .await
        .assert_problem(415, "unsupported-media-type");
    let query = app
        .put_json(&format!("{PATH}?dryrun=true"), &json!({"names": []}), &[])
        .await
        .problem(400, "bad-request");
    assert_eq!(query["detail"], "unknown query parameter \"dryrun\"");
    app.put_json(&format!("{PATH}?dry_run=yes"), &json!({"names": []}), &[])
        .await
        .assert_problem(400, "bad-request");
    app.put_json(PATH, &json!({"names": []}), &[("if-match", "no-quotes")])
        .await
        .assert_problem(400, "bad-request");
    app.delete(&format!("{PATH}?force=true"), &[])
        .await
        .assert_problem(400, "bad-request");
    app.delete(PATH, &[("if-match", "x")])
        .await
        .assert_problem(400, "bad-request");
    assert!(
        app.audit_actions().is_empty(),
        "no refused request wrote anything"
    );
}

#[tokio::test]
async fn bodies_above_the_limit_are_refused() {
    let limits = stuffcloud_app::config::Limits {
        max_body_bytes: 1024,
        ..stuffcloud_app::config::Limits::default()
    };
    let app = TestApp::with_limits(Policy::AllowAll, limits);
    let names: Vec<String> = (0..200).map(|i| format!("name{i:04}")).collect();
    let problem = app
        .put_json(PATH, &json!({"names": names}), &[])
        .await
        .problem(413, "payload-too-large");
    assert_eq!(problem["detail"], "the body is larger than 1024 bytes");
    let small = app
        .put_json(PATH, &json!({"names": ["intranet"]}), &[])
        .await;
    assert_eq!(small.status.as_u16(), 201);
}

#[tokio::test]
async fn the_production_policy_refuses_every_write() {
    let app = TestApp::new(Policy::Production);
    let document = json!({"names": ["intranet"]});
    let problem = app
        .put_json(PATH, &document, &[])
        .await
        .problem(401, "unauthenticated");
    assert_eq!(
        problem["detail"],
        "this needs a login or an API token (admin:settings:write)"
    );
    app.put_json(&format!("{PATH}?dry_run=true"), &document, &[])
        .await
        .assert_problem(401, "unauthenticated");
    // Authorisation comes first: even an invalid request learns nothing more.
    app.put_json(&format!("{PATH}?bogus"), &json!({"x": 1}), &[])
        .await
        .assert_problem(401, "unauthenticated");
    app.delete(PATH, &[])
        .await
        .assert_problem(401, "unauthenticated");
    // Reads are allowed.
    app.get(PATH).await.assert_problem(404, "not-found");
    assert_eq!(app.audit_actions(), Vec::<String>::new());
}

/// Two valid documents of a settings group that differ, for the walk through every group below.
///
/// **A new settings group** needs a line here, nothing else: the walk takes the groups from the routes the
/// app declares and stops at one it does not know. Its `GET`, `PUT` and `DELETE` have to follow the
/// conventions of ADR 0010, and an unwritten group is a 404 (the defaults apply). The documents hold no
/// new secret value: a secret is encrypted anew at each write, so the same value again is not a question
/// of these conventions (`secrets.rs` has those tests). What the defaults do is tested with the group.
fn two_documents(group: &str) -> (Value, Value) {
    let smtp = |port: u16| {
        json!({
            "host": "smtp.example.com",
            "port": port,
            "security": "none",
            "username": null,
            "password": null,
            "from": "noreply@example.com",
            "from_name": "stuffcloud",
        })
    };
    let oidc = |name: &str| {
        json!({
            "name": name,
            "issuer": "https://id.example.com/application/o/stuffcloud/",
            "client_id": "stuffcloud",
            "client_secret": null,
            "scopes": ["profile", "email"],
            "provisioning": "create",
            "groups_claim": null,
            "roles": [],
        })
    };
    let quotas = |sites: u32| {
        json!({
            "sites_per_account": sites,
            "site_megabytes": 200,
            "site_files": 5000,
            "site_folders": 5000,
            "storage_megabytes": 5000,
        })
    };
    match group {
        "appearance" => (json!({"season": "off"}), json!({"season": "winter"})),
        "legal" => {
            let legal = |imprint: &str| {
                json!({
                    "imprint": imprint,
                    "abuse_email": "",
                    "privacy_additions_en": "",
                    "privacy_additions_de": "",
                })
            };
            (legal("Example Operator"), legal(""))
        }
        "lifetimes" => {
            let lifetimes =
                |days: u32| json!({"default_lifetime": "7d", "max_days": days, "grace_days": 3});
            (lifetimes(90), lifetimes(91))
        }
        "oidc" => (oidc("Login"), oidc("Sign in")),
        "quotas" => (quotas(5), quotas(6)),
        "archives" => {
            let archives =
                |ratio: u32| json!({"ratio": ratio, "at_once": 4, "at_once_per_account": 2});
            (archives(50), archives(60))
        }
        "blocklist" => {
            let entries = |texts: u32| json!({"hashes": 500, "paths": 20, "texts": texts});
            (entries(10), entries(11))
        }
        "anonymous-sites" => {
            let sites = |sites: u32| {
                json!({
                    "site_megabytes": 5, "site_files": 50, "site_folders": 20, "max_days": 7, "sites": sites, "storage_megabytes": 40,
                })
            };
            (sites(10), sites(11))
        }
        "texts" => {
            let texts = |files: u32| json!({"max_files": files, "file_kilobytes": 100, "text_kilobytes": 200, "pictures": false});
            (texts(10), texts(11))
        }
        "reserved-names" => (json!({"names": ["intranet"]}), json!({"names": ["wiki"]})),
        "provider-only" => (
            json!({"access_days": 7, "new_accounts": false}),
            json!({"access_days": 14, "new_accounts": true}),
        ),
        "second-factor" => (
            json!({"required_for": "nobody", "deadline_days": 30}),
            json!({"required_for": "administrators", "deadline_days": 14}),
        ),
        "signup" => (json!({"mode": "open"}), json!({"mode": "invite-only"})),
        "smtp" => (smtp(25), smtp(2525)),
        "tokens" => (json!({"admin_max_days": 30}), json!({"admin_max_days": 31})),
        "tools" => (json!({"disabled": ["jwt"]}), json!({"disabled": []})),
        new => panic!(
            "the settings group {new:?} is new: say here which two documents to test it with"
        ),
    }
}

/// The answer to a write without what only a real write knows: the times and the id.
fn planned(reply: &crate::common::Reply) -> Value {
    let mut body = reply.json();
    body["dry_run"] = json!("either");
    if let Some(resource) = body.get_mut("resource") {
        resource["meta"] = resource["meta"]["etag"].clone();
    }
    body
}

/// The acceptance criterion of #39, for every settings group the app declares: unchanged `PUT`, stale
/// `If-Match`, dry run and `DELETE`, each with the audit rows it leaves and does not leave.
#[tokio::test]
async fn every_settings_group_follows_the_conventions() {
    let groups: Vec<String> = declared_routes()
        .into_iter()
        .filter(|route| route.method == Method::PUT)
        .filter_map(|route| {
            let group = route.path.strip_prefix("/api/v1/settings/")?;
            Some(group.to_owned())
        })
        .collect();
    assert!(groups.len() >= 8, "{groups:?}");
    for group in &groups {
        let app = TestApp::new(Policy::AllowAll);
        let path = format!("/api/v1/settings/{group}");
        let dry = format!("{path}?dry_run=true");
        let (first, second) = two_documents(group);
        let rows = || -> Vec<String> {
            let log = app.db.audit_log().unwrap().into_iter();
            log.map(|row| {
                assert_eq!((row.kind.as_str(), &row.key), ("settings", group));
                row.action
            })
            .collect()
        };
        app.get(&path).await.assert_problem(404, "not-found");
        app.delete(&path, &[])
            .await
            .assert_problem(404, "not-found");

        // A dry run answers like the write, but for the status of a new one, and writes nothing.
        let would = app.put_json(&dry, &first, &[]).await;
        assert_eq!(would.status, 200, "{group}: {}", would.text());
        assert_eq!(would.json()["dry_run"], true, "{group}");
        app.get(&path).await.assert_problem(404, "not-found");
        assert_eq!(rows(), [""; 0], "{group}");
        let created = app.put_json(&path, &first, &[]).await;
        assert_eq!(created.status, 201, "{group}: {}", created.text());
        assert_eq!(created.json()["dry_run"], false, "{group}");
        assert_eq!(created.json()["result"], "created", "{group}");
        assert_eq!(planned(&would), planned(&created), "{group}");
        let old = etag_of(&created);
        assert_eq!(etag_of(&would), old, "{group}");
        let state = app.get(&path).await.json();

        // The same document again, and what `GET` returned.
        for document in [&first, &state] {
            for target in [&dry, &path] {
                let same = app.put_json(target, document, &[("if-match", &old)]).await;
                assert_eq!(same.status, 200, "{group}: {}", same.text());
                assert_eq!(same.json()["result"], "unchanged", "{group}");
                assert_eq!(same.json()["diff"], json!([]), "{group}");
                assert_eq!(etag_of(&same), old, "{group}");
            }
        }
        assert_eq!(app.get(&path).await.json(), state, "{group}");
        assert_eq!(rows(), ["created"], "{group}");

        let would = app.put_json(&dry, &second, &[]).await;
        assert_eq!(app.get(&path).await.json(), state, "{group}");
        assert_eq!(rows(), ["created"], "{group}");
        let updated = app.put_json(&path, &second, &[("if-match", &old)]).await;
        assert_eq!(updated.status, 200, "{group}: {}", updated.text());
        assert_eq!(updated.json()["result"], "updated", "{group}");
        assert_ne!(updated.json()["diff"], json!([]), "{group}");
        assert_eq!(planned(&would), planned(&updated), "{group}");
        assert_ne!(etag_of(&updated), old, "{group}");
        let state = app.get(&path).await.json();

        // The version before: refused, whatever is asked for.
        for target in [&dry, &path] {
            for document in [&first, &second] {
                app.put_json(target, document, &[("if-match", &old)])
                    .await
                    .assert_problem(412, "precondition-failed");
            }
            app.delete(target, &[("if-match", &old)])
                .await
                .assert_problem(412, "precondition-failed");
        }
        assert_eq!(app.get(&path).await.json(), state, "{group}");
        assert_eq!(rows(), ["created", "updated"], "{group}");

        // Back to the defaults: nothing is stored, and nothing of it is left for the next write.
        let would = app.delete(&dry, &[]).await;
        assert_eq!(app.get(&path).await.json(), state, "{group}");
        assert_eq!(rows(), ["created", "updated"], "{group}");
        let current = etag_of(&updated);
        let deleted = app.delete(&path, &[("if-match", &current)]).await;
        assert_eq!(deleted.status, 200, "{group}: {}", deleted.text());
        assert_eq!(deleted.json()["result"], "deleted", "{group}");
        assert_eq!(planned(&would), planned(&deleted), "{group}");
        app.get(&path).await.assert_problem(404, "not-found");
        assert_eq!(rows(), ["created", "updated", "deleted"], "{group}");
        let again = app.put_json(&path, &first, &[]).await;
        assert_eq!(again.json()["diff"], created.json()["diff"], "{group}");
    }
}
