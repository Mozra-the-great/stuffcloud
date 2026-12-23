//! Tests of `stuffcloud-app secrets ...`: what it prints, its exit codes and its parity with the
//! API.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use stuffcloud_db::{Database, Preconditions, SecretAction, SecretWrite};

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

/// A database with one secret under the key `k0`, and its configuration without a key.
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
    let expected = |dry_run: bool, rewrapped: u64| json!({"dry_run": dry_run, "active_key": "k1", "rewrapped": rewrapped, "failed": 0});
    assert_eq!(answer(&["rewrap", "--dry-run"], &both), expected(true, 1));
    assert_eq!(db.secrets().unwrap(), before);
    assert_eq!(answer(&["rewrap"], &both), expected(false, 1));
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
        "1 stored secret(s) could not be opened and are unchanged; see: stuffcloud-app secrets status"
    );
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

/// What the start does with the key file.
#[test]
fn the_start_reads_the_keys_and_goes_on_with_broken_ones() {
    let (dir, db, env) = instance();
    let secret = db.secrets().unwrap().remove(0);
    let vault = load_vault(&with_keys(&env, &[("k0", 2)]), &db).unwrap();
    assert_eq!(vault.open(&secret).unwrap().expose(), CANARY);
    assert!(load_vault(&env, &db).unwrap().open(&secret).is_err());
    let broken = env.with(KEY_FILE_VARIABLE, "/keys").with_file("/keys", "x");
    assert!(load_vault(&broken, &db).unwrap().problem().is_some());
    let empty = Database::open(&dir.path().join("empty.sqlite3")).unwrap();
    let error = load_vault(&MapEnvironment::default(), &empty).unwrap_err();
    assert!(
        error.starts_with("cannot read the stored secrets: "),
        "{error}"
    );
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
const EXCEPTIONS: [(&str, &str); 1] = [(
    "putSmtp",
    "a settings group: the API and the bootstrap file; the client command comes with H-13 and reads a value from stdin or a file, never from the arguments",
)];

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
