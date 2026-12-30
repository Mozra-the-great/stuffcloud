//! Tests of the `user` commands and their parity with the OpenAPI document.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use stuffcloud_core::account::{Email, Login};
use stuffcloud_db::{Database, NewAccount, Registration, ResetIssue, TokenHash};

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, run};
use crate::config::{MapEnvironment, from_env};
use crate::state::{Clock, SystemClock};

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

/// The way back on the host for an account that is locked because it has no second factor (ADR 0080).
#[test]
fn the_operator_releases_an_account() {
    let (_dir, env, db) = instance();
    let ctx = operator_context(false);
    let body = r#"{"required_for":"everybody","deadline_days":1}"#;
    let _written = db
        .put(
            "settings",
            "second-factor",
            body,
            &Preconditions::default(),
            &ctx,
        )
        .unwrap();
    let day = 24 * stuffcloud_core::session::HOUR_MS;
    let meta = |env: &MapEnvironment| ok(&["user", "get", "alice"], env)["meta"].clone();
    for hour in 0..=24 {
        assert_eq!(meta(&env)["second_factor_overdue"], false, "{hour}");
        let now = ctx.now - day + hour * stuffcloud_core::session::HOUR_MS;
        let _pass = db.settle_factor_times(now).unwrap();
    }
    // `root` is as late, and nobody else could release anybody.
    let root = ok(&["user", "get", "root"], &env);
    assert_eq!(root["meta"]["second_factor_overdue"], false);
    // With an admin in time `alice` is locked, which she is without one too.
    assert_eq!(meta(&env)["second_factor_overdue"], true);
    let dry = ok(&["user", "release", "alice", "--dry-run"], &env);
    assert_eq!(
        (&dry["result"], &dry["dry_run"]),
        (&"updated".into(), &true.into())
    );
    assert_eq!(meta(&env)["second_factor_overdue"], true);
    let done = ok(&["user", "release", "alice"], &env);
    assert_eq!(done["result"], "updated");
    assert_eq!(done["resource"]["meta"]["second_factor_overdue"], false);
    assert!(done["resource"]["meta"]["second_factor_until"].is_string());
    assert_eq!(meta(&env)["second_factor_overdue"], false);
    assert_eq!(
        ok(&["user", "release", "alice"], &env)["result"],
        "unchanged"
    );
    assert_eq!(ok(&["user", "release", "root"], &env)["result"], "updated");
    assert_eq!(
        failed(&["user", "release", "nobody"], &env),
        "Not found (404): no person has the login name \"nobody\""
    );
    let (code, _out, _err) = call(&["user", "release"], &env);
    assert_eq!(code, EXIT_USAGE);
}

