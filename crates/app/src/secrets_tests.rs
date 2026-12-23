//! Unit tests of the vault: reading the key file, encrypting with a fresh nonce, what is said about
//! unavailable secrets, and encrypting again on a real database. Keys are one byte, 32 times.

use std::collections::BTreeSet;

use serde_json::json;
use stuffcloud_db::Preconditions;

use super::*;
use crate::config::MapEnvironment;

const CANARY: &str = "canary-value-of-a-unit-test";

/// The text of a key file with these artificial keys.
pub(crate) fn key_file(keys: &[(&str, u8)]) -> String {
    let mut text = String::new();
    for (id, byte) in keys {
        text.push_str(&key_line(id, &[*byte; KEY_BYTES]).unwrap());
        text.push('\n');
    }
    text
}

/// A vault with these artificial keys.
pub(crate) fn vault(keys: &[(&str, u8)]) -> Vault {
    let env = MapEnvironment::default()
        .with(KEY_FILE_VARIABLE, "/run/secrets/keys")
        .with_file("/run/secrets/keys", &key_file(keys));
    let vault = Vault::from_env(&env);
    assert_eq!(vault.problem(), None);
    vault
}

/// A secret as the database holds it, sealed by `vault`.
pub(crate) fn stored(
    vault: &Vault,
    kind: &str,
    key: &str,
    field: &str,
    value: &str,
) -> StoredSecret {
    let place = Place { kind, key, field };
    StoredSecret {
        kind: kind.to_owned(),
        key: key.to_owned(),
        field: field.to_owned(),
        version: 1,
        set_at: 1_000,
        sealed: vault.seal(&place, &Secret::new(value.to_owned())).unwrap(),
    }
}

fn smtp_password(vault: &Vault) -> StoredSecret {
    stored(vault, "settings", "smtp", "password", CANARY)
}

fn invalid(env: &MapEnvironment) -> String {
    let vault = Vault::from_env(env);
    assert_eq!(vault.keyring().unwrap_err(), Unavailable::KeyInvalid);
    vault.problem().unwrap().to_owned()
}

#[test]
fn no_key_is_no_problem_but_nothing_can_be_stored() {
    let empty = MapEnvironment::default()
        .with(KEY_VARIABLE, "")
        .with(KEY_FILE_VARIABLE, "");
    for env in [MapEnvironment::default(), empty] {
        let vault = Vault::from_env(&env);
        assert_eq!(vault.problem(), None);
        assert_eq!(vault.keyring().unwrap_err(), Unavailable::KeyNotConfigured);
    }
}

#[test]
fn the_keys_come_from_the_file_or_the_variable() {
    let from_variable = Vault::from_env(
        &MapEnvironment::default().with(KEY_VARIABLE, &key_file(&[("k1", 1), ("k0", 2)])),
    );
    let sealed = smtp_password(&vault(&[("k1", 1)]));
    assert_eq!(from_variable.open(&sealed).unwrap().expose(), CANARY);
    assert_eq!(from_variable.keyring().unwrap().active_id(), "k1");
}

#[test]
fn a_key_that_is_not_usable_says_why_without_repeating_it() {
    let both = MapEnvironment::default()
        .with(KEY_VARIABLE, &key_file(&[("k1", 1)]))
        .with(KEY_FILE_VARIABLE, "/keys")
        .with_file("/keys", &key_file(&[("k1", 1)]));
    assert_eq!(
        invalid(&both),
        "set either STUFFCLOUD_SECRETS_KEY or STUFFCLOUD_SECRETS_KEY_FILE, not both"
    );
    let missing = MapEnvironment::default().with(KEY_FILE_VARIABLE, "/keys");
    assert_eq!(
        invalid(&missing),
        "STUFFCLOUD_SECRETS_KEY_FILE: cannot read the file \"/keys\": entity not found"
    );
    let empty = missing.clone().with_file("/keys", "\n");
    assert_eq!(
        invalid(&empty),
        "STUFFCLOUD_SECRETS_KEY_FILE: there is no key in it"
    );
    let wrong = MapEnvironment::default().with(KEY_VARIABLE, CANARY);
    assert_eq!(
        invalid(&wrong),
        "STUFFCLOUD_SECRETS_KEY: line 1: expected <key id>:<base64 of 32 random bytes>"
    );
    assert!(!format!("{:?}", Vault::from_env(&wrong)).contains(CANARY));
}

#[test]
fn the_reasons_are_sentences_and_stable_names() {
    for (reason, name, text) in [
        (
            Unavailable::KeyNotConfigured,
            "key_not_configured",
            "the instance has no secrets key",
        ),
        (
            Unavailable::KeyInvalid,
            "key_invalid",
            "the secrets key of the instance is not valid",
        ),
        (
            Unavailable::KeyMissing,
            "key_missing",
            "the key it was encrypted under is not in the key file",
        ),
        (
            Unavailable::CannotDecrypt,
            "cannot_decrypt",
            "it does not decrypt (another key with the same id, or changed bytes)",
        ),
    ] {
        assert_eq!(serde_json::to_value(reason).unwrap(), json!(name));
        assert_eq!(reason.to_string(), text);
    }
}

