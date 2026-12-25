//! Tests of the token and service-account commands of [`crate::cli`], and their parity with
//! the OpenAPI document.

use std::collections::BTreeSet;

use serde_json::Value;
use stuffcloud_core::api_token::ApiSecret;
use stuffcloud_db::{TokenLookup, token_hash};

use super::*;
use crate::config::MapEnvironment;

fn call(args: &[&str], env: &MapEnvironment) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args, env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

/// A configured instance whose first start has succeeded.
fn instance() -> (tempfile::TempDir, MapEnvironment, Database) {
    let (dir, env, db) = migrated();
    let _ = db.bootstrap(&[], None, 1).unwrap();
    (dir, env, db)
}

/// A configured, migrated instance: what a first start leaves that stopped at its bootstrap.
fn migrated() -> (tempfile::TempDir, MapEnvironment, Database) {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&config::from_env(&env).unwrap().database_path()).unwrap();
    let _ = db.migrate().unwrap();
    (dir, env, db)
}

/// Runs a command that must succeed and parses its JSON answer.
fn ok(args: &[&str], env: &MapEnvironment) -> Value {
    let (code, out, err) = call(args, env);
    assert_eq!(code, EXIT_OK, "{args:?}: {err}");
    assert_eq!(err, "");
    serde_json::from_str(&out).unwrap()
}

/// Runs a command that must fail and returns its message.
fn failed(args: &[&str], env: &MapEnvironment) -> String {
    let (code, out, err) = call(args, env);
    assert_eq!(code, EXIT_FAILURE, "{args:?}: {out}");
    assert_eq!(out, "");
    err.trim_end().to_owned()
}

fn secret_of(answer: &Value) -> ApiSecret {
    ApiSecret::parse(answer["secret"].as_str().unwrap().as_bytes()).unwrap()
}

fn active(db: &Database, secret: &ApiSecret) -> bool {
    matches!(
        db.find_token(&token_hash(secret.token()), SystemClock.now_millis())
            .unwrap(),
        TokenLookup::Active(_)
    )
}

#[test]
fn the_operator_manages_service_accounts() {
    let (_dir, env, db) = instance();
    let created = ok(&["service-account", "put", "robot", "admin"], &env);
    assert_eq!(created["result"], "created");
    assert_eq!(created["resource"]["role"], "admin");
    assert_eq!(created["resource"]["meta"]["login"], "robot");
    let same = ok(&["service-account", "put", "robot", "admin"], &env);
    assert_eq!(same["result"], "unchanged");
    let dry = ok(
        &["service-account", "put", "other", "user", "--dry-run"],
        &env,
    );
    assert_eq!(dry["dry_run"], true);
    assert_eq!(
        failed(&["service-account", "get", "other"], &env),
        "Not found (404): service account \"other\" does not exist"
    );
    assert_eq!(
        ok(&["service-account", "get", "robot"], &env)["role"],
        "admin"
    );
    let list = ok(&["service-account", "list"], &env);
    assert_eq!(list["service_accounts"].as_array().unwrap().len(), 1);
    assert_eq!(
        failed(&["service-account", "put", "robot", "root"], &env),
        "\"root\" is not a role (user, moderator or admin)"
    );
    // Deleting the account revokes its tokens.
    let token = secret_of(&ok(&["token", "put", "robot", "again"], &env));
    assert!(active(&db, &token));
    let _ = ok(&["service-account", "delete", "robot", "--dry-run"], &env);
    assert!(active(&db, &token));
    assert_eq!(
        ok(&["service-account", "delete", "robot"], &env)["result"],
        "deleted"
    );
    assert!(!active(&db, &token));
    assert_eq!(
        failed(&["service-account", "delete", "robot"], &env),
        "Not found (404): service account \"robot\" does not exist"
    );
}

