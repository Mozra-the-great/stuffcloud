//! Write-only secrets end to end (#152, ADR 0010 addendum "write-only secrets"), with the SMTP
//! password as the first of them:
//!
//! - a value goes in through the settings group and never comes out: not in an answer, a problem, a
//!   dry run, the metrics, the audit log or the files of the database (the canary test; the log is
//!   in `tests/logging.rs`);
//! - the mailer uses it; without its key mail is off and says so, and everything else works;
//! - a ciphertext that was moved or changed does not open, and neither does one whose server was changed
//!   in the database (#366);
//! - keys are replaced without entering the value again, also while values are written;
//! - an API token never sets, replaces or clears one, and may encrypt again.

use std::sync::Arc;

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::secrets::Vault;
use stuffcloud_core::keyring::Place;
use stuffcloud_core::secret::Secret;
use stuffcloud_core::session::Role;
use stuffcloud_db::{Database, Preconditions, SecretAction, SecretWrite, WriteContext};

use crate::common::{Browser, Policy, Reply, TestApp, bearer, key_file, vault};
use crate::mail::{
    FEATURES, METRICS, REQUEST, SMTP, account, admin, ask, configure, features_body, smtp_body,
    until,
};

const STATUS: &str = "/api/v1/admin/secrets";
const REWRAP: &str = "/api/v1/admin/secrets/rewrap";
const CANARY: &str = "canary-3f9d-smtp-password";

fn with_password(password: &Value) -> Value {
    let mut body = smtp_body();
    body["password"] = password.clone();
    body
}

fn value(secret: &str) -> Value {
    with_password(&json!({"value": secret}))
}

fn kept() -> Value {
    with_password(&json!({"stored": true}))
}

async fn put(app: &TestApp, admin: &Browser, body: &Value) -> Reply {
    app.call(Method::PUT, SMTP, &admin.write_headers(), Some(body))
        .await
}

async fn read(app: &TestApp, admin: &Browser, path: &str) -> Value {
    let reply = app
        .call(Method::GET, path, &admin.read_headers(), None)
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    reply.json()
}

async fn rewrap(app: &TestApp, admin: &Browser, query: &str) -> Reply {
    app.call(
        Method::POST,
        &format!("{REWRAP}{query}"),
        &admin.write_headers(),
        None,
    )
    .await
}

fn opened(app: &TestApp, keys: &Vault) -> String {
    let secrets = app.db.secrets().unwrap();
    assert_eq!(secrets.len(), 1);
    keys.open(&secrets[0]).unwrap().expose().to_owned()
}

/// Writes the `smtp` group with [`CANARY`] as the stored password, sealed by `keys`, without the
/// API.
pub(crate) fn store_smtp(db: &Database, keys: &Vault) {
    let place = Place {
        kind: "settings",
        key: "smtp",
        field: "password",
        bound: r#"[["host","smtp.example.com"],["port",587],["security","starttls"]]"#,
    };
    let sealed = keys.seal(&place, &Secret::new(CANARY.to_owned())).unwrap();
    let _ = db
        .put_with_secrets(
            "settings",
            "smtp",
            &kept().to_string(),
            &[SecretWrite {
                field: "password",
                binding: &[],
                action: SecretAction::Set(sealed),
            }],
            &Preconditions::default(),
            &WriteContext {
                now: 1,
                actor: None,
                dry_run: false,
            },
        )
        .unwrap();
}

/// Every byte the database has on the disk: the file, the write-ahead log and its index.
fn files(app: &TestApp) -> Vec<(String, Vec<u8>)> {
    std::fs::read_dir(app.dir.path())
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().to_string_lossy().into_owned(),
                std::fs::read(entry.path()).unwrap_or_default(),
            )
        })
        .collect()
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