#[test]
fn every_value_gets_a_nonce_of_its_own() {
    let vault = vault(&[("k1", 1)]);
    let sealed: Vec<Sealed> = (0..64).map(|_| smtp_password(&vault).sealed).collect();
    let nonces: BTreeSet<_> = sealed.iter().map(|sealed| sealed.nonce).collect();
    let ciphertexts: BTreeSet<_> = sealed.iter().map(|sealed| &sealed.ciphertext).collect();
    assert_eq!((nonces.len(), ciphertexts.len()), (64, 64));
    assert!(!nonces.contains(&[0; NONCE_BYTES]));
}

#[test]
fn without_a_key_nothing_is_sealed_and_the_answer_says_so() {
    let place = Place {
        kind: "settings",
        key: "smtp",
        field: "password",
    };
    let failure = Vault::without_key()
        .seal(&place, &Secret::new(CANARY.to_owned()))
        .unwrap_err();
    assert_eq!(
        failure,
        SealFailure::Unavailable(Unavailable::KeyNotConfigured)
    );
    let problem = Problem::from(failure);
    assert_eq!(problem.kind(), ProblemKind::SecretsNotConfigured);
    assert_eq!(
        problem.body().detail.as_deref(),
        Some(
            "no secret can be stored: the instance has no secrets key; use a \"ref\" to a deployment variable, or ask the operator to set STUFFCLOUD_SECRETS_KEY_FILE"
        )
    );
    let internal = Problem::from(SealFailure::Failed("the cause".to_owned()));
    assert_eq!(internal.kind(), ProblemKind::Internal);
    assert!(!format!("{:?}", internal.body()).contains("the cause"));
}

#[test]
fn a_secret_moved_to_another_place_does_not_open() {
    let vault = vault(&[("k1", 1)]);
    let mut moved = smtp_password(&vault);
    assert!(vault.open(&moved).is_ok());
    moved.key = "oidc".to_owned();
    assert_eq!(vault.open(&moved), Err(Unavailable::CannotDecrypt));
}

#[test]
fn the_meta_of_a_secret_says_when_and_whether_it_opens() {
    let keys = vault(&[("k1", 1)]);
    let secrets = [smtp_password(&keys)];
    let meta =
        |vault: &Vault| serde_json::to_value(secrets_meta(vault, &secrets).unwrap()).unwrap();
    assert_eq!(
        meta(&keys),
        json!({"password": {"state": "available", "set_at": "1970-01-01T00:00:01Z", "key_id": "k1"}})
    );
    assert_eq!(
        meta(&Vault::without_key()),
        json!({"password": {
            "state": "unavailable", "reason": "key_not_configured",
            "set_at": "1970-01-01T00:00:01Z", "key_id": "k1"
        }})
    );
    let mut corrupt = smtp_password(&keys);
    corrupt.set_at = i64::MAX;
    assert_eq!(
        secrets_meta(&keys, &[corrupt]).unwrap_err().kind(),
        ProblemKind::Internal
    );
}

#[test]
fn changes_have_the_names_of_the_api() {
    for (change, name) in [
        (SecretChange::Set, "set"),
        (SecretChange::Replaced, "replaced"),
        (SecretChange::Kept, "kept"),
        (SecretChange::Cleared, "cleared"),
    ] {
        let change = SecretFieldChange::from(SecretEffect {
            field: "password",
            change,
        });
        assert_eq!(
            serde_json::to_value(change).unwrap(),
            json!({"pointer": "/password", "change": name})
        );
    }
}

#[test]
fn refusals_name_the_fields() {
    let nothing = refused(&SecretRefusal::NothingStored { field: "password" });
    assert_eq!(nothing.kind(), ProblemKind::ValidationFailed);
    assert_eq!(
        nothing.body().errors[0].pointer.as_str(),
        "/password/stored"
    );
    let bound = refused(&SecretRefusal::NeedsReentry {
        field: "password",
        changed: vec!["host", "port"],
    });
    assert_eq!(bound.kind(), ProblemKind::SecretNeedsReentry);
    assert_eq!(
        bound.body().detail.as_deref(),
        Some(
            "the stored password belongs to the current host and port; to change that, send the password again (a \"value\") or use a \"ref\""
        )
    );
}