/// #357: the command that the log names after the example secret was revoked works as it stands,
/// also for an admin scope, which needs `--expires`.
/// SF50: a service account with sites is not deleted, and the operator reads which they are.
#[test]
fn a_service_account_with_sites_is_not_deleted() {
    let (_dir, env, db) = instance();
    let _ = ok(&["service-account", "put", "deploy", "user"], &env);
    crate::stranded::tests::with_a_site_of_a_program(&db, "deploy", "garden");
    let delete = ["service-account", "delete", "deploy"];
    for args in [&delete[..], &[&delete[..], &["--dry-run"]].concat()] {
        assert!(
            failed(args, &env).contains(
                "Sites in the way (409): 1 site is in the way of this change; nothing was written\n  \
                 garden.example.org (internal): its account would be gone"
            ),
            "{args:?}"
        );
    }
    let ctx = operator_context(false);
    let zone = stuffcloud_core::zone::Domain::parse("example.org").unwrap();
    let name = stuffcloud_core::Subdomain::parse("garden").unwrap();
    crate::stranded::tests::delete(&db, &zone, &name, &ctx);
    assert_eq!(ok(&delete, &env)["result"], "deleted");
}

/// #527: its sites are deleted, and without the directory of the sites nobody would delete their files.
#[test]
fn a_service_account_stays_while_files_of_its_sites_wait() {
    let (_dir, env, db) = instance();
    let _ = ok(&["service-account", "put", "deploy", "user"], &env);
    crate::stranded::tests::with_a_site_of_a_program(&db, "deploy", "garden");
    let zone = stuffcloud_core::zone::Domain::parse("example.org").unwrap();
    let name = stuffcloud_core::Subdomain::parse("garden").unwrap();
    let file = config::from_env(&env).unwrap().database_path();
    let published = rusqlite::Connection::open(file)
        .unwrap()
        .execute("UPDATE sites SET state = 'published'", [])
        .unwrap();
    assert_eq!(published, 1);
    crate::stranded::tests::delete(&db, &zone, &name, &operator_context(false));
    let delete = ["service-account", "delete", "deploy"];
    for args in [&delete[..], &[&delete[..], &["--dry-run"]].concat()] {
        assert!(
            failed(args, &env).starts_with("Files of sites remain (409): "),
            "{args:?}"
        );
    }
    let sites = tempfile::tempdir().unwrap();
    let env = env.with("STUFFCLOUD_SITES_DIR", sites.path().to_str().unwrap());
    assert_eq!(ok(&delete, &env)["result"], "deleted");
}

#[test]
fn the_command_named_for_a_new_token_works() {
    let (_dir, env, db) = instance();
    let _ = ok(&["service-account", "put", "robot", "admin"], &env);
    let expires = stuffcloud_core::api_token::format_timestamp(
        SystemClock
            .now_millis()
            .saturating_add(stuffcloud_core::api_token::DAY_MS),
    )
    .unwrap();
    let (_text, command) = EXAMPLE_SECRET_REVOKED
        .split_once("stuffcloud-app ")
        .unwrap();
    let args: Vec<&str> = command
        .split(' ')
        .map(|word| match word {
            "<account>" => "robot",
            "<name>" => "new",
            "<scope>" => "admin:users:write",
            "<YYYY-MM-DDTHH:MM:SSZ>" => expires.as_str(),
            word => word,
        })
        .collect();
    let made = secret_of(&ok(&args, &env));
    assert!(active(&db, &made));
    // Without the expiry the same command is refused.
    let (without, _expiry) = args.split_at(args.len() - 2);
    let (code, _out, _err) = call(without, &env);
    assert_eq!(code, EXIT_FAILURE);
}