/// The way on the host into an account whose provider is gone (#526, ADR 0081), and the way there.
#[test]
fn the_operator_restricts_an_account_and_lifts_it() {
    let (_dir, env, db) = instance();
    let free = ok(&["user", "sign-in", "alice"], &env);
    assert_eq!(free["provider_only"], false);
    assert_eq!(
        failed(&["user", "sign-in", "alice", "provider-only"], &env),
        "Not linked with the provider (409): \"alice\" is not linked with the sign-in provider of the settings, so nobody could log in to it any more; the person links it first, at /account/provider"
    );
    let path = from_env(&env).unwrap().database_path();
    rusqlite::Connection::open(path)
        .unwrap()
        .execute_batch(
            "UPDATE users SET provider_seen_at = 5;
             INSERT INTO oidc_identities (user_id, issuer, subject, created_at)
             SELECT id, 'https://id.example.com', login, 1 FROM users;
             INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
             VALUES ('settings', 'oidc', '{\"issuer\":\"https://id.example.com\"}', 'x', 0, 0);",
        )
        .unwrap();
    let before = db.audit_log().unwrap().len();
    let dry = ok(
        &["user", "sign-in", "alice", "provider-only", "--dry-run"],
        &env,
    );
    assert_eq!(dry["dry_run"], true);
    assert_eq!(db.audit_log().unwrap().len(), before);
    let mut done = ok(&["user", "sign-in", "alice", "provider-only"], &env);
    assert_eq!(done["result"], "updated");
    assert_eq!(done["removed"], dry["removed"]);
    assert_eq!(
        done["diff"],
        json!([{"pointer": "/provider_only", "before": false, "after": true}])
    );
    let read = ok(&["user", "sign-in", "alice"], &env);
    assert_eq!(done["resource"].take(), read);
    assert_eq!(read["provider_only"], true);
    assert!(read["meta"]["since"].is_string() && read["meta"]["access_until"].is_string());
    assert!(
        failed(&["reset-link", "alice"], &env).contains("provider"),
        "no way around it"
    );
    // The last admin with a password stays, on the host too.
    assert_eq!(
        failed(&["user", "sign-in", "root", "provider-only"], &env),
        "Last admin (409): besides \"root\" there is no active admin with a password, and one has to stay for the day the provider is gone; make another person an admin first"
    );
    let lifted = ok(&["user", "sign-in", "alice", "any"], &env);
    assert_eq!(lifted["result"], "updated");
    assert_eq!(lifted["resource"]["provider_only"], false);
    assert_eq!(lifted["continuing_tokens"], 0);
    assert_eq!(
        ok(&["user", "sign-in", "alice", "any"], &env)["result"],
        "unchanged"
    );
    let (code, _out, _err) = call(&["reset-link", "alice"], &env);
    assert_eq!(code, EXIT_OK);
    assert_eq!(
        failed(&["user", "sign-in", "nobody"], &env),
        "Not found (404): no person has the login name \"nobody\""
    );
    assert_eq!(
        failed(&["user", "sign-in", "alice", "password"], &env),
        "\"password\" is not a way to log in (any or provider-only)"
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

/// #414: a token beyond the role of its service account sleeps, and wakes when somebody raises the
/// account again, so the account is named like one with a higher role.
#[test]
fn a_service_account_with_a_sleeping_token_is_one_to_check() {
    let (_dir, env, db) = instance();
    let tomorrow = stuffcloud_core::api_token::format_timestamp(
        SystemClock
            .now_millis()
            .saturating_add(stuffcloud_core::api_token::DAY_MS),
    )
    .unwrap();
    let mut secret = None;
    for (login, scope) in [("sleeper", "admin:users:write"), ("reader", "sites:write")] {
        let _made = ok(&["service-account", "put", login, "admin"], &env);
        let token = ok(
            &[
                "token",
                "put",
                login,
                "key",
                "--scope",
                scope,
                "--expires",
                &tomorrow,
            ],
            &env,
        );
        secret = secret.or_else(|| token["secret"].as_str().map(str::to_owned));
        let _lowered = ok(&["service-account", "put", login, "user"], &env);
    }
    for (role, named) in [("admin", false), ("user", true)] {
        for dry_run in [true, false] {
            let mut args = vec!["user", "put", "alice", role, "active"];
            args.extend(dry_run.then_some("--dry-run"));
            let answer = ok(&args, &env);
            let expected = named.then(|| serde_json::json!(["sleeper"]));
            assert_eq!(
                answer.get("service_accounts_to_check"),
                expected.as_ref(),
                "{role}, dry run: {dry_run}"
            );
        }
    }
    // Why it matters: the same secret has the permission again after a raise.
    let _raised = ok(&["service-account", "put", "sleeper", "admin"], &env);
    let secret = stuffcloud_core::api_token::ApiSecret::parse(secret.unwrap().as_bytes()).unwrap();
    let found = db
        .find_token(
            &stuffcloud_db::token_hash(secret.token()),
            SystemClock.now_millis(),
        )
        .unwrap();
    assert!(matches!(
        found,
        stuffcloud_db::TokenLookup::Active(token) if token.owner.role == Role::Admin
    ));
}

/// #414: the list is read in the transaction of the change. Whatever was made before it, says the audit
/// log, is in the answer.
#[test]
fn a_service_account_made_at_the_same_moment_is_not_missed() {
    let (_dir, env, db) = instance();
    let path = from_env(&env).unwrap().database_path();
    // Both sides run the same number of rounds and panic only after them, so none waits for ever.
    let start = std::sync::Barrier::new(2);
    let answers: Vec<_> = std::thread::scope(|scope| {
        let _maker = scope.spawn(|| {
            let other = Database::open(&path);
            let mut results = Vec::new();
            for round in 0..20 {
                let _leader = start.wait();
                for number in 0..3 {
                    let login = Login::parse(&format!("robot-{round}-{number}"));
                    if let (Ok(other), Ok(login)) = (&other, login) {
                        results.push(other.put_service_account(
                            &login,
                            Role::Admin,
                            &Preconditions::default(),
                            &operator_context(false),
                        ));
                    }
                }
            }
            assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 60);
        });
        let put = |role| {
            let spec = AdminAccountSpec {
                role,
                state: AccountState::Active,
            };
            admin_accounts::put(
                &db,
                "alice",
                spec,
                None,
                &Preconditions::default(),
                &operator_context(false),
            )
        };
        (0..20)
            .map(|_round| {
                let raised = put(Role::Admin);
                let _leader = start.wait();
                raised.and_then(|_raised| put(Role::User))
            })
            .collect()
    });
    let answers: Vec<Vec<String>> = answers
        .into_iter()
        .map(|answer| answer.unwrap().service_accounts_to_check)
        .collect();
    let mut made = 0;
    let mut expected = Vec::new();
    for row in db.audit_log().unwrap() {
        if row.action == "user.created" && row.after.is_none() {
            made += 1;
        } else if row.action == "user.role_changed" && row.after.as_deref() == Some("user") {
            expected.push(made);
        }
    }
    // The two persons of the instance are in the count.
    let named: Vec<usize> = answers.iter().map(|names| names.len() + 2).collect();
    assert!(made > 2, "nothing was made meanwhile");
    assert_eq!(named, expected);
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
        &["user", "delete"],
        &["user", "delete", "alice", "--limit", "1"],
        &["user", "delete", "alice", "bob"],
        &["user", "export"],
        &["user", "export", "alice", "--dry-run"],
        &["user", "sign-in"],
        &["user", "sign-in", "alice", "--dry-run"],
        &["user", "sign-in", "alice", "any", "--limit", "1"],
        &["user", "sign-in", "alice", "any", "any"],
        &["user", "allow-reset-links"],
        &["user", "allow-reset-links", "alice", "--limit", "1"],
    ] {
        let (code, out, err) = call(args, &env);
        assert_eq!(code, EXIT_USAGE, "{args:?}: {err}");
        assert_eq!(out, "");
        assert!(err.starts_with("usage: "), "{args:?}");
    }
}