#[test]
fn the_status_counts_per_key() {
    let old = vault(&[("k0", 2)]);
    let both = vault(&[("k1", 1), ("k0", 2)]);
    let secrets = [
        stored(&old, "settings", "a", "x", "1"),
        stored(&old, "settings", "b", "x", "2"),
        stored(&both, "settings", "c", "x", "3"),
    ];
    assert_eq!(
        serde_json::to_value(status(&both, &secrets)).unwrap(),
        json!({
            "writable": true, "active_key": "k1", "unavailable": [],
            "keys": [
                {"id": "k1", "configured": true, "secrets": 1},
                {"id": "k0", "configured": true, "secrets": 2}
            ]
        })
    );
    let gone = |key: &str, reason: &str| json!({"kind": "settings", "key": key, "field": "x", "reason": reason});
    assert_eq!(
        serde_json::to_value(status(&vault(&[("k1", 1)]), &secrets)).unwrap(),
        json!({
            "writable": true, "active_key": "k1",
            "unavailable": [gone("a", "key_missing"), gone("b", "key_missing")],
            "keys": [
                {"id": "k1", "configured": true, "secrets": 1},
                {"id": "k0", "configured": false, "secrets": 2}
            ]
        })
    );
    assert_eq!(
        serde_json::to_value(status(&Vault::without_key(), &secrets[..1])).unwrap(),
        json!({
            "writable": false, "reason": "key_not_configured",
            "unavailable": [gone("a", "key_not_configured")],
            "keys": [{"id": "k0", "configured": false, "secrets": 1}]
        })
    );
}

/// A database with one secret under each of these vaults.
fn database(vaults: &[&Vault]) -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("s.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    for (number, vault) in vaults.iter().enumerate() {
        let key = format!("group-{number}");
        let secret = stored(vault, "settings", &key, "x", CANARY);
        let _ = db
            .put_with_secrets(
                "settings",
                &key,
                "{}",
                &[SecretWrite {
                    field: "x",
                    binding: &[],
                    action: SecretAction::Set(secret.sealed),
                }],
                &Preconditions::default(),
                &ctx(false),
            )
            .unwrap();
    }
    (dir, db)
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: 1,
        actor: None,
        dry_run,
    }
}

#[test]
fn rewrapping_moves_every_secret_to_the_active_key() {
    let old = vault(&[("k0", 2)]);
    let both = vault(&[("k1", 1), ("k0", 2)]);
    let lost = vault(&[("k9", 9)]);
    let (_dir, db) = database(&[&old, &both, &lost, &old]);
    let before = db.secrets().unwrap();
    let expected = |dry_run, rewrapped| RewrapResult {
        dry_run,
        active_key: "k1".to_owned(),
        rewrapped,
        failed: 1,
    };
    assert_eq!(rewrap(&db, &both, &ctx(true)).unwrap(), expected(true, 2));
    assert_eq!(db.secrets().unwrap(), before);
    assert_eq!(rewrap(&db, &both, &ctx(false)).unwrap(), expected(false, 2));
    // The old key can go now: everything but the lost one opens with the new key alone.
    let new = vault(&[("k1", 1)]);
    let after = db.secrets().unwrap();
    for (secret, is_lost) in after.iter().zip([false, false, true, false]) {
        match new.open(secret) {
            Ok(value) => assert!(!is_lost && value.expose() == CANARY),
            Err(reason) => assert!(is_lost && reason == Unavailable::KeyMissing),
        }
    }
    assert_eq!(after[2], before[2], "never touched");
    assert_ne!(after[0].sealed.nonce, before[0].sealed.nonce);
    // Repeating it is fine.
    assert_eq!(rewrap(&db, &both, &ctx(false)).unwrap(), expected(false, 0));
}

#[test]
fn rewrapping_without_a_usable_key_changes_nothing() {
    let old = vault(&[("k0", 2)]);
    let (_dir, db) = database(&[&old]);
    let before = db.secrets().unwrap();
    let error = rewrap(&db, &Vault::without_key(), &ctx(false)).unwrap_err();
    assert!(matches!(
        error,
        RewrapError::Unavailable(Unavailable::KeyNotConfigured)
    ));
    assert_eq!(
        Problem::from(error).kind(),
        ProblemKind::SecretsNotConfigured
    );
    assert_eq!(db.secrets().unwrap(), before);
    assert_eq!(
        Problem::from(RewrapError::Database(DbError::Poisoned)).kind(),
        ProblemKind::Internal
    );
}

#[test]
fn a_generated_line_is_a_key_file_and_never_the_same_twice() {
    let first = generate_key("2026-12").unwrap().unwrap();
    let second = generate_key("2026-12").unwrap().unwrap();
    assert_ne!(first, second);
    assert_eq!(Keyring::parse(&first).unwrap().active_id(), "2026-12");
    assert_eq!(generate_key("Not An Id").unwrap(), None);
}

#[test]
fn the_log_has_a_line_for_a_bad_key_and_for_each_unavailable_secret() {
    let keys = vault(&[("k1", 1)]);
    let secrets = [smtp_password(&keys), smtp_password(&keys)];
    assert_eq!(log_problems(&keys, &secrets), 0);
    assert_eq!(log_problems(&Vault::without_key(), &[]), 0);
    assert_eq!(log_problems(&Vault::without_key(), &secrets), 2);
    let broken = Vault::from_env(&MapEnvironment::default().with(KEY_VARIABLE, "x"));
    assert_eq!(log_problems(&broken, &[]), 1);
    assert_eq!(log_problems(&broken, &secrets), 3);
}
