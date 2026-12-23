//! Tests of `stuffcloud-app passkey` and its parity with the OpenAPI document.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use stuffcloud_core::passkey::{PasskeyId, PasskeyName};
use stuffcloud_core::session::UserKind;
use stuffcloud_core::token::Token;
use stuffcloud_db::{NewPasskey, NewSession, Rotation, token_hash};

use super::*;
use crate::config::MapEnvironment;
use crate::passkeys::tests::es256;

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
    err.trim_end().to_owned()
}

/// The id of the passkey number `byte`.
fn id(byte: u8) -> String {
    PasskeyId::from_bytes([byte; 16]).to_string()
}

fn session(db: &Database, user_id: i64, byte: u8) -> i64 {
    db.create_session(
        &NewSession {
            user_id,
            token_hash: token_hash(&Token::from_bytes([byte; 32])),
            csrf_hash: token_hash(&Token::from_bytes([byte; 32])),
            replaces: None,
            max_per_user: None,
        },
        &stuffcloud_core::session::Timeouts::default(),
        SystemClock.now_millis(),
    )
    .unwrap()
    .id
}

fn add(db: &Database, user_id: i64, byte: u8) {
    let session = session(db, user_id, byte);
    let added = db
        .add_passkey(
            &NewPasskey {
                user_id,
                public_id: PasskeyId::from_bytes([byte; 16]),
                credential_id: vec![byte; 16],
                public_key: es256(),
                user_handle: vec![7; 64],
                rp_id: "app.example.com".to_owned(),
                name: PasskeyName::parse(&format!("Key {byte}")).unwrap(),
                sign_count: 0,
                backup_eligible: true,
                backed_up: true,
                transports: Vec::new(),
            },
            &[],
            session,
            &Rotation {
                token_hash: token_hash(&Token::from_bytes([byte.wrapping_add(100); 32])),
                csrf_hash: token_hash(&Token::from_bytes([byte.wrapping_add(100); 32])),
            },
            SystemClock.now_millis(),
        )
        .unwrap();
    assert!(
        matches!(added, stuffcloud_db::PasskeyAddition::Added { .. }),
        "{added:?}"
    );
}

/// An instance with the account `alice`, which has two passkeys and no password.
fn instance() -> (tempfile::TempDir, MapEnvironment, Database, i64) {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&config::from_env(&env).unwrap().database_path()).unwrap();
    let _ = db.migrate().unwrap();
    let alice = db
        .create_user("alice", UserKind::Person, Role::User, None, 1)
        .unwrap()
        .id;
    add(&db, alice, 1);
    add(&db, alice, 2);
    (dir, env, db, alice)
}

#[test]
fn the_operator_lists_and_renames_passkeys() {
    let (dir, env, db, alice) = instance();
    let list = ok(&["passkey", "list", "alice"], &env);
    let names: Vec<&Value> = list["passkeys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|passkey| &passkey["name"])
        .collect();
    assert_eq!(names, ["Key 1", "Key 2"]);
    let one = ok(&["passkey", "get", "alice", &id(1)], &env);
    assert_eq!(one, list["passkeys"][0]);
    assert_eq!(one["meta"]["id"], id(1));
    assert_eq!(one["meta"]["usable"], true);
    let dry = ok(
        &["passkey", "rename", "alice", &id(1), "Phone", "--dry-run"],
        &env,
    );
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["result"], "updated");
    assert_eq!(db.passkeys(alice).unwrap()[0].name, "Key 1");
    let renamed = ok(&["passkey", "rename", "alice", &id(1), "Phone"], &env);
    assert_eq!(renamed["resource"]["name"], "Phone");
    assert_eq!(db.passkeys(alice).unwrap()[0].name, "Phone");
    assert_eq!(
        failed(&["passkey", "rename", "alice", &id(1), ""], &env),
        "Validation failed (422): 1 invalid field\n  /name: the name must have 1 to 64 characters"
    );
    // At another address, and at one without passkeys, they are not usable.
    for address in ["https://other.example.com", "https://192.0.2.1"] {
        let moved = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", address)
            .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
        let one = ok(&["passkey", "get", "alice", &id(1)], &moved);
        assert_eq!(one["meta"]["usable"], false, "{address}");
    }
}

