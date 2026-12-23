//! Tests of `stuffcloud-app sign-in-changes` and its parity with the OpenAPI document.

use serde_json::{Value, json};
use stuffcloud_core::session::Role;
use stuffcloud_db::{Database, NewAccount, Registration};

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, run};
use crate::config::{MapEnvironment, from_env};
use crate::openapi;

fn call(args: &[&str], env: &MapEnvironment) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args, env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap().trim_end().to_owned(),
    )
}

#[test]
fn the_operator_reads_what_the_owner_sees() {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&from_env(&env).unwrap().database_path()).unwrap();
    let _ = db.migrate().unwrap();
    let login = Login::parse("alice").unwrap();
    let new = NewAccount {
        login: &login,
        email: None,
        role: Role::User,
        password_hash: "phc",
    };
    let Registration::Created(alice) = db.register(&new, None, 1).unwrap() else {
        panic!("not registered");
    };
    let list = || -> Value {
        let (code, out, err) = call(&["sign-in-changes", "alice"], &env);
        assert_eq!((code, err.as_str()), (EXIT_OK, ""));
        serde_json::from_str(&out).unwrap()
    };
    assert_eq!(list(), json!({"changes": []}));
    let _ended = db.set_password(alice.id, "other", None, 2000).unwrap();
    let _ended = db.set_password(alice.id, "third", None, 3000).unwrap();
    assert_eq!(
        list(),
        json!({"changes": [
            {"kind": "password_changed", "at": "1970-01-01T00:00:03Z"},
            {"kind": "password_changed", "at": "1970-01-01T00:00:02Z"},
        ]})
    );
    for (name, message) in [
        ("nobody", "no account is named \"nobody\""),
        ("a b", "\"a b\" is not a login name: "),
    ] {
        let (code, out, err) = call(&["sign-in-changes", name], &env);
        assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
        assert!(err.starts_with(message), "{err}");
    }
    for args in [
        &["sign-in-changes"][..],
        &["sign-in-changes", "alice", "bob"],
    ] {
        assert_eq!(call(args, &env).0, EXIT_USAGE, "{args:?}");
    }
}

#[test]
fn the_command_covers_the_operation_of_the_api() {
    let document = serde_json::to_value(openapi::document()).unwrap();
    let item = document["paths"]["/api/v1/account/sign-in-changes"]
        .as_object()
        .unwrap();
    assert_eq!(item.keys().collect::<Vec<_>>(), ["get"]);
    let (_, usage, _) = call(&["help"], &MapEnvironment::default());
    assert!(usage.contains("| sign-in-changes <login> |"));
}
