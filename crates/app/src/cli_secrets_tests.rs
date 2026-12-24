//! Tests of `stuffcloud-app secrets ...`: what it prints, its exit codes and its parity with the
//! API.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::totp::Secret;
use stuffcloud_db::{Database, Preconditions, SecretAction, SecretWrite, TotpForm};

use super::super::{
    EXIT_FAILURE, EXIT_OK, EXIT_USAGE, USAGE, load_vault, operator_context, run,
    warn_about_exposed_key_file,
};
use crate::config::MapEnvironment;
use crate::openapi;
use crate::secrets::KEY_FILE_VARIABLE;
use crate::secrets::tests::{key_file, stored, vault};

const CANARY: &str = "canary-value-of-a-cli-test";

fn call(args: &[&str], env: &MapEnvironment) -> (u8, String, String) {
    let args: Vec<String> = std::iter::once("secrets")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args, env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

/// A database with one secret under the key `k0` and a TOTP secret in plain text, and its configuration without a key.
fn instance() -> (tempfile::TempDir, Database, MapEnvironment) {
    let dir = tempfile::tempdir().unwrap();
    let env = MapEnvironment::default()
        .with("STUFFCLOUD_APP_URL", "https://app.example.com")
        .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
    let db = Database::open(&dir.path().join("stuffcloud.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    let secret = stored(&vault(&[("k0", 2)]), "settings", "smtp", "password", CANARY);
    let _ = db
        .put_with_secrets(
            "settings",
            "smtp",
            "{}",
            &[SecretWrite {
                field: "password",
                binding: &[],
                action: SecretAction::Set(secret.sealed),
            }],
            &Preconditions::default(),
            &operator_context(false),
        )
        .unwrap();
    // An authenticator app from the time without a key: its secret is plain text.
    let alice = db
        .create_user("alice", UserKind::Person, Role::User, None, 1)
        .unwrap();
    let _started = db
        .begin_totp(alice.id, &Secret::from_bytes([5; 20]), None, 1)
        .unwrap();
    (dir, db, env)
}

fn with_keys(env: &MapEnvironment, keys: &[(&str, u8)]) -> MapEnvironment {
    env.clone()
        .with(KEY_FILE_VARIABLE, "/keys")
        .with_file("/keys", &key_file(keys))
}

#[test]
fn anything_else_is_a_usage_error() {
    for args in [
        &[][..],
        &["generate-key"],
        &["generate-key", "a", "b"],
        &["status", "x"],
        &["rewrap", "--force"],
        &["rewrap", "--dry-run", "x"],
        &["set", "password"],
    ] {
        let (code, out, err) = call(args, &MapEnvironment::default());
        assert_eq!((code, out.as_str()), (EXIT_USAGE, ""), "{args:?}");
        assert_eq!(err.trim_end(), USAGE);
    }
}

/// The words after the command are valid, the command is not: no other name reaches the secrets.
#[test]
fn only_the_command_secrets_makes_a_key() {
    for command in ["secret", "Secrets", "keys", ""] {
        let args = [command, "generate-key", "k1"].map(str::to_owned);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&args, &MapEnvironment::default(), &mut out, &mut err);
        assert_eq!(code, EXIT_USAGE, "{command:?}");
        assert!(out.is_empty(), "{command:?} printed something");
        assert_eq!(String::from_utf8(err).unwrap().trim_end(), USAGE);
    }
}

#[test]
fn a_generated_key_is_one_line_that_works() {
    // No configuration is needed: it is made before the instance has one.
    let (code, out, err) = call(&["generate-key", "k1"], &MapEnvironment::default());
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    assert_eq!(out.lines().count(), 1);
    assert!(out.starts_with("k1:"));
    let (_dir, _db, env) = instance();
    let env = env
        .with(KEY_FILE_VARIABLE, "/keys")
        .with_file("/keys", &out);
    let (code, status, _) = call(&["status"], &env);
    assert_eq!(code, EXIT_OK);
    let status: Value = serde_json::from_str(&status).unwrap();
    assert_eq!(status["active_key"], "k1");

    let (code, out, err) = call(&["generate-key", "K1"], &MapEnvironment::default());
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
    assert_eq!(
        err.trim_end(),
        "a key id has 1 to 32 of the characters a-z, 0-9 and '-'"
    );
}

#[test]
fn the_status_tells_the_counts_and_never_a_value() {
    let (_dir, _db, env) = instance();
    let (code, out, err) = call(&["status"], &with_keys(&env, &[("k1", 1), ("k0", 2)]));
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({
            "writable": true, "active_key": "k1", "unavailable": [],
            "totp": {"encrypted": 0, "plain_text": 1, "unavailable": 0, "plain_text_in_file": true},
            "keys": [
                {"id": "k1", "configured": true, "secrets": 0},
                {"id": "k0", "configured": true, "secrets": 1}
            ]
        })
    );
    // A broken key file: the document and, on stderr, what is wrong with it.
    let broken = env
        .with(KEY_FILE_VARIABLE, "/keys")
        .with_file("/keys", CANARY);
    let (code, out, err) = call(&["status"], &broken);
    assert_eq!(code, EXIT_FAILURE);
    assert!(out.contains("\"key_invalid\""), "{out}");
    assert!(
        err.starts_with("STUFFCLOUD_SECRETS_KEY_FILE: line 1: "),
        "{err}"
    );
    assert!(!out.contains(CANARY) && !err.contains(CANARY));
}

#[test]
fn a_key_is_replaced_without_entering_the_secret_again() {
    let (_dir, db, env) = instance();
    let both = with_keys(&env, &[("k1", 1), ("k0", 2)]);
    let before = db.secrets().unwrap();
    let answer = |args: &[&str], env: &MapEnvironment| {
        let (code, out, err) = call(args, env);
        assert_eq!((code, err.as_str()), (EXIT_OK, ""));
        serde_json::from_str::<Value>(&out).unwrap()
    };
    let expected = |dry_run: bool, rewrapped: u64| json!({"dry_run": dry_run, "active_key": "k1", "rewrapped": rewrapped, "failed": 0, "plain_text_in_file": dry_run});
    assert_eq!(answer(&["rewrap", "--dry-run"], &both), expected(true, 2));
    assert_eq!(db.secrets().unwrap(), before);
    assert_eq!(answer(&["rewrap"], &both), expected(false, 2));
    assert_eq!(answer(&["rewrap"], &both), expected(false, 0));
    let new = vault(&[("k1", 1)]);
    assert_eq!(
        new.open(&db.secrets().unwrap()[0]).unwrap().expose(),
        CANARY
    );
}

#[test]
fn a_rewrap_that_cannot_work_fails_and_changes_nothing() {
    let (_dir, db, env) = instance();
    let before = db.secrets().unwrap();
    // The old key is missing.
    let (code, out, err) = call(&["rewrap"], &with_keys(&env, &[("k1", 1)]));
    assert_eq!(code, EXIT_FAILURE);
    assert!(out.contains("\"failed\": 1"), "{out}");
    assert_eq!(
        err.trim_end(),
        "1 stored secret(s) could not be opened and are unchanged: configure the key they were encrypted under. Before you enter one again, check the settings it belongs to (for the SMTP password host, port and security): somebody may have changed them, and the new one is sent to that server. See: stuffcloud-app secrets status"
    );
    // The key itself in place of the path of its file: the variable is named, the text is not repeated.
    for command in ["status", "rewrap"] {
        let pasted = env.clone().with(KEY_FILE_VARIABLE, CANARY);
        let (code, out, err) = call(&[command], &pasted);
        assert_eq!(code, EXIT_FAILURE);
        assert_eq!(
            err.trim_end(),
            "STUFFCLOUD_SECRETS_KEY_FILE: cannot read the file it names: entity not found"
        );
        assert!(!out.contains(CANARY));
    }
    // No key at all, and a broken one.
    let (code, out, err) = call(&["rewrap"], &env);
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
    assert!(err.starts_with("Secrets not configured (409): "), "{err}");
    let broken = env.with(KEY_FILE_VARIABLE, "/keys").with_file("/keys", "x");
    let (code, out, err) = call(&["rewrap"], &broken);
    assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
    assert!(
        err.starts_with("STUFFCLOUD_SECRETS_KEY_FILE: line 1: "),
        "{err}"
    );
    assert_eq!(db.secrets().unwrap(), before);
    // Without a database: the usual sentence.
    for command in ["status", "rewrap"] {
        let (code, _, err) = call(&[command], &MapEnvironment::default());
        assert_eq!(code, EXIT_FAILURE);
        assert!(err.starts_with("invalid configuration:"), "{err}");
    }
}

/// A new key with the id of the old one (#366): the stored password does not open, and the command says
/// so every time. The TOTP secret was plain text and is encrypted by the first real run.
#[test]
fn a_rewrap_with_another_key_of_the_same_id_fails() {
    let (_dir, db, env) = instance();
    let before = db.secrets().unwrap();
    let reused = with_keys(&env, &[("k0", 3)]);
    for (args, rewrapped) in [
        (&["rewrap", "--dry-run"][..], 1),
        (&["rewrap"], 1),
        (&["rewrap"], 0),
    ] {
        let (code, out, err) = call(args, &reused);
        assert_eq!(code, EXIT_FAILURE, "{args:?}");
        let result: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            (&result["rewrapped"], &result["failed"]),
            (&json!(rewrapped), &json!(1))
        );
        assert!(
            err.starts_with("1 stored secret(s) could not be opened"),
            "{err}"
        );
    }
    assert_eq!(db.secrets().unwrap(), before);
}

