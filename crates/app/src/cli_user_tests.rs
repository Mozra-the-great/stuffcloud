//! Tests of the `user` commands and their parity with the OpenAPI document.

use std::collections::BTreeSet;

use serde_json::Value;
use stuffcloud_core::account::{Email, Login};
use stuffcloud_db::{Database, NewAccount, Registration, ResetIssue, TokenHash};

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, run};
use crate::config::{MapEnvironment, from_env};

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

fn migrated() -> (tempfile::TempDir, MapEnvironment, Database) {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&from_env(&env).unwrap().database_path()).unwrap();
    let _ = db.migrate().unwrap();
    (dir, env, db)
}

fn person(db: &Database, name: &str, role: Role) {
    let created = db
        .register(
            &NewAccount {
                login: &Login::parse(name).unwrap(),
                email: Some(&Email::parse(&format!("{name}@example.com")).unwrap()),
                role,
                password_hash: "stored-password",
            },
            None,
            1,
        )
        .unwrap();
    assert!(matches!(created, Registration::Created(_)));
}

/// An instance whose first start has succeeded, with the admin `root` and the user `alice`.
fn instance() -> (tempfile::TempDir, MapEnvironment, Database) {
    let (dir, env, db) = migrated();
    let _ = db.bootstrap(&[], None, 1).unwrap();
    person(&db, "root", Role::Admin);
    person(&db, "alice", Role::User);
    (dir, env, db)
}

fn ok(args: &[&str], env: &MapEnvironment) -> Value {
    let (code, out, err) = call(args, env);
    assert_eq!(code, EXIT_OK, "{args:?}: {err}");
    assert_eq!(err, "");
    serde_json::from_str(&out).unwrap()
}

fn failed(args: &[&str], env: &MapEnvironment) -> String {
    let (code, out, err) = call(args, env);
    assert_eq!(code, EXIT_FAILURE, "{args:?}: {out}");
    assert_eq!(out, "");
    err
}

fn logins(page: &Value) -> Vec<&str> {
    page["users"]
        .as_array()
        .unwrap()
        .iter()
        .map(|user| user["meta"]["login"].as_str().unwrap())
        .collect()
}

#[test]
fn the_operator_lists_and_reads_accounts() {
    let (_dir, env, _db) = instance();
    assert_eq!(logins(&ok(&["user", "list"], &env)), ["alice", "root"]);
    assert_eq!(
        logins(&ok(
            &[
                "user", "list", "--search", "EXAMPLE", "--role", "user", "--state", "active",
                "--limit", "1", "--after", "aaa",
            ],
            &env
        )),
        ["alice"]
    );
    let first = ok(&["user", "list", "--limit", "1"], &env);
    assert_eq!(first["next"], "alice");
    let alice = ok(&["user", "get", "alice"], &env);
    assert_eq!(alice["role"], "user");
    assert_eq!(alice["state"], "active");
    assert_eq!(
        failed(&["user", "get", "nobody"], &env),
        "Not found (404): no person has the login name \"nobody\""
    );
    assert_eq!(
        failed(&["user", "list", "--role", "root"], &env),
        "parameter \"role\" must be user, moderator or admin"
    );
}

#[test]
fn the_operator_changes_role_and_state() {
    let (_dir, env, db) = instance();
    let dry = ok(
        &["user", "put", "alice", "admin", "active", "--dry-run"],
        &env,
    );
    assert_eq!(dry["dry_run"], true);
    assert_eq!(ok(&["user", "get", "alice"], &env)["role"], "user");
    assert!(
        failed(&["user", "put", "root", "user", "active"], &env)
            .starts_with("Last admin (409): \"root\" is the only active admin with a password")
    );
    let made = ok(&["user", "put", "alice", "admin", "active"], &env);
    assert_eq!(made["result"], "updated");
    // The operator has no own account: with a second admin the first may go.
    let off = ok(&["user", "put", "root", "admin", "disabled"], &env);
    assert_eq!(off["resource"]["state"], "disabled");
    assert_eq!(
        failed(&["reset-link", "root"], &env),
        "\"root\" is disabled, and a link would not let it in; enable it first: stuffcloud-app user put root <role> active"
    );
    assert_eq!(
        failed(&["token", "put", "root", "laptop"], &env),
        "Conflict (409): \"root\" is disabled; enable the account first"
    );
    let actors: BTreeSet<Option<String>> = db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.before.is_some())
        .map(|entry| entry.actor)
        .collect();
    assert_eq!(actors, BTreeSet::from([None]), "the operator is no account");
    let on = ok(&["user", "put", "root", "admin", "active"], &env);
    assert_eq!(on["resource"]["state"], "active");
    assert!(matches!(
        db.issue_password_reset(
            &Login::parse("root").unwrap(),
            &TokenHash::from([7; 32]),
            None,
            2,
            1
        ),
        Ok(ResetIssue::Issued(_))
    ));
}