/// The canary test of the acceptance criteria. Everything the API answers is kept and searched.
#[tokio::test]
async fn a_value_that_went_in_never_comes_out() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    let mut answers = Vec::new();
    let mut call = async |method: Method, path: &str, body: Option<Value>, status: u16| {
        let reply = app
            .call(method, path, &admin.write_headers(), body.as_ref())
            .await;
        assert_eq!(reply.status, status, "{path}: {}", reply.text());
        let headers = format!("{:?}", reply.headers);
        answers.push(format!("{headers} {}", reply.text()));
        reply.text()
    };
    let dry = format!("{SMTP}?dry_run=true");
    let _ = call(Method::PUT, &dry, Some(value(CANARY)), 200).await;
    let _ = call(Method::PUT, SMTP, Some(value(CANARY)), 201).await;
    let _ = call(Method::GET, SMTP, None, 200).await;
    let _ = call(Method::PUT, &dry, Some(value(&format!("{CANARY}-2"))), 200).await;
    let _ = call(Method::PUT, SMTP, Some(value(&format!("{CANARY}-2"))), 200).await;
    let _ = call(Method::PUT, SMTP, Some(kept()), 200).await;
    // Refused documents: too long, a character that is not allowed, several members, no object,
    // another field that is wrong, one that does not exist, and the server changed.
    for password in [
        json!({"value": CANARY.repeat(60)}),
        json!({"value": format!("{CANARY}\n")}),
        json!({"value": CANARY, "stored": true}),
        json!({"value": [CANARY]}),
        json!({"ref": CANARY}),
        json!({CANARY: "x"}),
        json!(CANARY),
        json!([CANARY]),
    ] {
        let _ = call(Method::PUT, SMTP, Some(with_password(&password)), 422).await;
    }
    let mut wrong = value(CANARY);
    wrong["port"] = json!(0);
    let _ = call(Method::PUT, SMTP, Some(wrong), 422).await;
    let mut moved = kept();
    moved["host"] = json!("other.example.com");
    let _ = call(Method::PUT, SMTP, Some(moved), 409).await;
    let _ = call(Method::GET, STATUS, None, 200).await;
    let _ = call(Method::POST, REWRAP, None, 200).await;
    // The mail goes out with it.
    assert_eq!(ask(&app, "alice").await.status, 202);
    until(|| app.mail.sent().len() == 1).await;
    let login = app.mail.servers().remove(0).login.unwrap();
    assert_eq!(login.password.expose(), format!("{CANARY}-2"));
    let _ = call(Method::GET, METRICS, None, 200).await;
    // The files while the value is stored, and once more after it was cleared.
    let key_text = key_file(&crate::common::KEYS);
    let key = key_text.split_once(':').unwrap().1;
    for clear in [false, true] {
        if clear {
            let _ = call(Method::DELETE, SMTP, None, 200).await;
            assert_eq!(app.db.secrets().unwrap(), []);
        }
        let files = files(&app);
        assert!(files.iter().any(|(name, _)| name == "test.sqlite3-wal"));
        // A control: the search does find what is stored in plain text.
        assert!(
            files
                .iter()
                .any(|(_, bytes)| contains(bytes, "smtp.example.com"))
        );
        for (name, bytes) in &files {
            assert!(!contains(bytes, CANARY), "{name}");
            assert!(!contains(bytes, key), "{name}");
        }
    }
    let audit = format!("{:?}", app.db.audit_log().unwrap());
    for event in ["secret.set", "secret.clear"] {
        assert!(audit.contains(event), "{audit}");
    }
    answers.push(audit);
    for (index, answer) in answers.iter().enumerate() {
        assert!(!answer.contains(CANARY), "answer {index}");
        assert!(!answer.contains(key), "answer {index}");
    }
}