/// #373: a rewrap says once that somebody else wrote a secret in plain text, together with what else is
/// wrong, and encrypts it.
#[test]
fn a_rewrap_names_plain_text_that_the_app_did_not_write() {
    let (dir, _db, env) = instance();
    let both = with_keys(&env, &[("k1", 1), ("k0", 2)]);
    assert_eq!(call(&["rewrap"], &both).0, EXIT_OK);
    let other = rusqlite::Connection::open(dir.path().join("stuffcloud.sqlite3")).unwrap();
    let text = Secret::from_bytes([6; 20]).to_base32();
    let plant = || {
        other
            .execute("UPDATE credentials SET data = ?1", [&text])
            .unwrap()
    };
    let _rows = plant();
    for args in [&["rewrap", "--dry-run"][..], &["rewrap"]] {
        let (code, out, err) = call(args, &both);
        assert_eq!(code, EXIT_FAILURE);
        assert!(out.contains("\"rewrapped\": 1"), "{out}");
        assert_eq!(err.lines().count(), 1, "{err}");
        assert!(err.starts_with("1 TOTP secret(s) are in plain text although"));
    }
    let (code, _, err) = call(&["rewrap"], &both);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    let _rows = plant();
    let (_, _, err) = call(&["rewrap"], &with_keys(&env, &[("k1", 3)]));
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 2, "{err}");
    assert!(lines[0].starts_with("1 TOTP secret(s) are in plain text"));
    assert!(lines[1].starts_with("1 stored secret(s) could not be opened"));
}