/// #399: service accounts outlive the admin who made them, so an answer that takes an admin's powers
/// names them, and no other one does.
#[test]
fn an_admin_who_goes_leaves_service_accounts_to_check() {
    let (_dir, env, _db) = instance();
    for (login, role) in [
        ("robot", "admin"),
        ("helper", "moderator"),
        ("reader", "user"),
    ] {
        let _made = ok(&["service-account", "put", login, role], &env);
    }
    for (role, state, named) in [
        ("moderator", "active", false),
        ("admin", "active", false),
        ("admin", "active", false),
        ("admin", "disabled", true),
        ("admin", "disabled", false),
        ("admin", "active", false),
        ("moderator", "active", true),
        ("user", "active", false),
        ("user", "disabled", false),
        ("admin", "disabled", false),
        ("user", "disabled", true),
    ] {
        let answer = ok(&["user", "put", "alice", role, state], &env);
        let expected = named.then(|| serde_json::json!(["helper", "robot"]));
        assert_eq!(
            answer.get("service_accounts_to_check"),
            expected.as_ref(),
            "{role} {state}"
        );
    }
}

#[test]
fn wrong_values_and_service_accounts_are_named() {
    let (_dir, env, _db) = instance();
    let _robot = ok(&["service-account", "put", "robot", "user"], &env);
    assert_eq!(
        failed(&["user", "put", "robot", "user", "disabled"], &env),
        "Not found (404): \"robot\" is a service account: it has a role but no state, and is managed as a service account"
    );
    assert_eq!(
        failed(&["user", "put", "alice", "root", "active"], &env),
        "\"root\" is not a role (user, moderator or admin)"
    );
    assert_eq!(
        failed(&["user", "put", "alice", "user", "gone"], &env),
        "\"gone\" is not a state (active or disabled)"
    );
}

/// #388: the way out for an account that was an admin, only on the host.
#[test]
fn the_operator_allows_reset_links_again() {
    let (_dir, env, _db) = instance();
    for role in ["admin", "user"] {
        let _changed = ok(&["user", "put", "alice", role, "active"], &env);
    }
    let until = |document: &Value| document["meta"]["admin_until"].is_string();
    assert!(until(&ok(&["user", "get", "alice"], &env)));
    let command = ["user", "allow-reset-links", "alice"];
    assert!(!until(&ok(&[&command[..], &["--dry-run"]].concat(), &env)));
    assert!(until(&ok(&["user", "get", "alice"], &env)));
    let _link = call(&["reset-link", "alice"], &env);
    assert!(!until(&ok(&command, &env)));
    assert!(!until(&ok(&["user", "get", "alice"], &env)));
    assert_eq!(
        failed(&["user", "allow-reset-links", "nobody"], &env),
        "Not found (404): no person has the login name \"nobody\""
    );
    // No route may do it: whoever wants the link would call it first.
    let document = serde_json::to_string(&crate::openapi::document()).unwrap();
    assert!(!document.contains("allow-reset") && !document.contains("allowReset"));
}

#[test]
fn an_instance_before_its_first_start_is_only_read() {
    let (_dir, env, db) = migrated();
    assert_eq!(logins(&ok(&["user", "list"], &env)), Vec::<&str>::new());
    assert!(
        failed(&["user", "put", "alice", "user", "active"], &env)
            .starts_with("nothing was written")
    );
    assert!(db.awaits_bootstrap().unwrap());
}

#[test]
fn what_is_no_command_prints_the_usage() {
    let env = MapEnvironment::default();
    for args in [
        &["user"][..],
        &["user", "list", "alice"],
        &["user", "list", "--dry-run"],
        &["user", "list", "--search"],
        &["user", "list", "--role", "user", "--role", "admin"],
        &["user", "list", "--scope", "x"],
        &["user", "get"],
        &["user", "get", "--alice"],
        &["user", "get", "alice", "--dry-run"],
        &["user", "get", "alice", "--role", "user"],
        &["user", "put", "alice", "admin"],
        &["user", "put", "alice", "admin", "active", "--limit", "1"],
        &["user", "delete", "alice"],
        &["user", "allow-reset-links"],
        &["user", "allow-reset-links", "alice", "--limit", "1"],
    ] {
        let (code, out, err) = call(args, &env);
        assert_eq!(code, EXIT_USAGE, "{args:?}: {err}");
        assert_eq!(out, "");
        assert!(err.starts_with("usage: "), "{args:?}");
    }
}

/// Every operation on the accounts of persons, and the host command that does it.
const PARITY: [(&str, &str); 4] = [
    ("listUsers", "user list ["),
    ("getUser", "user get <login>"),
    ("putUser", "user put <login> <role> <state>"),
    ("createPasswordResetLink", "reset-link <login>"),
];

#[test]
fn every_account_operation_has_a_host_command() {
    let document = serde_json::to_value(crate::openapi::document()).unwrap();
    let mut documented = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        if !path.starts_with("/api/v1/admin/users") || path.contains("/tokens") {
            continue;
        }
        for operation in item.as_object().unwrap().values() {
            let _new = documented.insert(operation["operationId"].as_str().unwrap().to_owned());
        }
    }
    let covered: BTreeSet<String> = PARITY.iter().map(|(id, _)| (*id).to_owned()).collect();
    assert_eq!(documented, covered);
    let (_code, usage, _err) = call(&["help"], &MapEnvironment::default());
    for (id, command) in PARITY {
        assert!(usage.contains(command), "{id}: {command}");
    }
}