#[test]
fn the_operator_exports_an_account() {
    let (_dir, env, db) = instance();
    let copy = ok(&["user", "export", "alice"], &env);
    assert_eq!(copy["format"], 1);
    assert_eq!(copy["profile"]["login"], "alice");
    assert_eq!(copy["profile"]["email"], "alice@example.com");
    assert_eq!(copy["audit_log"][0]["action"], "user.exported");
    assert_eq!(copy["audit_log"][0]["by"], "server");
    // Nothing is missing of an account without sites; with some: `tests/integration/account_archive.rs`.
    assert_eq!(copy["site_files"]["complete"], true);
    assert!(!copy.to_string().contains("stored-password"));
    let exported = |db: &Database| {
        let log = db.audit_log().unwrap();
        log.iter()
            .filter(|row| row.action == "user.exported")
            .count()
    };
    assert_eq!(exported(&db), 1);
    assert_eq!(
        failed(&["user", "export", "nobody"], &env),
        "Not found (404): no person has the login name \"nobody\""
    );
    // A pipe that closes is a copy that is not whole.
    let args = ["user", "export", "alice"].map(str::to_owned);
    let mut err = Vec::new();
    let code = run(&args, &env, &mut Closed, &mut err);
    assert_eq!(code, EXIT_FAILURE);
    let err = String::from_utf8(err).unwrap();
    assert!(err.contains("the copy is not complete: "), "{err}");
}