#[test]
fn the_operator_issues_rotates_and_revokes_tokens() {
    let (_dir, env, db) = instance();
    let _ = ok(&["service-account", "put", "robot", "admin"], &env);
    // A token: the secret once, as JSON on stdout. An admin scope expires within 90 days.
    let in_30_days = stuffcloud_core::api_token::format_timestamp(
        SystemClock
            .now_millis()
            .saturating_add(30_i64.saturating_mul(stuffcloud_core::api_token::DAY_MS)),
    )
    .unwrap();
    let made = ok(
        &[
            "token",
            "put",
            "robot",
            "deploy",
            "--scope",
            "sites:write",
            "--scope",
            "admin:settings:write",
            "--expires",
            &in_30_days,
        ],
        &env,
    );
    assert_eq!(made["result"], "created");
    assert_eq!(
        made["resource"]["scopes"],
        serde_json::json!(["sites:write", "admin:settings:write"])
    );
    let first = secret_of(&made);
    assert_eq!(made["resource"]["meta"]["prefix"], first.visible_prefix());
    assert!(active(&db, &first));
    // An admin scope needs an expiry.
    let refused = failed(
        &[
            "token",
            "put",
            "robot",
            "ops",
            "--scope",
            "admin:zones:write",
            "--expires",
            "never",
        ],
        &env,
    );
    assert!(
        refused.starts_with("Validation failed (422): 1 invalid field\n  /expires_at: "),
        "{refused}"
    );
    // A get, a list and a list of the account never show the secret.
    let text = first.expose();
    for args in [
        &["token", "get", "robot", "deploy"][..],
        &["token", "list"][..],
        &["token", "list", "robot"][..],
    ] {
        let (code, out, _) = call(args, &env);
        assert_eq!(code, EXIT_OK);
        assert!(!out.contains(&text), "{args:?}");
        assert!(out.contains(&first.visible_prefix()), "{args:?}");
    }
    // A dry run of a rotation makes no secret; a rotation does, and kills the old one.
    let would = ok(&["token", "rotate", "robot", "deploy", "--dry-run"], &env);
    assert_eq!(would["dry_run"], true);
    assert!(would.get("secret").is_none());
    assert!(active(&db, &first));
    let rotated = ok(&["token", "rotate", "robot", "deploy"], &env);
    let second = secret_of(&rotated);
    assert!(active(&db, &second));
    assert!(!active(&db, &first));
    // Revoking: a dry run keeps it, the real one ends it.
    let _ = ok(&["token", "revoke", "robot", "deploy", "--dry-run"], &env);
    assert!(active(&db, &second));
    assert_eq!(
        ok(&["token", "revoke", "robot", "deploy"], &env)["result"],
        "deleted"
    );
    assert!(!active(&db, &second));
    assert_eq!(
        failed(&["token", "revoke", "robot", "deploy"], &env),
        "Not found (404): token \"deploy\" does not exist"
    );
    assert_eq!(
        failed(&["token", "list", "nobody"], &env),
        "Not found (404): account \"nobody\" does not exist"
    );
    assert_eq!(
        failed(
            &["token", "put", "robot", "x", "--scope", "root:write"],
            &env
        ),
        "Validation failed (422): 1 invalid field\n  /scopes/0: \"root:write\" is not a scope: this scope names no area"
    );
}

