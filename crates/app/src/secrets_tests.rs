//! Unit tests of the vault: reading the key file, encrypting with a fresh nonce, what is said about
//! unavailable secrets, and encrypting again on a real database. Keys are one byte, 32 times.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::json;
use stuffcloud_core::secret::binding_of;
use stuffcloud_core::session::{Role, UserKind};
use stuffcloud_core::totp;
use stuffcloud_db::{Enrolment, Preconditions};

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

/// A secret of a resource with the body `{}` as the database holds it, sealed by `vault`.
pub(crate) fn stored(
    vault: &Vault,
    kind: &str,
    key: &str,
    field: &str,
    value: &str,
) -> StoredSecret {
    stored_with(vault, [kind, key, field], "{}", value)
}

/// A secret of a resource with the body `body` as the database holds it, sealed by `vault`.
pub(crate) fn stored_with(
    vault: &Vault,
    [kind, key, field]: [&str; 3],
    body: &str,
    value: &str,
) -> StoredSecret {
    let bound = bound_values(body, binding_of(kind, key, field));
    let place = Place {
        kind,
        key,
        field,
        bound: &bound,
    };
    StoredSecret {
        kind: kind.to_owned(),
        key: key.to_owned(),
        field: field.to_owned(),
        version: 1,
        set_at: 1_000,
        sealed: vault.seal(&place, &Secret::new(value.to_owned())).unwrap(),
        bound,
    }
}

fn smtp_password(vault: &Vault) -> StoredSecret {
    stored(vault, "settings", "smtp", "password", CANARY)
}

/// The secrets of resources alone.
fn only(secrets: &[StoredSecret]) -> Stored {
    Stored {
        secrets: secrets.to_vec(),
        ..Stored::default()
    }
}

