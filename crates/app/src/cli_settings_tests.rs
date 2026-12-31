//! Tests of the `settings` commands and their parity with the `OpenAPI` document.

use std::collections::BTreeSet;
use std::io;

use serde_json::{Value, json};
use stuffcloud_db::Database;

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, opened_command, run};
use crate::config::MapEnvironment;
use crate::secrets::KEY_FILE_VARIABLE;
use crate::secrets::tests::key_file;

const CANARY: &str = "canary-value-of-a-settings-test";

fn call_with(args: &[&str], env: &MapEnvironment, input: &mut dyn Read) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = opened_command(
        env,
        |open| work(open, &Vault::from_env(env), &args, input),
        &mut out,
        &mut err,
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap().trim_end().to_owned(),
    )
}

fn call(args: &[&str], env: &MapEnvironment, input: &str) -> (u8, String, String) {
    call_with(args, env, &mut input.as_bytes())
}

fn ok(args: &[&str], env: &MapEnvironment, input: &Value) -> Value {
    let (code, out, err) = call(args, env, &input.to_string());
    assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
    serde_json::from_str(&out).unwrap()
}

fn failure(args: &[&str], env: &MapEnvironment, input: &str) -> String {
    let (code, out, err) = call(args, env, input);
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""), "{args:?}");
    err
}

/// An instance after its first start.
fn instance() -> (tempfile::TempDir, MapEnvironment, Database) {
    let (dir, env, db) = migrated();
    let _ = db.bootstrap(&[], None, 1000).unwrap();
    (dir, env, db)
}

fn migrated() -> (tempfile::TempDir, MapEnvironment, Database) {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&dir.path().join("stuffcloud.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, env, db)
}

#[test]
fn the_operator_switches_tools_off_and_on() {
    let (_dir, env, db) = instance();
    assert_eq!(
        failure(&["get", "tools"], &env, ""),
        "Not found (404): settings \"tools\" does not exist"
    );
    let off = json!({"disabled": ["jwt"]});
    let planned = ok(&["put", "tools", "--dry-run"], &env, &off);
    assert_eq!(planned["result"], "created");
    assert_eq!(planned["dry_run"], true);
    assert!(db.get("settings", "tools").unwrap().is_none());

    let created = ok(&["put", "tools"], &env, &off);
    assert_eq!(created["result"], "created");
    assert_eq!(created["dry_run"], false);
    assert_eq!(
        created["diff"],
        json!([{"pointer": "/disabled", "after": ["jwt"]}])
    );
    let read = ok(&["get", "tools"], &env, &Value::Null);
    assert_eq!(read, created["resource"]);
    assert_eq!(read["disabled"], json!(["jwt"]));
    assert_eq!(ok(&["put", "tools"], &env, &read)["result"], "unchanged");

    let planned = ok(&["delete", "tools", "--dry-run"], &env, &Value::Null);
    assert_eq!(planned["result"], "deleted");
    assert_eq!(planned["dry_run"], true);
    assert!(db.get("settings", "tools").unwrap().is_some());
    let deleted = ok(&["delete", "tools"], &env, &Value::Null);
    assert_eq!(deleted["dry_run"], false);
    assert!(db.get("settings", "tools").unwrap().is_none());
    assert_eq!(
        failure(&["delete", "tools"], &env, ""),
        "Not found (404): settings \"tools\" does not exist"
    );
    let log = db.audit_log().unwrap();
    let rows: Vec<(&str, &str, Option<&str>)> = log
        .iter()
        .filter(|row| row.kind == "settings")
        .map(|row| (row.action.as_str(), row.key.as_str(), row.actor.as_deref()))
        .collect();
    assert_eq!(
        rows,
        [("created", "tools", None), ("deleted", "tools", None)]
    );
}

/// ADR 0077: the host has no account of its own, so it asks for a second factor that nobody has yet, and takes it back.
#[test]
fn the_operator_asks_for_a_second_factor_and_takes_it_back() {
    let (_dir, env, db) = instance();
    let login = stuffcloud_core::account::Login::parse("root").unwrap();
    let _root = db
        .register(
            &stuffcloud_db::NewAccount {
                login: &login,
                email: None,
                role: stuffcloud_core::session::Role::Admin,
                password_hash: "not a hash",
            },
            None,
            1000,
        )
        .unwrap();
    let everybody = json!({"required_for": "everybody", "deadline_days": 14});
    for args in [
        &["put", "second-factor", "--dry-run"][..],
        &["put", "second-factor"],
    ] {
        let written = ok(args, &env, &everybody);
        assert_eq!(written["result"], "created");
        assert_eq!(
            written["factor_demand"],
            json!({"to_set_up": 1, "without_password": 0, "locked": 0})
        );
    }
    let read = ok(&["get", "second-factor"], &env, &Value::Null);
    assert_eq!(read["required_for"], "everybody");
    assert_eq!(read["deadline_days"], 14);
    let gone = ok(&["delete", "second-factor"], &env, &Value::Null);
    assert_eq!(gone["result"], "deleted");
    assert!(gone.get("factor_demand").is_none());
}

#[test]
fn the_operator_marks_a_group_as_managed_as_code() {
    let (_dir, env, _db) = instance();
    let none = json!({"disabled": []});
    let marked = ok(&["put", "tools", "--managed", "true"], &env, &none);
    assert_eq!(marked["resource"]["meta"]["managed"], true);
    let kept = ok(&["put", "tools"], &env, &json!({"disabled": ["jwt"]}));
    assert_eq!(kept["resource"]["meta"]["managed"], true);
    let cleared = ok(&["put", "tools", "--managed", "false"], &env, &none);
    assert!(cleared["resource"]["meta"].get("managed").is_none());
}

#[test]
fn a_wrong_document_is_refused_like_in_the_api() {
    let (_dir, env, db) = instance();
    assert_eq!(
        failure(&["put", "tools"], &env, r#"{"disabled":["nope"]}"#)
            .lines()
            .skip(1)
            .collect::<Vec<_>>(),
        ["  /disabled/0: \"nope\" is not the id of a tool"]
    );
    assert!(failure(&["put", "tools"], &env, "").contains("(400): the body is not valid JSON"));
    assert!(db.get("settings", "tools").unwrap().is_none());
}

#[test]
fn a_document_has_the_size_limit_of_the_api() {
    let (_dir, env, db) = instance();
    let padded = |size: usize| {
        let document = r#"{"disabled":[]}"#;
        format!("{document}{}", " ".repeat(size - document.len()))
    };
    assert_eq!(
        failure(&["put", "tools"], &env, &padded(DEFAULT_MAX_BODY_BYTES + 1)),
        "the document is larger than 1048576 bytes"
    );
    assert!(db.get("settings", "tools").unwrap().is_none());
    let (code, _out, err) = call(&["put", "tools"], &env, &padded(DEFAULT_MAX_BODY_BYTES));
    assert_eq!(code, EXIT_OK, "{err}");
}

struct Broken;

impl Read for Broken {
    fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("the pipe is gone"))
    }
}