#[tokio::test]
async fn a_secret_is_set_kept_replaced_and_cleared() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let keys = vault(&crate::common::KEYS);
    let change = |reply: &Reply| reply.json()["secrets"][0].clone();
    let missing = put(&app, &admin, &kept()).await;
    assert_eq!(
        missing.problem(422, "validation-failed")["errors"][0]["pointer"],
        "/password/stored"
    );
    let set = put(&app, &admin, &value("first")).await;
    assert_eq!(set.status, 201, "{}", set.text());
    assert_eq!(
        change(&set),
        json!({"pointer": "/password", "change": "set"})
    );
    let document = read(&app, &admin, SMTP).await;
    assert_eq!(document["password"], json!({"stored": true}));
    let meta = &document["meta"]["secrets"]["password"];
    assert_eq!(meta["state"], "available");
    assert_eq!(meta["key_id"], "k1");
    assert!(meta["set_at"].is_string());
    // What GET answers is a valid PUT that changes nothing.
    let mut same = document.clone();
    let _meta = same.as_object_mut().unwrap().remove("meta");
    let reply = put(&app, &admin, &same).await;
    assert_eq!(reply.json()["result"], "unchanged", "{}", reply.text());
    assert_eq!(read(&app, &admin, SMTP).await, document);
    // Another field changes, the secret stays.
    let mut renamed = kept();
    renamed["from_name"] = json!("Mail of the instance");
    let reply = put(&app, &admin, &renamed).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(change(&reply)["change"], "kept");
    assert_eq!(opened(&app, &keys), "first");
    // Another login at the same server: the password goes nowhere new.
    let mut login = kept();
    login["username"] = json!("another");
    let reply = put(&app, &admin, &login).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(change(&reply)["change"], "kept");
    assert_eq!(opened(&app, &keys), "first");
    // The same value again is a replacement: the server never says whether it was the same.
    let before = read(&app, &admin, SMTP).await["meta"]["etag"].clone();
    let reply = put(&app, &admin, &value("first")).await;
    assert_eq!(change(&reply)["change"], "replaced");
    assert_ne!(read(&app, &admin, SMTP).await["meta"]["etag"], before);
    // The server changes: the stored password is not sent to another one.
    for (field, other) in [
        ("host", json!("mail.attacker.test")),
        ("port", json!(2525)),
        ("security", json!("tls")),
    ] {
        let mut moved = kept();
        moved[field] = other;
        let refused = put(&app, &admin, &moved).await;
        let problem = refused.problem(409, "secret-needs-reentry");
        assert!(problem["detail"].as_str().unwrap().contains(field));
        moved["password"] = json!({"value": "for the new server"});
        assert_eq!(put(&app, &admin, &moved).await.status, 200);
        assert_eq!(put(&app, &admin, &value("first")).await.status, 200);
    }
    // A reference takes its place, and the ciphertext is gone.
    let reply = put(&app, &admin, &smtp_body()).await;
    assert_eq!(change(&reply)["change"], "cleared");
    assert_eq!(app.db.secrets().unwrap(), []);
    assert!(read(&app, &admin, SMTP).await["meta"]["secrets"].is_null());
    // Deleting the group says whether a stored secret went with it.
    let delete = async || {
        app.call(Method::DELETE, SMTP, &admin.write_headers(), None)
            .await
            .json()["secrets"]
            .clone()
    };
    assert_eq!(delete().await, Value::Null);
    assert_eq!(put(&app, &admin, &value("last")).await.status, 201);
    assert_eq!(
        delete().await,
        json!([{"pointer": "/password", "change": "cleared"}])
    );
    assert_eq!(app.db.secrets().unwrap(), []);
}

#[tokio::test]
async fn without_its_key_mail_is_off_and_says_why_and_the_rest_works() {
    let mut app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    store_smtp(&app.db, &vault(&crate::common::KEYS));
    let before = app.db.secrets().unwrap();
    let broken = Vault::from_env(
        &stuffcloud_app::config::MapEnvironment::default().with("STUFFCLOUD_SECRETS_KEY", CANARY),
    );
    for (keys, reason, writable) in [
        (Vault::without_key(), "key_not_configured", false),
        (broken, "key_invalid", false),
        (vault(&[("k2", 2)]), "key_missing", true),
        (vault(&[("k1", 2)]), "cannot_decrypt", true),
    ] {
        app = app.restarted(keys);
        let status = read(&app, &admin, STATUS).await;
        assert_eq!(status["writable"], writable, "{status}");
        assert_eq!(
            status["unavailable"],
            json!([{"kind": "settings", "key": "smtp", "field": "password", "reason": reason}])
        );
        let document = read(&app, &admin, SMTP).await;
        assert_eq!(document["host"], "smtp.example.com");
        assert_eq!(document["meta"]["secrets"]["password"]["reason"], reason);
        assert_eq!(app.get(FEATURES).await.json(), features_body(false));
        ask(&app, "alice")
            .await
            .assert_problem(409, "mail-not-configured");
        let metrics = app.get(METRICS).await.text();
        assert!(metrics.contains("\nstuffcloud_secrets_unavailable 1\n"));
        // A value is refused without a key, a dry run too, and nothing is overwritten.
        if !writable {
            for query in ["", "?dry_run=true"] {
                let refused = app
                    .call(
                        Method::PUT,
                        &format!("{SMTP}{query}"),
                        &admin.write_headers(),
                        Some(&value("another")),
                    )
                    .await;
                let problem = refused.problem(409, "secrets-not-configured");
                assert!(problem["detail"].as_str().unwrap().contains("\"ref\""));
            }
            rewrap(&app, &admin, "")
                .await
                .assert_problem(409, "secrets-not-configured");
        }
        assert_eq!(app.db.secrets().unwrap(), before);
    }
    assert!(app.mail.servers().is_empty(), "no mail server was used");
    // The right key again: nothing was lost.
    app = app.restarted(vault(&crate::common::KEYS));
    assert_eq!(app.get(FEATURES).await.json(), features_body(true));
    assert_eq!(ask(&app, "alice").await.status, 202);
    until(|| app.mail.sent().len() == 1).await;
    // Without any key a reference works as before.
    app = app.restarted(Vault::without_key());
    assert_eq!(put(&app, &admin, &smtp_body()).await.status, 200);
    assert_eq!(app.get(FEATURES).await.json(), features_body(true));
}