/// #373: the operator's reset needs no key: the way out for somebody without recovery codes.
#[test]
fn the_second_factor_is_reset_when_the_key_is_lost() {
    let (_dir, db, env) = instance();
    let _vault = load_vault(&with_keys(&env, &[("k0", 2)]), &db).unwrap();
    let alice = db.totp_secrets().unwrap().remove(0);
    assert!(matches!(alice.form, TotpForm::Sealed(_)));
    for env in [with_keys(&env, &[("k9", 9)]), env.clone()] {
        assert!(
            alice
                .unavailable(&crate::secrets::Vault::from_env(&env))
                .is_some()
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = run(
            &["2fa-status".to_owned(), "alice".to_owned()],
            &env,
            &mut out,
            &mut err,
        );
        assert_eq!(status, EXIT_OK);
    }
    let lost = with_keys(&env, &[("k9", 9)]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let reset = run(
        &["2fa-reset".to_owned(), "alice".to_owned()],
        &lost,
        &mut out,
        &mut err,
    );
    assert_eq!(reset, EXIT_OK, "{}", String::from_utf8_lossy(&err));
    assert!(
        String::from_utf8(out)
            .unwrap()
            .starts_with("the second factor of \"alice\" is off")
    );
    assert_eq!(db.totp_secrets().unwrap(), []);
}

#[test]
fn a_file_that_cannot_be_cleaned_makes_the_command_fail() {
    let (dir, db, env) = instance();
    let mut other = rusqlite::Connection::open(dir.path().join("stuffcloud.sqlite3")).unwrap();
    // A reader of the state before keeps the write-ahead log from being emptied.
    let reading = other.transaction().unwrap();
    let _users: i64 = reading
        .query_row("SELECT count(*) FROM users", [], |row| row.get(0))
        .unwrap();
    let both = with_keys(&env, &[("k1", 1), ("k0", 2)]);
    let (code, _, err) = call(&["rewrap", "--dry-run"], &both);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    let (code, out, err) = call(&["rewrap"], &both);
    assert_eq!(code, EXIT_FAILURE);
    assert!(out.contains("\"plain_text_in_file\": true"));
    assert_eq!(err.trim_end(), super::PLAIN_TEXT_LEFT);
    assert!(db.has_plain_text().unwrap());
    reading.commit().unwrap();
    let (code, _, err) = call(&["rewrap"], &both);
    assert_eq!((code, err.as_str()), (EXIT_OK, ""));
    assert!(!db.has_plain_text().unwrap());
}

/// What the start does with the key file.
#[test]
fn the_start_reads_the_keys_and_goes_on_with_broken_ones() {
    let (dir, db, env) = instance();
    let secret = db.secrets().unwrap().remove(0);
    assert!(load_vault(&env, &db).unwrap().open(&secret).is_err());
    assert_eq!(db.totp_secrets().unwrap()[0].form, TotpForm::Plain);
    let vault = load_vault(&with_keys(&env, &[("k0", 2)]), &db).unwrap();
    assert!(matches!(
        db.totp_secrets().unwrap()[0].form,
        TotpForm::Sealed(_)
    ));
    assert_eq!(vault.open(&secret).unwrap().expose(), CANARY);
    assert!(load_vault(&env, &db).unwrap().open(&secret).is_err());
    let broken = env.with(KEY_FILE_VARIABLE, "/keys").with_file("/keys", "x");
    assert!(load_vault(&broken, &db).unwrap().problem().is_some());
    let empty = Database::open(&dir.path().join("empty.sqlite3")).unwrap();
    for (env, expected) in [
        (
            MapEnvironment::default(),
            "cannot read the stored secrets: ",
        ),
        (
            with_keys(&MapEnvironment::default(), &[("k1", 1)]),
            "cannot encrypt the TOTP secrets: ",
        ),
    ] {
        let error = load_vault(&env, &empty).unwrap_err();
        assert!(error.starts_with(expected), "{error}");
    }
}

#[test]
fn a_key_file_others_can_read_is_reported() {
    let env = |path: &std::path::Path| {
        MapEnvironment::default().with(KEY_FILE_VARIABLE, path.to_str().unwrap())
    };
    assert!(!warn_about_exposed_key_file(&MapEnvironment::default()));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keys");
    assert!(!warn_about_exposed_key_file(&env(&path)));
    std::fs::write(&path, key_file(&[("k1", 1)])).unwrap();
    #[cfg(unix)]
    for (mode, reported) in [(0o600, false), (0o400, false), (0o640, true), (0o604, true)] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(
            warn_about_exposed_key_file(&env(&path)),
            reported,
            "{mode:o}"
        );
    }
}

/// Operations about secrets and the host command that does the same.
const PARITY: [(&str, &str); 2] = [
    ("getSecretsStatus", "secrets status"),
    ("rewrapSecrets", "secrets rewrap [--dry-run]"),
];

/// Operations that take or keep a secret value without a host command, each with its reason.
const EXCEPTIONS: [(&str, &str); 2] = [("putSmtp", SETTINGS_GROUP), ("putOidc", SETTINGS_GROUP)];
const SETTINGS_GROUP: &str = "a settings group: the API and the bootstrap file; the client command comes with H-13 and reads a value from stdin or a file, never from the arguments";

#[test]
fn every_secrets_operation_has_a_host_command() {
    let document = serde_json::to_value(openapi::document()).unwrap();
    let mut documented = BTreeSet::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        for operation in item.as_object().unwrap().values() {
            let body = operation["requestBody"].to_string();
            let takes_a_secret = body.split("schemas/").skip(1).any(|rest| {
                let name = rest.split('"').next().unwrap();
                document["components"]["schemas"][name]
                    .to_string()
                    .contains("schemas/SecretField")
            });
            if path.contains("/secrets") || takes_a_secret {
                let _new = documented.insert(operation["operationId"].as_str().unwrap().to_owned());
            }
        }
    }
    let covered: BTreeSet<String> = PARITY
        .iter()
        .chain(&EXCEPTIONS)
        .map(|(id, _)| (*id).to_owned())
        .collect();
    assert_eq!(documented, covered);
    for (id, command) in PARITY {
        assert!(USAGE.contains(command), "{id}: {command}");
    }
}
