//! Tests of the `invitation` commands and their parity with the OpenAPI document.

use std::collections::BTreeSet;

use serde_json::Value;
use stuffcloud_core::session::HOUR_MS;
use stuffcloud_core::token::Token;
use stuffcloud_db::Database;

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, run};
use crate::config::{MapEnvironment, from_env};

fn call(args: &[&str], env: &MapEnvironment) -> (u8, String, String) {
    let args: Vec<String> = std::iter::once("invitation")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args, env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap().trim_end().to_owned(),
        String::from_utf8(err).unwrap().trim_end().to_owned(),
    )
}

/// An instance; `started`: its first start has succeeded.
fn instance(started: bool) -> (tempfile::TempDir, MapEnvironment, Database) {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&from_env(&env).unwrap().database_path()).unwrap();
    let _ = db.migrate().unwrap();
    if started {
        let _ = db.bootstrap(&[], None, 1).unwrap();
    }
    (dir, env, db)
}

fn ok(args: &[&str], env: &MapEnvironment) -> Value {
    let (code, out, err) = call(args, env);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
    serde_json::from_str(&out).unwrap()
}

fn failed(args: &[&str], env: &MapEnvironment) -> String {
    let (code, out, err) = call(args, env);
    assert_eq!(code, EXIT_FAILURE, "{args:?}");
    assert!(out.is_empty(), "{args:?} answered");
    err
}

#[test]
fn the_operator_makes_lists_and_revokes_invitations() {
    let (_dir, env, db) = instance(true);
    assert_eq!(ok(&["list"], &env)["invitations"], serde_json::json!([]));
    let first = ok(&["create"], &env);
    let second = ok(
        &["create", "--hours", "2", "--email", "bob@example.com"],
        &env,
    );
    let token = Token::parse(second["token"].as_str().unwrap().as_bytes()).unwrap();
    let link = format!(
        "https://app.example.com/register#invitation={}",
        token.to_hex()
    );
    assert!(
        second["link"] == link.as_str(),
        "the link carries the token"
    );
    assert_eq!(second["email"], "bob@example.com");
    for absent in ["created_by", "actor"] {
        assert!(second.get(absent).is_none(), "{absent}");
    }
    let stored = db.pending_invitations(SystemClock.now_millis()).unwrap();
    let hours: Vec<i64> = stored
        .iter()
        .map(|one| (one.expires_at - one.created_at) / HOUR_MS)
        .collect();
    assert_eq!(hours, [168, 2]);
    // The list never shows the token.
    let listed = ok(&["list"], &env);
    let ids: Vec<&Value> = listed["invitations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| {
            assert!(one.get("token").is_none() && one.get("link").is_none());
            &one["id"]
        })
        .collect();
    assert_eq!(ids, [&first["id"], &second["id"]]);
    let id = first["id"].to_string();
    let (code, out, err) = call(&["revoke", &id], &env);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    assert_eq!(out, format!("invitation {id} is revoked"));
    assert_eq!(
        failed(&["revoke", &id], &env),
        format!("Not found (404): invitation \"{id}\" does not exist")
    );
    assert_eq!(
        ok(&["list"], &env)["invitations"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn wrong_values_are_refused_like_in_the_api() {
    let (_dir, env, db) = instance(true);
    for (args, message) in [
        (
            ["create", "--hours", "0"],
            "Validation failed (422): 1 invalid field",
        ),
        (
            ["create", "--hours", "721"],
            "Validation failed (422): 1 invalid field",
        ),
        (
            ["create", "--email", "bob"],
            "Validation failed (422): 1 invalid field",
        ),
        (
            ["create", "--hours", "soon"],
            "\"soon\" is not a number of hours",
        ),
    ] {
        let error = failed(&args, &env);
        assert!(error.starts_with(message), "{args:?}: {error}");
    }
    assert_eq!(
        failed(&["revoke", "x"], &env),
        "Not found (404): invitation \"x\" does not exist"
    );
    assert_eq!(db.pending_invitations(0).unwrap().len(), 0);
}

#[test]
fn nothing_is_made_before_the_first_start() {
    let (_dir, env, db) = instance(false);
    assert!(failed(&["create"], &env).starts_with("nothing was written: "));
    assert!(failed(&["revoke", "1"], &env).starts_with("nothing was written: "));
    assert_eq!(db.pending_invitations(0).unwrap().len(), 0);
}

#[test]
fn other_arguments_print_the_usage() {
    let (_dir, env, db) = instance(true);
    for args in [
        &[][..],
        &["list", "all"],
        &["list", "--email", "bob@example.com"],
        &["list", "--dry-run"],
        &["create", "bob"],
        &["create", "--dry-run"],
        &["create", "--hours"],
        &["create", "--hours", "1", "--hours", "2"],
        &["create", "--expires", "1"],
        &["revoke"],
        &["revoke", "1", "--dry-run"],
        &["revoke", "1", "--hours", "1"],
        &["delete", "1"],
    ] {
        let (code, out, err) = call(args, &env);
        assert_eq!(code, EXIT_USAGE, "{args:?}: {err}");
        assert!(out.is_empty(), "{args:?} answered");
        assert!(err.starts_with("usage: "), "{args:?}");
    }
    assert_eq!(db.pending_invitations(0).unwrap().len(), 0);
}

/// Every operation on invitations, and the host command that does it.
const PARITY: [(&str, &str); 3] = [
    ("listInvitations", "invitation list"),
    (
        "createInvitation",
        "invitation create [--email <address>] [--hours <n>]",
    ),
    ("revokeInvitation", "invitation revoke <id>"),
];

#[test]
fn every_operation_on_invitations_has_a_host_command() {
    let document = serde_json::to_value(crate::openapi::document()).unwrap();
    let mut documented = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        if path.starts_with("/api/v1/admin/invitations") {
            for operation in item.as_object().unwrap().values() {
                let _new = documented.insert(operation["operationId"].as_str().unwrap().to_owned());
            }
        }
    }
    let covered: BTreeSet<String> = PARITY.iter().map(|(id, _)| (*id).to_owned()).collect();
    assert_eq!(documented, covered);
    let mut out = Vec::new();
    let code = run(
        &["help".to_owned()],
        &MapEnvironment::default(),
        &mut out,
        &mut Vec::new(),
    );
    assert_eq!(code, EXIT_OK);
    let usage = String::from_utf8(out).unwrap();
    let commands: Vec<&str> = usage
        .split(['[', '|'])
        .map(str::trim)
        .filter(|part| part.starts_with("invitation "))
        .collect();
    assert_eq!(commands.len(), PARITY.len());
    for (id, command) in PARITY {
        assert!(usage.contains(command), "{id}: {command}");
    }
}
