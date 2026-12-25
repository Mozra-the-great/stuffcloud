//! Tests of the `limits` commands and their parity with the `OpenAPI` document.

use serde_json::{Value, json};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_db::Database;

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, opened_command, run};
use crate::config::MapEnvironment;

fn call(args: &[&str], env: &MapEnvironment, input: &str) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = opened_command(
        env,
        |open| work(open, &args, &mut input.as_bytes()),
        &mut out,
        &mut err,
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap().trim_end().to_owned(),
    )
}

fn ok(args: &[&str], env: &MapEnvironment, input: &Value) -> Value {
    let (code, out, err) = call(args, env, &input.to_string());
    assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
    serde_json::from_str(&out).unwrap()
}

fn instance() -> (tempfile::TempDir, MapEnvironment, Database) {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://stuff.example.org")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&dir.path().join("stuffcloud.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    let _ = db.bootstrap(&[], None, 1000).unwrap();
    for (login, kind) in [("alice", UserKind::Person), ("deploy", UserKind::Service)] {
        let _ = db.create_user(login, kind, Role::User, None, 1).unwrap();
    }
    (dir, env, db)
}

/// The document with this many sites and nothing else of its own.
fn sites(sites: &Value) -> Value {
    json!({"sites": sites, "storage_megabytes": null, "site_megabytes": null, "site_files": null, "site_folders": null})
}

#[test]
fn the_operator_sets_the_limits_of_an_account() {
    let (_dir, env, db) = instance();
    let none = Value::Null;
    for login in ["alice", "deploy"] {
        let before = ok(&["get", login], &env, &none);
        assert_eq!(before["sites"], none);
        assert_eq!(before["meta"]["in_effect"]["sites"], 100);
        assert_eq!(
            before["meta"]["used"],
            json!({"sites": 0, "storage_bytes": 0})
        );
        let five = sites(&json!(5));
        let dry = ok(&["put", login, "--dry-run"], &env, &five);
        assert_eq!(
            (&dry["result"], &dry["dry_run"]),
            (&json!("updated"), &json!(true))
        );
        assert_eq!(ok(&["get", login], &env, &none), before);
        let done = ok(&["put", login], &env, &five);
        assert_eq!(done["dry_run"], false);
        assert_eq!(done["resource"]["meta"]["in_effect"]["sites"], 5);
        // What was read can be written back.
        let read = ok(&["get", login], &env, &none);
        assert_eq!(read, done["resource"]);
        assert_eq!(ok(&["put", login], &env, &read)["result"], "unchanged");
        let back = ok(&["put", login], &env, &sites(&none));
        assert_eq!(back["resource"], before);
    }
    let log = db.audit_log().unwrap();
    let changes = log
        .iter()
        .filter(|row| row.action == "user.site_limit_changed");
    assert_eq!(changes.count(), 4);
}

#[test]
fn what_is_not_possible_is_said() {
    let (_dir, env, _db) = instance();
    for (args, input, expected) in [
        (
            ["get", "nobody"],
            json!({}),
            "Not found (404): no account has the login name \"nobody\"",
        ),
        (
            ["get", "No Login"],
            json!({}),
            "Not found (404): no account has the login name \"No Login\"",
        ),
        (
            ["put", "No Login"],
            sites(&json!(1)),
            "Not found (404): no account has the login name \"No Login\"",
        ),
        (
            ["put", "nobody"],
            sites(&json!(1)),
            "Not found (404): no account has the login name \"nobody\"",
        ),
        (
            ["put", "alice"],
            sites(&json!(100_001)),
            "Validation failed (422): 1 invalid field\n  /sites: 100001 sites: an account may have 0 to 100000",
        ),
    ] {
        let (code, out, err) = call(&args, &env, &input.to_string());
        assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""), "{args:?}");
        assert_eq!(err, expected, "{args:?}");
    }
    let wrong: [&[&str]; 7] = [
        &[],
        &["get"],
        &["get", "alice", "--dry-run"],
        &["get", "alice", "bob"],
        &["put"],
        &["delete", "alice"],
        &["put", "alice", "--sites", "5"],
    ];
    for args in wrong {
        assert_eq!(call(args, &env, "{}").0, EXIT_USAGE, "{args:?}");
    }
}

/// SPEC 10.1: what the API can do with the limits of an account, the command line can too.
#[test]
fn the_commands_cover_the_routes() {
    let (_dir, env, _db) = instance();
    let args = ["limits", "get", "alice"].map(str::to_owned);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&args, &env, &mut out, &mut err), EXIT_OK);
    let mut help = Vec::new();
    let _ = run(&["help".to_owned()], &env, &mut help, &mut err);
    let help = String::from_utf8(help).unwrap();
    assert!(help.contains("| limits get <login> | limits put <login> [--dry-run] < <document> |"));
    let api = serde_json::to_value(crate::openapi::document()).unwrap();
    let methods: Vec<&String> = api["paths"]["/api/v1/admin/users/{login}/limits"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(methods, ["get", "put"]);
}