/// An output nobody reads any more.
struct Closed;

impl Write for Closed {
    fn write(&mut self, _data: &[u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_operator_deletes_an_account() {
    let (_dir, env, db) = instance();
    let alice = db.person(&Login::parse("alice").unwrap()).unwrap().unwrap();
    let dry = ok(&["user", "delete", "alice", "--dry-run"], &env);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["deleted"]["email"], "alice@example.com");
    assert!(db.user(alice.user.id).unwrap().is_some());
    let gone = ok(&["user", "delete", "alice"], &env);
    assert_eq!(gone["dry_run"], false);
    assert_eq!(gone["login"], "alice");
    assert_eq!(db.user(alice.user.id).unwrap(), None);
    for (name, wanted) in [
        ("alice", "no person has the login name \"alice\""),
        (
            "root",
            "\"root\" is the only active admin with a password; make another person an admin first",
        ),
    ] {
        let refused = failed(&["user", "delete", name], &env);
        assert!(refused.ends_with(wanted), "{refused}");
    }
}

/// #527: the command goes by its own variables. Without the directory of the sites it leaves an account with files alone.
#[test]
fn the_operator_deletes_no_account_with_files_while_hosting_is_off() {
    let (_dir, env, db) = migrated();
    let _ = db.bootstrap(&[], None, 1).unwrap();
    person(&db, "root", Role::Admin);
    crate::stranded::tests::with_a_published_site(&db);
    let delete = ["user", "delete", "alice"];
    for args in [&delete[..], &[&delete[..], &["--dry-run"]].concat()] {
        let refused = failed(args, &env);
        assert!(
            refused.starts_with("Files of sites remain (409): files of sites of this account"),
            "{refused}"
        );
        assert!(refused.contains("STUFFCLOUD_SITES_DIR"), "{refused}");
        assert!(refused.contains("docs/ACCOUNT-DATA.md"), "{refused}");
    }
    assert!(
        db.person(&Login::parse("alice").unwrap())
            .unwrap()
            .is_some()
    );
    let sites = tempfile::tempdir().unwrap();
    let env = env.with("STUFFCLOUD_SITES_DIR", sites.path().to_str().unwrap());
    let (code, out, _warning) = call(&delete, &env);
    assert_eq!(code, EXIT_OK);
    let gone: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(gone["deleted"]["sites"], 1);
    assert_eq!(db.waiting_removals().unwrap().count, 1);
}

/// Every operation on the accounts of persons, and the host command that does it.
const PARITY: [(&str, &str); 11] = [
    ("deleteUser", "user delete <login>"),
    ("listUsers", "user list ["),
    ("getUser", "user get <login>"),
    ("endUserSessions", "session end-all <login>"),
    ("putUser", "user put <login> <role> <state>"),
    ("getUserSignIn", "user sign-in <login> [any|provider-only"),
    ("putUserSignIn", "user sign-in <login> [any|provider-only"),
    ("releaseUserSecondFactor", "user release <login>"),
    ("createPasswordResetLink", "reset-link <login>"),
    ("getUserLimits", "limits get <login>"),
    (
        "putUserLimits",
        "limits put <login> [--dry-run] < <document>",
    ),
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
    // What a person does with the own account, the operator does for them.
    let own = [
        ("deleteAccount", "user delete <login>"),
        ("exportAccount", "user export <login>"),
    ];
    for (id, command) in PARITY.into_iter().chain(own) {
        assert!(usage.contains(command), "{id}: {command}");
    }
}