#[test]
fn the_operator_deletes_passkeys_but_not_the_last_way_in() {
    let (_dir, env, db, alice) = instance();
    let _session = session(&db, alice, 50);
    let dry = ok(&["passkey", "delete", "alice", &id(1), "--dry-run"], &env);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(db.passkeys(alice).unwrap().len(), 2);
    assert!(db.session_count(alice).unwrap() > 0);
    let gone = ok(&["passkey", "delete", "alice", &id(1)], &env);
    assert_eq!(gone["result"], "deleted");
    assert_eq!(
        gone["diff"],
        json!([{"pointer": "/name", "before": "Key 1"}])
    );
    assert!(gone.get("csrf_token").is_none());
    assert_eq!(db.session_count(alice).unwrap(), 0);
    assert!(
        failed(&["passkey", "delete", "alice", &id(2)], &env)
            .starts_with("Last login method (409): this passkey is the only way left to log in")
    );
    let (_, status, _) = call(&["2fa-status", "alice"], &env);
    assert!(
        status.starts_with("authenticator: off\npasskeys: 1\n"),
        "{status}"
    );
    // The break-glass reset takes it anyway: a reset link is the way in after that.
    let (code, out, err) = call(&["2fa-reset", "alice"], &env);
    assert_eq!(code, EXIT_OK, "{err}");
    assert!(out.contains("its passkeys are removed"), "{out}");
    assert!(db.passkeys(alice).unwrap().is_empty(), "no passkey is left");
}

#[test]
fn passkey_commands_need_their_words_an_account_and_a_passkey() {
    let (_dir, env, _db, _alice) = instance();
    let known = id(1);
    for args in [
        &["passkey"][..],
        &["passkey", "frob"][..],
        &["passkey", "list"][..],
        &["passkey", "list", "alice", "--dry-run"][..],
        &["passkey", "get", "alice"][..],
        &["passkey", "get", "alice", &known, "--dry-run"][..],
        &["passkey", "rename", "alice", &known][..],
        &["passkey", "delete", "alice"][..],
        &["passkey", "delete", "alice", &known, "--bogus"][..],
        &["passkey", "list", "alice", "--scope", "sites:read"][..],
        &["passkey", "list", "alice", "--expires", "never"][..],
    ] {
        let (code, out, err) = call(args, &env);
        assert_eq!(code, EXIT_USAGE, "{args:?}");
        assert_eq!(out, "");
        assert_eq!(err.trim_end(), USAGE, "{args:?}");
    }
    let missing = "Not found (404): the account has no passkey with this id";
    let unknown = id(9);
    for args in [
        &["passkey", "get", "alice", &unknown][..],
        &["passkey", "get", "alice", "1"][..],
        &["passkey", "rename", "alice", &unknown, "Phone"][..],
        &["passkey", "delete", "alice", &unknown][..],
    ] {
        assert_eq!(failed(args, &env), missing, "{args:?}");
    }
    assert_eq!(
        failed(&["passkey", "list", "bob"], &env),
        "no account is named \"bob\""
    );
    assert!(failed(&["passkey", "list", "Bob"], &env).starts_with("\"Bob\" is not a login name: "));
    assert!(
        failed(&["passkey", "list", "alice"], &MapEnvironment::default())
            .starts_with("invalid configuration:")
    );
}

/// Every operation on stored passkeys with its host command.
const PARITY: [(&str, &str); 4] = [
    ("listPasskeys", "passkey list <login>"),
    ("getPasskey", "passkey get <login> <id>"),
    ("putPasskey", "passkey rename <login> <id> <name>"),
    ("deletePasskey", "passkey delete <login> <id>"),
];

/// Operations about passkeys without a host command: the steps of a ceremony. They need the
/// browser and the authenticator of the person by nature (WebAuthn).
const CEREMONIES: [&str; 6] = [
    "beginPasskeyLogin",
    "loginPasskey",
    "beginPasskeyStepUp",
    "stepUpPasskey",
    "beginPasskeyRegistration",
    "addPasskey",
];

#[test]
fn every_passkey_operation_has_a_host_command_or_needs_a_browser() {
    let document = serde_json::to_value(openapi::document()).unwrap();
    let mut documented = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        if !path.contains("/passkey") {
            continue;
        }
        for operation in item.as_object().unwrap().values() {
            let _new = documented.insert(operation["operationId"].as_str().unwrap().to_owned());
        }
    }
    let covered: BTreeSet<String> = PARITY
        .iter()
        .map(|(id, _command)| *id)
        .chain(CEREMONIES)
        .map(str::to_owned)
        .collect();
    assert_eq!(documented, covered);
    assert_eq!(documented.len(), 10);
    for (id, command) in PARITY {
        assert!(USAGE.contains(command), "{id}: {command}");
    }
}