#[tokio::test]
async fn a_moved_or_changed_ciphertext_does_not_open() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    assert_eq!(put(&app, &admin, &value(CANARY)).await.status, 201);
    let state = async || {
        read(&app, &admin, SMTP).await["meta"]["secrets"]["password"]["state"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(state().await, "available");
    // The ciphertext of another field, encrypted under the same key, put in the row by somebody
    // who can write the database.
    let place = Place {
        kind: "settings",
        key: "smtp",
        field: "username",
        bound: "[]",
    };
    let other = vault(&crate::common::KEYS)
        .seal(&place, &Secret::new("of another field".to_owned()))
        .unwrap();
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<Vec<_>>()
            .concat()
    };
    let original = app.db.secrets().unwrap().remove(0).sealed;
    for (sealed, expected) in [(other, "unavailable"), (original, "available")] {
        app.sql(&format!(
            "UPDATE secrets SET nonce = x'{}', ciphertext = x'{}'",
            hex(&sealed.nonce),
            hex(&sealed.ciphertext)
        ));
        assert_eq!(state().await, expected);
    }
}

/// #383: the tag of a row that was changed in the database is still the one of the right document, so
/// putting that document looked like no change and the wrong server stayed. Every settings group.
#[tokio::test]
async fn putting_the_right_document_repairs_a_changed_row() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let mut other_smtp = smtp_body();
    other_smtp["host"] = json!("mail.attacker.test");
    for (group, right, wrong) in [
        (
            "reserved-names",
            json!({"names": ["intranet"]}),
            json!({"names": []}),
        ),
        (
            "signup",
            json!({"mode": "invite-only"}),
            json!({"mode": "open"}),
        ),
        (
            "tokens",
            json!({"admin_max_days": 30}),
            json!({"admin_max_days": 90}),
        ),
        (
            "appearance",
            json!({"season": "off"}),
            json!({"season": "auto"}),
        ),
        (
            "legal",
            json!({"imprint": "a", "abuse_email": "", "privacy_additions_en": "", "privacy_additions_de": ""}),
            json!({"imprint": "b", "abuse_email": "", "privacy_additions_en": "", "privacy_additions_de": ""}),
        ),
        (
            "tools",
            json!({"disabled": ["jwt"]}),
            json!({"disabled": []}),
        ),
        ("smtp", smtp_body(), other_smtp),
    ] {
        let path = format!("/api/v1/settings/{group}");
        let headers = admin.write_headers();
        let put = async |body: &Value, query: &str| {
            let url = format!("{path}{query}");
            let reply = app.call(Method::PUT, &url, &headers, Some(body)).await;
            assert!(reply.status.is_success(), "{group}: {}", reply.text());
            reply.json()
        };
        let body_of = || app.db.get("settings", group).unwrap().unwrap().body;
        let _ = put(&wrong, "").await;
        let wrong_body = body_of();
        let before = put(&right, "").await;
        app.sql(&format!(
            "UPDATE resources SET body = '{wrong_body}' WHERE key = '{group}'"
        ));
        let audit = app.audit_actions().len();
        let planned = put(&right, "?dry_run=true").await;
        assert_eq!(planned["result"], "updated", "{group}");
        assert_eq!(body_of(), wrong_body, "{group}");
        let repaired = put(&right, "").await;
        assert_eq!(repaired["result"], "updated", "{group}");
        assert_eq!(repaired["diff"], planned["diff"], "{group}");
        assert_ne!(repaired["diff"], json!([]), "{group}");
        assert_eq!(
            repaired["resource"]["meta"]["etag"], before["resource"]["meta"]["etag"],
            "{group}: the tag names the document"
        );
        assert_ne!(body_of(), wrong_body, "{group}");
        assert_eq!(app.audit_actions()[audit..], ["repaired"], "{group}");
        assert_eq!(put(&right, "").await["result"], "unchanged", "{group}");
        assert_eq!(app.audit_actions().len(), audit + 1, "{group}");
    }
}