#[test]
fn an_input_that_cannot_be_read_is_named() {
    let (code, out, err) = call_with(&["put", "tools"], &MapEnvironment::default(), &mut Broken);
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
    assert_eq!(err, "cannot read the document from stdin: the pipe is gone");
}

/// The group with a secret: a value is stored encrypted, kept, and never printed.
#[test]
fn the_mail_settings_keep_their_password_to_themselves() {
    let (dir, env, db) = instance();
    let document = |password: Value| {
        json!({
            "host": "smtp.example.com", "port": 587, "security": "starttls",
            "username": "mailer", "password": password,
            "from": "noreply@example.com", "from_name": "stuffcloud",
        })
    };
    let value = document(json!({"value": CANARY}));
    let refused = failure(&["put", "smtp"], &env, &value.to_string());
    assert!(refused.contains("(409)"), "the vault has no key");
    assert!(db.get("settings", "smtp").unwrap().is_none());

    let env = env
        .with(KEY_FILE_VARIABLE, "/keys")
        .with_file("/keys", &key_file(&[("k1", 1)]));
    let (code, out, err) = call(&["put", "smtp"], &env, &value.to_string());
    assert_eq!(code, EXIT_OK);
    assert!(!out.contains(CANARY) && !err.contains(CANARY), "printed");
    let written: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        written["secrets"],
        json!([{"pointer": "/password", "change": "set"}])
    );
    let read = ok(&["get", "smtp"], &env, &Value::Null);
    assert!(
        read["password"] == json!({"stored": true}),
        "only that it is stored"
    );
    assert!(
        read["meta"]["secrets"]["password"]["state"] == "available",
        "it can be used"
    );
    let mut moved = document(json!({"stored": true}));
    moved["host"] = json!("other.example.com");
    assert!(
        failure(&["put", "smtp"], &env, &moved.to_string()).contains("send the password again"),
        "a stored password stays with its server"
    );
    assert_eq!(
        ok(&["delete", "smtp"], &env, &Value::Null)["secrets"],
        json!([{"pointer": "/password", "change": "cleared"}])
    );
    drop(db);
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        let found = bytes
            .windows(CANARY.len())
            .any(|window| window == CANARY.as_bytes());
        assert!(!found, "the password is in a file");
    }
}