#[test]
fn the_operator_revokes_every_token_of_an_account() {
    let (_dir, env, db) = instance();
    let _ = ok(&["service-account", "put", "robot", "admin"], &env);
    let _ = ok(&["service-account", "put", "other", "user"], &env);
    let first = secret_of(&ok(&["token", "put", "robot", "one"], &env));
    let second = secret_of(&ok(&["token", "put", "robot", "two"], &env));
    let spared = secret_of(&ok(&["token", "put", "other", "keep"], &env));
    // A dry run lists them and changes nothing.
    let would = ok(&["token", "revoke-all", "robot", "--dry-run"], &env);
    assert_eq!(would["dry_run"], true);
    assert_eq!(would["revoked"], 2);
    assert_eq!(would["tokens"].as_array().unwrap().len(), 2);
    assert!(active(&db, &first) && active(&db, &second));
    // The real one ends them, never shows a secret, and leaves other accounts alone.
    let done = ok(&["token", "revoke-all", "robot"], &env);
    assert_eq!(done["dry_run"], false);
    assert_eq!(done["revoked"], 2);
    let names: Vec<&str> = done["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|token| token["meta"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["one", "two"]);
    assert!(!done.to_string().contains(&first.expose()));
    assert!(!active(&db, &first) && !active(&db, &second));
    assert!(active(&db, &spared));
    // Idempotent: nothing left to revoke is an empty answer, not an error.
    let again = ok(&["token", "revoke-all", "robot"], &env);
    assert_eq!(again["revoked"], 0);
    assert_eq!(again["tokens"], serde_json::json!([]));
    assert_eq!(
        failed(&["token", "revoke-all", "nobody"], &env),
        "Not found (404): account \"nobody\" does not exist"
    );
}

#[test]
fn the_operator_may_issue_a_persons_token() {
    let (_dir, env, db) = instance();
    let _ = db
        .create_user(
            "alice",
            stuffcloud_core::session::UserKind::Person,
            Role::User,
            None,
            1,
        )
        .unwrap();
    let made = ok(
        &["token", "put", "alice", "laptop", "--scope", "sites:read"],
        &env,
    );
    assert!(active(&db, &secret_of(&made)));
    let dry = ok(&["token", "put", "alice", "other", "--dry-run"], &env);
    assert!(dry.get("secret").is_none());
}

/// #348: a command between a first start that failed on its bootstrap file and the corrected one
/// made the database count as used, and the instance started without its first admin.
#[test]
fn nothing_is_written_before_the_first_start_has_succeeded() {
    let (_dir, env, db) = migrated();
    for args in [
        &["service-account", "put", "robot", "admin"][..],
        &["service-account", "put", "robot", "admin", "--dry-run"][..],
        &["service-account", "delete", "robot"][..],
        &["token", "put", "robot", "x"][..],
        &["token", "rotate", "robot", "x"][..],
        &["token", "revoke", "robot", "x"][..],
        &["token", "revoke-all", "robot"][..],
    ] {
        assert_eq!(failed(args, &env), NOT_BOOTSTRAPPED, "{args:?}");
    }
    // Reading is no harm, and the bootstrap still finds what it needs.
    assert_eq!(
        ok(&["token", "list"], &env)["tokens"],
        serde_json::json!([])
    );
    assert_eq!(
        ok(&["service-account", "list"], &env)["service_accounts"],
        serde_json::json!([])
    );
    assert!(matches!(
        db.bootstrap(&[], None, 1).unwrap(),
        stuffcloud_db::BootstrapOutcome::Applied { .. }
    ));
    let made = ok(&["service-account", "put", "robot", "admin"], &env);
    assert_eq!(made["result"], "created");
}

/// A database with accounts but without the record of a bootstrap can be repaired: no bootstrap
/// would fill it any more.
#[test]
fn a_database_with_data_can_be_repaired_without_a_bootstrap() {
    let (_dir, env, db) = migrated();
    let _ = db
        .create_user(
            "robot",
            stuffcloud_core::session::UserKind::Service,
            Role::User,
            None,
            1,
        )
        .unwrap();
    assert!(db.bootstrapped_at().unwrap().is_none());
    let made = ok(&["token", "put", "robot", "x"], &env);
    assert!(active(&db, &secret_of(&made)));
}

#[test]
fn token_commands_need_their_words_and_a_ready_database() {
    let (_dir, env, _db) = instance();
    for args in [
        &["token"][..],
        &["token", "frob"][..],
        &["token", "list", "a", "b"][..],
        &["token", "get", "a"][..],
        &["token", "put", "a"][..],
        &["token", "put", "a", "b", "--scope"][..],
        &["token", "put", "a", "b", "--expires"][..],
        &["token", "put", "a", "b", "--bogus"][..],
        &["token", "list", "--scope", "sites:read"][..],
        &["token", "list", "--dry-run"][..],
        &["token", "list", "a", "--dry-run"][..],
        &["token", "list", "a", "--scope", "sites:read"][..],
        &["token", "list", "a", "--expires", "never"][..],
        &["frob", "list"][..],
        &["token", "get", "a", "b", "--dry-run"][..],
        &["token", "rotate", "a", "b", "--scope", "sites:read"][..],
        &["token", "revoke", "a", "b", "--expires", "never"][..],
        &["token", "revoke-all"][..],
        &["token", "revoke-all", "a", "b"][..],
        &["token", "revoke-all", "a", "--scope", "sites:read"][..],
        &["token", "revoke-all", "a", "--expires", "never"][..],
        &["service-account"][..],
        &["service-account", "list", "--dry-run"][..],
        &["service-account", "get", "a", "--dry-run"][..],
        &["service-account", "put", "a"][..],
        &["service-account", "delete"][..],
        &["service-account", "list", "--scope", "x"][..],
        &["service-account", "list", "--expires", "x"][..],
    ] {
        let (code, out, err) = call(args, &env);
        assert_eq!(code, EXIT_USAGE, "{args:?}");
        assert_eq!(out, "");
        assert_eq!(err.trim_end(), USAGE, "{args:?}");
    }
    let dir = tempfile::tempdir().unwrap();
    let unready = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    assert!(
        failed(&["token", "list"], &unready)
            .starts_with("the database is not ready (start the app once): ")
    );
    assert!(
        failed(&["service-account", "list"], &MapEnvironment::default())
            .starts_with("invalid configuration:")
    );
    let blocked = tempfile::tempdir().unwrap();
    std::fs::create_dir(blocked.path().join("stuffcloud.sqlite3")).unwrap();
    let blocked_env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", blocked.path().to_str().unwrap());
    assert!(failed(&["token", "list"], &blocked_env).starts_with("cannot open the database"));
}

#[test]
fn arguments_split_words_and_options() {
    let args =
        |list: &[&str]| -> Vec<String> { list.iter().map(|arg| (*arg).to_owned()).collect() };
    assert_eq!(
        arguments(&args(&[
            "put",
            "a",
            "--scope",
            "x",
            "b",
            "--scope",
            "y",
            "--expires",
            "t",
            "--dry-run"
        ])),
        Some(Arguments {
            words: vec!["put".to_owned(), "a".to_owned(), "b".to_owned()],
            scopes: vec!["x".to_owned(), "y".to_owned()],
            expires: Some("t".to_owned()),
            dry_run: true,
        })
    );
    assert_eq!(arguments(&[]), Some(Arguments::default()));
    assert_eq!(arguments(&args(&["--scope"])), None);
    assert_eq!(arguments(&args(&["--expires"])), None);
    assert_eq!(arguments(&args(&["--other"])), None);
    assert_eq!(
        CommandError::from("x".to_owned()),
        CommandError::Failed("x".to_owned())
    );
}

#[test]
fn a_problem_reads_as_one_message() {
    assert_eq!(
        problem_text(&Problem::with_detail(
            crate::problem::ProblemKind::NotFound,
            "gone"
        )),
        "Not found (404): gone"
    );
    let internal = Problem::internal(&"x");
    assert_eq!(internal.body().detail, None);
    assert_eq!(
        problem_text(&internal),
        format!("{} (500)", internal.body().title)
    );
}

/// Every token and service-account operation of the API with its host command.
const PARITY: [(&str, &str); 20] = [
    ("listTokens", "token list [<login>]"),
    ("getToken", "token get <login> <name>"),
    ("putToken", "token put <login> <name>"),
    ("revokeToken", "token revoke <login> <name>"),
    ("revokeAllTokens", "token revoke-all <login>"),
    ("revokeAllUserTokens", "token revoke-all <login>"),
    ("rotateToken", "token rotate <login> <name>"),
    ("listAllTokens", "token list [<login>]"),
    ("listUserTokens", "token list [<login>]"),
    ("getUserToken", "token get <login> <name>"),
    ("putUserToken", "token put <login> <name>"),
    ("revokeUserToken", "token revoke <login> <name>"),
    ("rotateUserToken", "token rotate <login> <name>"),
    ("listServiceAccounts", "service-account list"),
    ("getServiceAccount", "service-account get <login>"),
    ("putServiceAccount", "service-account put <login>"),
    ("deleteServiceAccount", "service-account delete <login>"),
    ("getTokenSettings", "settings get <group>"),
    ("putTokenSettings", "settings put <group>"),
    ("deleteTokenSettings", "settings delete <group>"),
];

#[test]
fn every_token_operation_has_a_host_command() {
    let document = serde_json::to_value(openapi::document()).unwrap();
    let mut documented = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        if !(path.contains("/tokens") || path.contains("/service-accounts")) {
            continue;
        }
        for operation in item.as_object().unwrap().values() {
            let _new = documented.insert(operation["operationId"].as_str().unwrap().to_owned());
        }
    }
    let covered: BTreeSet<String> = PARITY.iter().map(|(id, _)| (*id).to_owned()).collect();
    assert_eq!(documented, covered);
    assert_eq!(documented.len(), PARITY.len());
    // Every command is in the usage text, so `run` knows it.
    for (id, command) in PARITY {
        assert!(USAGE.contains(command), "{id}: {command}");
    }
}