/// #395: a body that is no document at all was replaced, and the answer was an error of the server, for
/// a dry run and for the delete too.
#[tokio::test]
async fn a_row_that_is_no_document_can_be_replaced_and_deleted() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let headers = admin.write_headers();
    let path = "/api/v1/settings/signup";
    let right = json!({"mode": "invite-only"});
    let send = async |method: Method, query: &str, body: Option<&Value>| {
        app.call(method, &format!("{path}{query}"), &headers, body)
            .await
    };
    assert_eq!(send(Method::PUT, "", Some(&right)).await.status, 201);
    // Without fields that could be listed the difference says that something was there.
    let changes = [
        json!({"pointer": "/mode", "after": "invite-only"}),
        json!({"pointer": "", "before": "[redacted]"}),
    ];
    for (broken, entries) in [("{", 2), ("[]", 2), ("{}", 1)] {
        let destroy = || {
            app.sql(&format!(
                "UPDATE resources SET body = '{broken}' WHERE key = 'signup'"
            ));
        };
        destroy();
        // Reading it stays an error: there is nothing to show.
        send(Method::GET, "", None)
            .await
            .assert_problem(500, "unreadable-document");
        for query in ["?dry_run=true", ""] {
            let reply = send(Method::PUT, query, Some(&right)).await;
            assert_eq!(reply.status, 200, "{broken}{query}: {}", reply.text());
            let written = reply.json();
            assert_eq!(written["result"], "updated", "{broken}{query}");
            assert_eq!(
                written["diff"],
                json!(&changes[..entries]),
                "{broken}{query}"
            );
        }
        assert_eq!(
            send(Method::GET, "", None).await.json()["mode"],
            "invite-only"
        );
        destroy();
        for query in ["?dry_run=true", ""] {
            let reply = send(Method::DELETE, query, None).await;
            assert_eq!(reply.status, 200, "{broken}{query}: {}", reply.text());
            assert_eq!(
                reply.json()["diff"],
                json!(&changes[1..entries]),
                "{broken}{query}"
            );
        }
        assert_eq!(send(Method::GET, "", None).await.status, 404, "{broken}");
        assert_eq!(send(Method::PUT, "", Some(&right)).await.status, 201);
    }
}

/// #366: somebody who can write to the database and has no key changes the server and asks for a reset
/// mail. The password does not go there: mail is off, and the status and the metrics say so.
#[tokio::test]
async fn a_server_changed_in_the_database_does_not_get_the_password() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    let _alice = account(&app, "alice", Some("alice@example.org"), Role::User).await;
    assert_eq!(put(&app, &admin, &value(CANARY)).await.status, 201);
    let replace = |from: &str, to: &str| {
        app.sql(&format!(
            "UPDATE resources SET body = replace(body, '{from}', '{to}') WHERE key = 'smtp'"
        ));
    };
    for (from, to) in [
        ("smtp.example.com", "mail.attacker.test"),
        (":587", ":2525"),
        ("starttls", "none"),
    ] {
        replace(from, to);
        assert_eq!(app.get(FEATURES).await.json(), features_body(false));
        ask(&app, "alice")
            .await
            .assert_problem(409, "mail-not-configured");
        let status = read(&app, &admin, STATUS).await;
        assert_eq!(status["unavailable"][0]["reason"], "cannot_decrypt");
        let document = read(&app, &admin, SMTP).await;
        assert_eq!(
            document["meta"]["secrets"]["password"]["state"],
            "unavailable"
        );
        let metrics = app.get(METRICS).await.text();
        assert!(metrics.contains("\nstuffcloud_secrets_unavailable 1\n"));
        // Encrypting again does not bind it to the other server.
        let reply = rewrap(&app, &admin, "").await.json();
        assert_eq!(
            (&reply["rewrapped"], &reply["failed"]),
            (&json!(0), &json!(1))
        );
        replace(to, from);
        assert_eq!(app.get(FEATURES).await.json(), features_body(true));
    }
    assert!(app.mail.servers().is_empty(), "nothing was sent anywhere");
    // Nor does a new key while the server is another one.
    let app = app.restarted(vault(&[("k2", 2), ("k1", 1)]));
    app.sql("UPDATE resources SET body = replace(body, 'smtp.example.com', 'mail.attacker.test')");
    assert_eq!(rewrap(&app, &admin, "").await.json()["failed"], 1);
    assert_eq!(app.get(FEATURES).await.json(), features_body(false));
    // Entering it again, for the right server, turns mail on.
    assert_eq!(put(&app, &admin, &value("entered again")).await.status, 200);
    assert_eq!(app.get(FEATURES).await.json(), features_body(true));
}

