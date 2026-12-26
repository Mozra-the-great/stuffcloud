//! Tests of the `session` commands and their parity with the OpenAPI document.

use serde_json::{Value, json};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::token::Token;
use stuffcloud_db::{NewSession, User, token_hash};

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

fn answer(args: &[&str], env: &MapEnvironment) -> Value {
    let (code, out, err) = call(args, env);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""), "{args:?}");
    serde_json::from_str(&out).unwrap()
}

fn instance() -> (tempfile::TempDir, MapEnvironment, Database) {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&from_env(&env).unwrap().database_path()).unwrap();
    let _ = db.migrate().unwrap();
    (dir, env, db)
}

/// A login of `user`, `age` milliseconds ago.
fn log_in(db: &Database, user: &User, byte: u8, age: i64) {
    let hash = |byte| token_hash(&Token::from_bytes([byte; 32]));
    let new = NewSession {
        user_id: user.id,
        token_hash: hash(byte),
        csrf_hash: hash(!byte),
        replaces: None,
        max_per_user: None,
    };
    let at = SystemClock.now_millis().saturating_sub(age);
    let _session = db.create_session(&new, &Timeouts::default(), at).unwrap();
}

#[test]
fn the_operator_lists_and_ends_sessions() {
    let (_dir, env, db) = instance();
    let person = |login| {
        db.create_user(login, UserKind::Person, Role::User, None, 1)
            .unwrap()
    };
    let (alice, bob) = (person("alice"), person("bob"));
    let _robot = db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    assert_eq!(
        answer(&["session", "list", "alice"], &env),
        json!({"sessions": []})
    );
    log_in(&db, &alice, 1, 600_000);
    log_in(&db, &alice, 2, 0);
    log_in(&db, &bob, 3, 0);
    let list = answer(&["session", "list", "alice"], &env);
    let sessions = list["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    for session in sessions {
        assert_eq!(session["current"], false);
        assert_eq!(session["signed_in_with"], "password");
    }
    // The timeouts are those of the deployment.
    let short = env.clone().with("STUFFCLOUD_SESSION_IDLE_MINUTES", "5");
    let shown = answer(&["session", "list", "alice"], &short);
    assert_eq!(shown["sessions"], json!([sessions[0]]));

    let id = sessions[1]["id"].as_str().unwrap();
    for (args, wanted) in [
        (["session", "end", "bob", id], "no session with this id"),
        (["session", "end", "alice", "7"], "no session with this id"),
        (
            ["session", "end", "nobody", id],
            "no account is named \"nobody\"",
        ),
        (["session", "end", "a b", id], "is not a login name"),
    ] {
        let (code, out, err) = call(&args, &env);
        assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""), "{args:?}");
        assert!(err.contains(wanted), "{err}");
    }
    assert_eq!(
        answer(&["session", "end", "alice", id], &env),
        json!({"ended": 1})
    );
    let row = db.audit_log().unwrap().pop().unwrap();
    assert_eq!(
        (row.actor, row.action.as_str()),
        (None, "session.ended_remotely")
    );
    assert_eq!(
        answer(&["session", "list", "alice"], &env)["sessions"],
        json!([sessions[0]])
    );
    assert_eq!(
        answer(&["session", "end-all", "alice"], &env),
        json!({"ended": 1, "revoked_tokens": 0, "ended_edit_links": 0})
    );
    assert_eq!(db.session_count(bob.id).unwrap(), 1);
    for (login, wanted) in [
        ("nobody", "no person has the login name \"nobody\""),
        ("A b", "no person has the login name \"A b\""),
        ("robot", "is a service account"),
    ] {
        let (code, _out, err) = call(&["session", "end-all", login], &env);
        assert_eq!(code, EXIT_FAILURE);
        assert!(err.contains(wanted), "{err}");
    }
}

#[test]
fn what_goes_along_is_asked_for_by_name() {
    let given = |options: &[&str]| {
        let options: Vec<String> = options.iter().map(|one| (*one).to_owned()).collect();
        along(&options).map(|query| (query.revoke_tokens, query.end_edit_links))
    };
    assert_eq!(given(&[]), Some((false, false)));
    assert_eq!(given(&["--revoke-tokens"]), Some((true, false)));
    assert_eq!(given(&["--end-edit-links"]), Some((false, true)));
    assert_eq!(
        given(&["--end-edit-links", "--revoke-tokens"]),
        Some((true, true))
    );
    assert_eq!(given(&["--revoke-tokens", "--revoke-tokens"]), None);
    assert_eq!(given(&["--dry-run"]), None);
    assert_eq!(given(&["bob"]), None);
}

#[test]
fn anything_else_is_a_usage_error() {
    let (_dir, env, _db) = instance();
    for args in [
        &["session"][..],
        &["session", "list"],
        &["session", "list", "alice", "bob"],
        &["session", "end", "alice"],
        &["session", "end", "alice", "1", "2"],
        &["session", "end-all"],
        &["session", "end-all", "alice", "--all"],
        &["session", "start", "alice"],
    ] {
        assert_eq!(call(args, &env).0, EXIT_USAGE, "{args:?}");
    }
}

/// Every operation on sessions that are not the one of the client has its command.
#[test]
fn the_commands_cover_the_operations_of_the_api() {
    let document = serde_json::to_value(openapi::document()).unwrap();
    let (_, usage, _) = call(&["help"], &MapEnvironment::default());
    let mut seen = 0;
    for (path, item) in document["paths"].as_object().unwrap() {
        if !path.ends_with("/sessions") && !path.contains("/sessions/") {
            continue;
        }
        for method in item.as_object().unwrap().keys() {
            let command = match (path.as_str(), method.as_str()) {
                ("/api/v1/account/sessions", "get") => "| session list <login> |",
                ("/api/v1/account/sessions/{id}", "delete") => "| session end <login> <id> |",
                ("/api/v1/auth/sessions" | "/api/v1/admin/users/{login}/sessions", "delete") => {
                    "| session end-all <login> [--revoke-tokens] [--end-edit-links] |"
                }
                other => panic!("{other:?} has no command"),
            };
            assert!(usage.contains(command), "{command}");
            seen += 1;
        }
    }
    assert_eq!(seen, 4);
}
