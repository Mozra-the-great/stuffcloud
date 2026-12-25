//! Tests of the `usage` commands and their parity with the `OpenAPI` document.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_db::Database;

use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, run};
use crate::config::MapEnvironment;

fn call(args: &[&str], env: &MapEnvironment) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&args, env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap().trim_end().to_owned(),
    )
}

fn ok(args: &[&str], env: &MapEnvironment) -> Value {
    let (code, out, err) = call(args, env);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
    serde_json::from_str(&out).unwrap()
}

fn instance() -> (tempfile::TempDir, MapEnvironment) {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://stuff.example.org")
        .with("STUFFCLOUD_DATA_DIR", data.to_str().unwrap());
    let db = Database::open(&data.join("stuffcloud.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    let _ = db.bootstrap(&[], None, 1000).unwrap();
    for (login, kind) in [("alice", UserKind::Person), ("deploy", UserKind::Service)] {
        let _ = db.create_user(login, kind, Role::User, None, 1).unwrap();
    }
    (dir, env)
}

#[test]
fn the_operator_sees_what_the_accounts_use() {
    let (_dir, env) = instance();
    let limits = |login| ok(&["limits", "get", login], &env);
    assert_eq!(
        ok(&["usage", "list"], &env),
        json!({"accounts": [limits("alice"), limits("deploy")]})
    );
    let first = ok(&["usage", "list", "--limit", "1"], &env);
    assert_eq!(
        first,
        json!({"accounts": [limits("alice")], "next": "0-alice"})
    );
    assert_eq!(
        ok(&["usage", "list", "--after", "0-alice"], &env),
        json!({"accounts": [limits("deploy")]})
    );
}

#[test]
fn the_operator_sees_the_room_on_the_disk() {
    let (dir, env) = instance();
    assert_eq!(
        ok(&["usage", "disk"], &env),
        json!({"hosting": false, "reserve_bytes": 1_000_000_000, "reserve_files": 61_035, "nearly_full": false})
    );
    // A disk that is not there says nothing, and that is not the same as a full one.
    let sites = dir.path().join("sites");
    let env = env
        .with("STUFFCLOUD_SITES_DIR", sites.to_str().unwrap())
        .with("STUFFCLOUD_SITES_RESERVE_MB", "0");
    assert_eq!(
        ok(&["usage", "disk"], &env),
        json!({"hosting": true, "reserve_bytes": 0, "reserve_files": 0, "nearly_full": false})
    );
    std::fs::create_dir(&sites).unwrap();
    let disk = ok(&["usage", "disk"], &env);
    assert_eq!(disk["hosting"], true);
    assert_eq!(disk["free_bytes"].is_u64(), cfg!(unix));
    // The app has the store, the command only looks.
    assert_eq!(std::fs::read_dir(&sites).unwrap().count(), 0);
}

#[test]
fn what_is_not_possible_is_said() {
    let (_dir, env) = instance();
    for (args, expected) in [
        (
            ["usage", "list", "--limit", "0"],
            "parameter \"limit\" must be a number from 1 to 200",
        ),
        (
            ["usage", "list", "--after", "alice"],
            "parameter \"after\" must be the value \"next\" of the page before",
        ),
    ] {
        assert_eq!(
            call(&args, &env),
            (EXIT_FAILURE, String::new(), expected.to_owned())
        );
    }
    let wrong: [&[&str]; 7] = [
        &["usage"],
        &["usage", "all"],
        &["usage", "list", "alice"],
        &["usage", "list", "--dry-run"],
        &["usage", "list", "--sort", "login"],
        &["usage", "disk", "now"],
        &["usage", "disk", "--dry-run"],
    ];
    for args in wrong {
        assert_eq!(call(args, &env).0, EXIT_USAGE, "{args:?}");
    }
    let (code, out, err) = call(&["usage", "disk"], &MapEnvironment::default());
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
    assert!(err.contains("STUFFCLOUD_APP_URL"), "{err}");
}

/// SPEC 10.5: every operation of the API on the usage has its command.
#[test]
fn every_operation_on_the_usage_has_a_command() {
    let document = serde_json::to_value(crate::openapi::document()).unwrap();
    let mut documented = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        if path.starts_with("/api/v1/admin/usage") {
            for operation in item.as_object().unwrap().values() {
                let _new = documented.insert(operation["operationId"].as_str().unwrap().to_owned());
            }
        }
    }
    let commands = [
        (
            "listAccountUsage",
            "usage list [--after <next>] [--limit <n>]",
        ),
        ("getDiskUsage", "usage disk"),
    ];
    let known: BTreeSet<String> = commands.iter().map(|(id, _)| (*id).to_owned()).collect();
    assert_eq!(documented, known);
    let (_code, usage, _err) = call(&["help"], &MapEnvironment::default());
    for (id, command) in commands {
        assert!(usage.contains(&format!("| {command} |")), "{id}");
    }
}