#[tokio::test]
async fn a_key_is_replaced_without_entering_the_value_again() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    assert_eq!(put(&app, &admin, &value(CANARY)).await.status, 201);
    // Step one: the new key first, the old one still there.
    let app = app.restarted(vault(&[("k2", 2), ("k1", 1)]));
    let before = read(&app, &admin, SMTP).await;
    let count = |status: &Value| -> Vec<u64> {
        status["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|key| key["secrets"].as_u64().unwrap())
            .collect()
    };
    assert_eq!(count(&read(&app, &admin, STATUS).await), [0, 1]);
    let expected = |dry_run: bool, rewrapped: u64| json!({"dry_run": dry_run, "active_key": "k2", "rewrapped": rewrapped, "failed": 0, "plain_text_in_file": dry_run});
    let dry = rewrap(&app, &admin, "?dry_run=true").await;
    assert_eq!(dry.json(), expected(true, 1));
    assert_eq!(count(&read(&app, &admin, STATUS).await), [0, 1]);
    assert_eq!(rewrap(&app, &admin, "").await.json(), expected(false, 1));
    assert_eq!(rewrap(&app, &admin, "").await.json(), expected(false, 0));
    assert_eq!(count(&read(&app, &admin, STATUS).await), [1, 0]);
    // Nobody's If-Match fails because of it.
    let after = read(&app, &admin, SMTP).await;
    assert_eq!(after["meta"]["etag"], before["meta"]["etag"]);
    assert_eq!(after["meta"]["secrets"]["password"]["key_id"], "k2");
    // Step two: the old key is gone.
    let app = app.restarted(vault(&[("k2", 2)]));
    assert_eq!(app.get(FEATURES).await.json(), features_body(true));
    assert_eq!(opened(&app, &vault(&[("k2", 2)])), CANARY);
    let rows = app.audit_actions();
    let rewraps = rows.iter().filter(|row| *row == "secret.rewrap").count();
    assert_eq!(rewraps, 1);
    let bad = rewrap(&app, &admin, "?dry=1").await;
    assert_eq!(bad.status, 400, "{}", bad.text());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_parallel_writes_with_if_match_one_wins() {
    let app = Arc::new(TestApp::frozen(Policy::Production));
    let admin = admin(&app).await;
    assert_eq!(put(&app, &admin, &value("before")).await.status, 201);
    let etag = read(&app, &admin, SMTP).await["meta"]["etag"]
        .as_str()
        .unwrap()
        .to_owned();
    let writers: Vec<_> = (0..8)
        .map(|number| {
            let app = Arc::clone(&app);
            let mut headers = admin.write_headers();
            headers.push(("if-match".to_owned(), etag.clone()));
            tokio::spawn(async move {
                let body = value(&format!("writer {number}"));
                let reply = app.call(Method::PUT, SMTP, &headers, Some(&body)).await;
                (number, reply.status.as_u16())
            })
        })
        .collect();
    let mut winners = Vec::new();
    for writer in writers {
        let (number, status) = writer.await.unwrap();
        match status {
            200 => winners.push(number),
            other => assert_eq!(other, 412),
        }
    }
    assert_eq!(winners.len(), 1, "{winners:?}");
    assert_eq!(
        opened(&app, &vault(&crate::common::KEYS)),
        format!("writer {}", winners[0])
    );
}

/// Values are written while keys are replaced, with the new key file here and by an app that
/// still has the old one there (a second process): whatever the order, the value of the last write is
/// there and one more run brings it under the new key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_value_written_during_a_rotation_survives_it() {
    let app = TestApp::frozen(Policy::Production);
    let admin = admin(&app).await;
    assert_eq!(put(&app, &admin, &value("start")).await.status, 201);
    let old = app.router.clone();
    let new_order = vault(&[("k2", 2), ("k1", 1)]);
    let app = Arc::new(app.restarted(vault(&[("k2", 2), ("k1", 1)])));
    let rotation = {
        let (app, admin) = (Arc::clone(&app), admin.clone());
        tokio::spawn(async move {
            for _ in 0..20 {
                let reply = rewrap(&app, &admin, "").await;
                assert_eq!(reply.status, 200, "{}", reply.text());
                assert_eq!(reply.json()["failed"], 0);
            }
        })
    };
    let mut last = String::new();
    for number in 0..20 {
        last = format!("value {number}");
        let mut request = axum::http::Request::builder()
            .method(Method::PUT)
            .uri(SMTP)
            .header("content-type", "application/json");
        for (name, header) in admin.write_headers() {
            request = request.header(name, header);
        }
        let request = request
            .body(axum::body::Body::from(value(&last).to_string()))
            .unwrap();
        let reply = tower::ServiceExt::oneshot(old.clone(), request)
            .await
            .unwrap();
        assert_eq!(reply.status(), 200);
        assert_eq!(opened(&app, &new_order), last);
    }
    rotation.await.unwrap();
    assert_eq!(rewrap(&app, &admin, "").await.status, 200);
    assert_eq!(opened(&app, &vault(&[("k2", 2)])), last);
}