#[test]
fn an_instance_before_its_first_start_is_not_written() {
    let (_dir, env, db) = migrated();
    for (args, input) in [
        (&["put", "tools"][..], r#"{"disabled":[]}"#),
        (&["delete", "tools"], ""),
    ] {
        assert!(failure(args, &env, input).starts_with("nothing was written"));
    }
    assert!(db.awaits_bootstrap().unwrap());
}

/// #457: the operator sees what a broken document holds, and replaces it. A group that may hold a secret does
/// not show it.
#[test]
fn a_document_that_cannot_be_read_is_shown_and_replaced() {
    let (_dir, env, db) = instance();
    let break_it = |group: &str| {
        let _written = db
            .put(
                "settings",
                group,
                "{\"names\":[\"intranet\"],\"more\":\"\u{1b}[2J\"}",
                &Preconditions::default(),
                &operator_context(false),
            )
            .unwrap();
    };
    for group in ["reserved-names", "smtp"] {
        break_it(group);
    }
    let what = "Unreadable document (500): the stored document cannot be read: PUT replaces it, DELETE removes it, and a PUT with dry_run=true shows what of it is lost";
    assert_eq!(
        failure(&["get", "reserved-names"], &env, ""),
        format!("{what}\n  stored: {{\"names\":[\"intranet\"],\"more\":\"\u{fffd}[2J\"}}")
    );
    assert_eq!(failure(&["get", "smtp"], &env, ""), what);
    let names = json!({"names": ["intranet"]});
    let put = ok(&["put", "reserved-names"], &env, &names);
    assert_eq!(put["result"], "updated");
    let read = ok(&["get", "reserved-names"], &env, &Value::Null);
    assert_eq!(read["names"], names["names"]);
}

#[test]
fn an_unknown_group_is_named() {
    for args in [&["get", "tool"][..], &["put", "tool"], &["delete", "tool"]] {
        assert_eq!(
            failure(args, &MapEnvironment::default(), ""),
            "\"tool\" is not a settings group (anonymous-sites, appearance, archives, blocklist, legal, lifetimes, oidc, provider-only, quotas, reserved-names, second-factor, signup, smtp, texts, tokens, tools)"
        );
    }
}

#[test]
fn what_is_no_command_prints_the_usage() {
    for args in [
        &[][..],
        &["get"],
        &["list"],
        &["list", "tools"],
        &["get", "tools", "x"],
        &["get", "tools", "--dry-run"],
        &["put", "tools", "--force"],
        &["put", "tools", "document"],
        &["put", "tools", "--managed", "yes"],
        &["put", "tools", "--managed"],
        &["get", "tools", "--managed", "true"],
        &["delete", "tools", "--managed", "false"],
    ] {
        let (code, out, err) = call(args, &MapEnvironment::default(), "{}");
        assert_eq!((code, out.as_str()), (EXIT_USAGE, ""), "{args:?}");
        assert!(err.starts_with("usage: "), "{args:?}");
    }
}

/// Every settings group of the API has the three commands and can be in the bootstrap file.
#[test]
fn every_settings_operation_has_a_host_command() {
    let document = serde_json::to_value(crate::openapi::document()).unwrap();
    let mut documented = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        if let Some(group) = path.strip_prefix("/api/v1/settings/") {
            let methods: BTreeSet<&str> = item
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(methods, BTreeSet::from(["get", "put", "delete"]), "{group}");
            let _new = documented.insert(group);
        }
    }
    let known: BTreeSet<&str> = GROUPS.iter().map(|group| group.name).collect();
    assert_eq!(documented, known);
    for group in known {
        let file = json!({"version": 1, "settings": {group: 1}}).to_string();
        let Err(crate::bootstrap::BootstrapError::Invalid(errors)) =
            crate::bootstrap::parse_file(file.as_bytes())
        else {
            panic!("{group}: a number is no document");
        };
        assert!(
            !errors[0].detail.contains("unknown settings group"),
            "{group}"
        );
    }
    let args = |words: &[&str]| -> Vec<String> { words.iter().map(|w| (*w).to_owned()).collect() };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let env = MapEnvironment::default();
    let _code = run(&args(&["help"]), &env, &mut out, &mut err);
    let usage = String::from_utf8(out).unwrap();
    for command in [
        "get <group>",
        "put <group> [--managed <true|false>] [--dry-run]",
        "delete <group> [--dry-run]",
    ] {
        assert!(
            usage.contains(&format!("| settings {command}")),
            "{command}"
        );
    }
    // The binary has the command.
    let (_dir, env, _db) = instance();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        &args(&["settings", "get", "tools"]),
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, EXIT_FAILURE);
    assert!(String::from_utf8(err).unwrap().contains("(404)"));
}