fn no_totp() -> serde_json::Value {
    json!({"encrypted": 0, "plain_text": 0, "unavailable": 0, "plain_text_in_file": false})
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
        "STUFFCLOUD_SECRETS_KEY_FILE: cannot read the file it names: entity not found"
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
    // The key itself where the path of its file belongs.
    let pasted = MapEnvironment::default().with(KEY_FILE_VARIABLE, CANARY);
    assert!(!invalid(&pasted).contains(CANARY));
    assert!(!format!("{:?}", Vault::from_env(&pasted)).contains(CANARY));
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
        bound: "[]",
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
    let mut redirected = smtp_password(&vault);
    redirected.bound = r#"[["host","smtp.example.net"]]"#.to_owned();
    assert_eq!(vault.open(&redirected), Err(Unavailable::CannotDecrypt));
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
        serde_json::to_value(status(&both, &only(&secrets))).unwrap(),
        json!({
            "writable": true, "active_key": "k1", "unavailable": [], "totp": no_totp(),
            "keys": [
                {"id": "k1", "configured": true, "secrets": 1},
                {"id": "k0", "configured": true, "secrets": 2}
            ]
        })
    );
    let gone = |key: &str, reason: &str| json!({"kind": "settings", "key": key, "field": "x", "reason": reason});
    assert_eq!(
        serde_json::to_value(status(&vault(&[("k1", 1)]), &only(&secrets))).unwrap(),
        json!({
            "writable": true, "active_key": "k1", "totp": no_totp(),
            "unavailable": [gone("a", "key_missing"), gone("b", "key_missing")],
            "keys": [
                {"id": "k1", "configured": true, "secrets": 1},
                {"id": "k0", "configured": false, "secrets": 2}
            ]
        })
    );
    assert_eq!(
        serde_json::to_value(status(&Vault::without_key(), &only(&secrets[..1]))).unwrap(),
        json!({
            "writable": false, "reason": "key_not_configured", "totp": no_totp(),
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
        // A new database counts as "not looked at yet"; the first real run does.
        plain_text_in_file: dry_run,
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

/// A new key with the id of the old one: every secret under it has stopped working, the ones of
/// authenticator apps too, and a rewrap says so instead of reporting success (#366).
#[test]
fn a_key_that_reuses_an_id_makes_every_secret_under_it_fail() {
    let old = vault(&[("k1", 1)]);
    let (_dir, db) = database(&[&old, &old]);
    db.set_cipher(Arc::new(vault(&[("k1", 1)])));
    enrol(&db, &["alice", "bob", "carol"]);
    let before = Stored::read(&db).unwrap();
    let reused = vault(&[("k1", 5)]);
    for dry_run in [true, false] {
        let result = rewrap(&db, &reused, &ctx(dry_run)).unwrap();
        assert_eq!((result.rewrapped, result.failed), (0, 5));
    }
    let after = Stored::read(&db).unwrap();
    assert_eq!(after.unavailable_count(&reused), 5);
    assert_eq!((after.secrets, after.totp), (before.secrets, before.totp));
    let result = rewrap(&db, &old, &ctx(false)).unwrap();
    assert_eq!((result.rewrapped, result.failed), (0, 0));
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

/// A database with a pending authenticator app for each of these accounts, made with `keys`.
fn accounts(keys: Vault, logins: &[&str]) -> (tempfile::TempDir, Database) {
    let (dir, db) = database(&[]);
    db.set_cipher(Arc::new(keys));
    enrol(&db, logins);
    (dir, db)
}

fn enrol(db: &Database, logins: &[&str]) {
    for login in logins {
        let user = db
            .create_user(login, UserKind::Person, Role::User, None, 1)
            .unwrap();
        assert_eq!(
            db.begin_totp(user.id, &totp::Secret::from_bytes([5; 20]), None, 1)
                .unwrap(),
            Enrolment::Started
        );
    }
}

fn totp_status(db: &Database, keys: &Vault) -> TotpSecretsStatus {
    status(keys, &Stored::read(db).unwrap()).totp
}

/// The number of secrets under each key.
fn counts(db: &Database, keys: &Vault) -> Vec<(String, u64)> {
    status(keys, &Stored::read(db).unwrap())
        .keys
        .into_iter()
        .map(|key| (key.id, key.secrets))
        .collect()
}

const fn totp_counts(
    encrypted: u64,
    plain_text: u64,
    unavailable: u64,
    plain_text_in_file: bool,
) -> TotpSecretsStatus {
    TotpSecretsStatus {
        encrypted,
        plain_text,
        unavailable,
        plain_text_in_file,
    }
}

#[test]
fn the_start_encrypts_plain_totp_secrets_and_cleans_the_file() {
    let (_dir, db) = accounts(Vault::without_key(), &["alice", "bob"]);
    let keys = vault(&[("k1", 1)]);
    let broken = Vault::from_env(&MapEnvironment::default().with(KEY_VARIABLE, "x"));
    for unusable in [&Vault::without_key(), &broken] {
        assert_eq!(protect_totp(&db, unusable, &ctx(false)).unwrap(), 0);
        assert_eq!(totp_status(&db, &keys), totp_counts(0, 2, 0, true));
    }
    assert_eq!(protect_totp(&db, &keys, &ctx(false)).unwrap(), 2);
    assert_eq!(totp_status(&db, &keys), totp_counts(2, 0, 0, false));
    assert_eq!(protect_totp(&db, &keys, &ctx(false)).unwrap(), 0);
}

#[test]
fn a_new_key_takes_the_totp_secrets_over_with_a_rewrap() {
    let (_dir, db) = accounts(vault(&[("k1", 1)]), &["alice", "bob"]);
    let both = vault(&[("k2", 2), ("k1", 1)]);
    // The start leaves an older key alone; the counts per key say when it can go.
    assert_eq!(protect_totp(&db, &both, &ctx(false)).unwrap(), 0);
    let expected = |new, old| [("k2".to_owned(), new), ("k1".to_owned(), old)];
    assert_eq!(counts(&db, &both), expected(0, 2));
    let new = vault(&[("k2", 2)]);
    assert_eq!(totp_status(&db, &new), totp_counts(2, 0, 2, false));
    assert_eq!(Stored::read(&db).unwrap().unavailable_count(&new), 2);
    let result = |dry_run, rewrapped, failed| RewrapResult {
        dry_run,
        active_key: "k2".to_owned(),
        rewrapped,
        failed,
        plain_text_in_file: false,
    };
    assert_eq!(rewrap(&db, &new, &ctx(false)).unwrap(), result(false, 0, 2));
    assert_eq!(rewrap(&db, &both, &ctx(true)).unwrap(), result(true, 2, 0));
    assert_eq!(
        rewrap(&db, &both, &ctx(false)).unwrap(),
        result(false, 2, 0)
    );
    assert_eq!(counts(&db, &both), expected(2, 0));
    assert_eq!(totp_status(&db, &new), totp_counts(2, 0, 0, false));
}

#[test]
fn a_rewrap_encrypts_plain_totp_secrets_too_and_counts_all_kinds() {
    let old = vault(&[("k0", 2)]);
    let (_dir, db) = database(&[&old]);
    enrol(&db, &["alice"]);
    let both = vault(&[("k1", 1), ("k0", 2)]);
    let result = |dry_run, rewrapped, plain_text_in_file| RewrapResult {
        dry_run,
        active_key: "k1".to_owned(),
        rewrapped,
        failed: 0,
        plain_text_in_file,
    };
    assert_eq!(
        rewrap(&db, &both, &ctx(true)).unwrap(),
        result(true, 2, true)
    );
    assert_eq!(
        rewrap(&db, &both, &ctx(false)).unwrap(),
        result(false, 2, false)
    );
    let stored = Stored::read(&db).unwrap();
    assert_eq!(stored.unavailable_count(&both), 0);
    // One of each kind.
    assert_eq!(stored.unavailable_count(&old), 2);
}

#[test]
fn a_file_in_use_is_cleaned_by_the_next_run() {
    let (dir, db) = accounts(Vault::without_key(), &["alice"]);
    let keys = vault(&[("k1", 1)]);
    let _encrypted = rewrap_totp(&db, &keys, TotpRewrap::PlainText, &ctx(false)).unwrap();
    // Another process in the middle of a write: the clean-up waits for the busy timeout and gives
    // up, the data stays.
    let mut other = rusqlite::Connection::open(dir.path().join("s.sqlite3")).unwrap();
    let writing = other
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    assert!(clean_file(&db));
    writing.rollback().unwrap();
    assert!(!clean_file(&db));
}

#[test]
fn the_log_has_a_line_for_each_problem() {
    let keys = vault(&[("k1", 1)]);
    let secrets = only(&[smtp_password(&keys), smtp_password(&keys)]);
    let nothing = Stored::default();
    assert_eq!(log_problems(&keys, &nothing), 0);
    assert_eq!(log_problems(&keys, &secrets), 0);
    // Without a key: that TOTP secrets are plain text, whether there are some or not.
    assert_eq!(log_problems(&Vault::without_key(), &nothing), 1);
    assert_eq!(log_problems(&Vault::without_key(), &secrets), 3);
    let broken = Vault::from_env(&MapEnvironment::default().with(KEY_VARIABLE, "x"));
    assert_eq!(log_problems(&broken, &nothing), 1);
    assert_eq!(log_problems(&broken, &secrets), 3);
    // One line for all accounts that cannot use their app.
    let (_dir, db) = accounts(vault(&[("k1", 1)]), &["alice", "bob"]);
    let stored = Stored::read(&db).unwrap();
    assert_eq!(log_problems(&keys, &stored), 0);
    assert_eq!(log_problems(&vault(&[("k2", 2)]), &stored), 1);
    assert_eq!(log_problems(&broken, &stored), 2);
    assert_eq!(log_problems(&Vault::without_key(), &stored), 2);
}

/// #373: plain text that turns up later was not written by the app: it is named once, before it is
/// encrypted, by the start and by a rewrap.
#[test]
fn plain_text_from_elsewhere_is_named_and_then_encrypted() {
    let names: Vec<String> = (0..11).map(|n| format!("user{n}")).collect();
    let logins: Vec<&str> = names.iter().map(String::as_str).collect();
    let (dir, db) = accounts(Vault::without_key(), &logins);
    let keys = vault(&[("k1", 1)]);
    // From the time without a key: nothing to say.
    assert!(!warn_about_foreign_plain_totp(&db).unwrap());
    assert_eq!(protect_totp(&db, &keys, &ctx(false)).unwrap(), 11);
    assert_eq!(foreign_plain_totp(&db).unwrap(), None);
    let plant = |last: i64| {
        let other = rusqlite::Connection::open(dir.path().join("s.sqlite3")).unwrap();
        let text = totp::Secret::from_bytes([6; 20]).to_base32();
        let _rows = other
            .execute(
                "UPDATE credentials SET data = ?1 WHERE user_id <= ?2",
                rusqlite::params![text, last],
            )
            .unwrap();
    };
    for (last, count, ids) in [
        (1, 1, "(accounts with the ids 1)."),
        (10, 10, " 8, 9, 10)."),
        (11, 11, " 8, 9, 10, ...)."),
    ] {
        plant(last);
        let finding = foreign_plain_totp(&db).unwrap().unwrap();
        assert!(
            finding.starts_with(&format!(
                "{count} TOTP secret(s) are in plain text although"
            )),
            "another count than {count}"
        );
        assert!(finding.contains(ids), "not the ids {ids}");
        assert!(warn_about_foreign_plain_totp(&db).unwrap());
        // They are encrypted all the same, and nobody can tell them apart any more.
        if last == 10 {
            assert_eq!(rewrap(&db, &keys, &ctx(false)).unwrap().rewrapped, 10);
        } else {
            let encrypted = protect_totp(&db, &keys, &ctx(false)).unwrap();
            assert_eq!(encrypted, count);
        }
        assert_eq!(foreign_plain_totp(&db).unwrap(), None);
    }
}
