//! Tests of the `identity` commands and their parity with the OpenAPI document.

use serde_json::{Value, json};
use stuffcloud_core::session::{Role, Timeouts};
use stuffcloud_core::token::Token;
use stuffcloud_db::{
    NewAccount, Preconditions, ProvidedAccount, ProviderLogin, ProviderPerson, Registration,
    Rotation, SessionStart, WriteContext, token_hash,
};

use super::*;
use crate::cli::{EXIT_FAILURE, EXIT_OK, EXIT_USAGE, run};
use crate::config::{MapEnvironment, from_env};
use crate::openapi;
use crate::passkeys::tests::es256;

const ISSUER: &str = "https://id.example.com";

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

fn answer(args: &[&str], env: &MapEnvironment) -> Value {
    let (code, out, err) = call(args, env);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
    serde_json::from_str(&out).unwrap()
}

/// A login of the person `subject` through the provider; it makes the account `login`.
fn log_in(db: &Database, subject: &str, login: &str, byte: u8) -> i64 {
    let login = Login::parse(login).unwrap();
    let hash = |byte| token_hash(&Token::from_bytes([byte; 32]));
    let person = ProviderPerson {
        issuer: ISSUER,
        subject,
        role: None,
        proven_at: None,
    };
    let account = ProvidedAccount {
        login: &login,
        email: None,
        with_ticket: false,
    };
    let start = SessionStart {
        tokens: Rotation {
            token_hash: hash(byte),
            csrf_hash: hash(!byte),
        },
        replaces: None,
        max_per_user: None,
    };
    let timeouts = Timeouts::default();
    let done = db.complete_provider_login(&person, Some(&account), &start, &timeouts, 2000);
    match done.unwrap() {
        ProviderLogin::LoggedIn { session, .. } => session.user.id,
        other => panic!("{other:?}"),
    }
}

/// An instance with the settings of a provider.
fn instance() -> (tempfile::TempDir, MapEnvironment, Database) {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&from_env(&env).unwrap().database_path()).unwrap();
    let _ = db.migrate().unwrap();
    let ctx = WriteContext {
        now: 1,
        actor: None,
        dry_run: false,
    };
    let settings = json!({"issuer": ISSUER}).to_string();
    let _written = db
        .put(
            "settings",
            "oidc",
            &settings,
            &Preconditions::default(),
            &ctx,
        )
        .unwrap();
    (dir, env, db)
}

#[test]
fn the_operator_lists_and_unlinks() {
    let (_dir, env, db) = instance();
    let new = NewAccount {
        login: &Login::parse("root").unwrap(),
        email: None,
        role: Role::Admin,
        password_hash: "phc",
    };
    let Registration::Created(_root) = db.register(&new, None, 1).unwrap() else {
        panic!("not registered");
    };
    assert_eq!(
        answer(&["identity", "list", "root"], &env),
        json!({"identities": []})
    );
    let alice = log_in(&db, "canary-subject", "alice", 1);
    let list = answer(&["identity", "list", "alice"], &env);
    let id = db.identities(alice).unwrap()[0].id.to_string();
    assert_eq!(
        list,
        json!({"identities": [{
            "id": id, "issuer": ISSUER, "usable": true,
            "created_at": "1970-01-01T00:00:02Z", "last_login_at": "1970-01-01T00:00:02Z",
        }]})
    );
    // It is her only way in, until she has a password.
    let (code, out, err) = call(&["identity", "unlink", "alice", &id], &env);
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
    assert!(err.contains("the only way left to log in"), "{err}");
    let _ended = db.set_password(alice, "phc", None, 3000).unwrap();
    assert_eq!(
        answer(&["identity", "unlink", "alice", &id, "--dry-run"], &env),
        json!({"result": "deleted", "dry_run": true})
    );
    assert_eq!(db.identities(alice).unwrap().len(), 1);
    assert_eq!(
        answer(&["identity", "unlink", "alice", &id], &env),
        json!({"result": "deleted", "dry_run": false})
    );
    assert_eq!(db.identities(alice).unwrap(), []);
    let rows = db.audit_log().unwrap();
    let row = rows
        .iter()
        .find(|row| row.action == "identity.unlinked")
        .unwrap();
    assert_eq!(row.actor, None, "as every write of the operator");

    for (args, message) in [
        (
            &["identity", "unlink", "alice", &id][..],
            "the account is not linked with an account of the provider with this id",
        ),
        (
            &["identity", "list", "nobody"],
            "no account is named \"nobody\"",
        ),
        (
            &["identity", "unlink", "a b", "1"],
            "\"a b\" is not a login name: ",
        ),
    ] {
        let (code, out, err) = call(args, &env);
        assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""), "{args:?}");
        assert!(err.contains(message), "{err}");
    }
    for args in [
        &["identity"][..],
        &["identity", "list"],
        &["identity", "list", "alice", "--dry-run"],
        &["identity", "list", "alice", "bob"],
        &["identity", "unlink", "alice"],
        &["identity", "unlink", "alice", "1", "--search", "x"],
        &["identity", "link", "alice"],
    ] {
        assert_eq!(call(args, &env).0, EXIT_USAGE, "{args:?}");
    }
}