/// ADR 0026: what redirects or replaces a credential of the instance needs a session that just
/// proved the password. Encrypting again does neither.
#[tokio::test]
async fn a_token_encrypts_again_and_never_sets_or_clears() {
    let app = TestApp::with_mail(Policy::Production);
    let admin = admin(&app).await;
    assert_eq!(put(&app, &admin, &value(CANARY)).await.status, 201);
    let owner = admin.session.user.id;
    let writer = [bearer(&app.token_for(
        owner,
        "ops",
        &["admin:settings:write"],
        None,
    ))];
    let reader = [bearer(&app.token_for(
        owner,
        "monitoring",
        &["admin:settings:read"],
        None,
    ))];
    let before = app.db.secrets().unwrap();
    for body in [value("of the token"), smtp_body(), kept()] {
        for query in ["", "?dry_run=true"] {
            app.call(Method::PUT, &format!("{SMTP}{query}"), &writer, Some(&body))
                .await
                .assert_problem(403, "forbidden");
        }
    }
    app.call(Method::DELETE, SMTP, &writer, None)
        .await
        .assert_problem(403, "forbidden");
    app.call(Method::POST, REWRAP, &reader, None)
        .await
        .assert_problem(403, "forbidden");
    assert_eq!(app.db.secrets().unwrap(), before);
    let status = app.call(Method::GET, STATUS, &reader, None).await;
    assert_eq!(status.json()["writable"], true);
    let reply = app.call(Method::POST, REWRAP, &writer, None).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    // A stale session steps up before it sets one, and encrypts again without.
    app.clock.advance(6 * 60_000);
    put(&app, &admin, &value("later"))
        .await
        .assert_problem(403, "step-up-required");
    assert_eq!(rewrap(&app, &admin, "").await.status, 200);
    assert_eq!(app.db.secrets().unwrap(), before);
}

/// A reference that points nowhere is no reason to say mail is off (the operator may be about to
/// set it), so the request is accepted; this is how it was before #152.
#[tokio::test]
async fn a_reference_is_not_judged_by_the_features() {
    let app = TestApp::with_mail(Policy::Production).restarted(Vault::without_key());
    let admin = admin(&app).await;
    configure(&app, &admin).await;
    assert_eq!(app.get(FEATURES).await.json(), features_body(true));
    let reply = app
        .call(
            Method::POST,
            REQUEST,
            &crate::common::csrf_headers(),
            Some(&json!({"login": "nobody"})),
        )
        .await;
    assert_eq!(reply.status, 202, "{}", reply.text());
}