/// Before the operator turns single sign-on off, the dry run says whom it locks out (#479).
#[test]
fn the_settings_command_says_who_loses_the_login() {
    let (_dir, env, db) = instance();
    let dry = ["settings", "delete", "oidc", "--dry-run"];
    assert!(answer(&dry, &env).get("lost_logins").is_none());
    let alice = log_in(&db, "canary-subject", "alice", 1);
    let lost = |without: usize| json!({"accounts": 1, "without_other_login": without});
    assert_eq!(answer(&dry, &env)["lost_logins"], lost(1));
    let _ended = db.set_password(alice, "phc", None, 3000).unwrap();
    assert_eq!(answer(&dry, &env)["lost_logins"], lost(0));
    assert_eq!(answer(&dry[..3], &env)["lost_logins"], lost(0));
}

/// A passkey of the app address is a way in, so the link may go.
#[test]
fn a_passkey_of_the_app_address_is_another_way_in() {
    let (_dir, env, db) = instance();
    let alice = log_in(&db, "canary-subject", "alice", 1);
    let id = db.identities(alice).unwrap()[0].id.to_string();
    let other = rusqlite::Connection::open(from_env(&env).unwrap().database_path()).unwrap();
    let add =
        "INSERT INTO passkeys (user_id, public_id, credential_id, public_key, user_handle, rp_id,
             name, sign_count, backup_eligible, backed_up, transports, created_at, updated_at)
         VALUES (?1, '0000000000000000000000000000000a', x'01', ?2, zeroblob(64), ?3, 'Phone',
             0, 1, 1, '', 0, 0)";
    for (host, code) in [
        ("other.example.com", EXIT_FAILURE),
        ("app.example.com", EXIT_OK),
    ] {
        let _added = other
            .execute(add, rusqlite::params![alice, es256(), host])
            .unwrap();
        assert_eq!(
            call(&["identity", "unlink", "alice", &id, "--dry-run"], &env).0,
            code
        );
        let _removed = other.execute("DELETE FROM passkeys", []).unwrap();
    }
}

/// Every operation of the API that needs no browser at the provider has its command.
#[test]
fn the_commands_cover_the_operations_of_the_api() {
    let document = serde_json::to_value(openapi::document()).unwrap();
    let (_, usage, _) = call(&["help"], &MapEnvironment::default());
    let mut without_command = Vec::new();
    let paths = document["paths"].as_object().unwrap();
    for (path, item) in paths {
        if !path.contains("oidc") && !path.contains("identities") {
            continue;
        }
        for method in item.as_object().unwrap().keys() {
            let command = match (path.as_str(), method.as_str()) {
                ("/api/v1/account/identities", "get") => "| identity list <login> |",
                ("/api/v1/account/identities/{id}", "delete") => {
                    "| identity unlink <login> <id> [--dry-run] |"
                }
                ("/api/v1/settings/oidc", "get") => "| settings get <group> |",
                ("/api/v1/settings/oidc", "put") => "| settings put <group> ",
                ("/api/v1/settings/oidc", "delete") => "| settings delete <group> ",
                _ => {
                    without_command.push(format!("{method} {path}"));
                    continue;
                }
            };
            assert!(usage.contains(command), "{command}");
        }
    }
    // The person logs in to the provider in a browser, which brings the answer back.
    assert_eq!(
        without_command,
        [
            "post /api/v1/account/identities",
            "post /api/v1/account/identities/options",
            "post /api/v1/auth/oidc",
            "post /api/v1/auth/oidc/account",
            "post /api/v1/auth/oidc/options",
            "post /api/v1/auth/step-up/oidc",
            "post /api/v1/auth/step-up/oidc/options",
        ]
    );
}
