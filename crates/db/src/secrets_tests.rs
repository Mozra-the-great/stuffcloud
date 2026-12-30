//! Tests of the stored secrets: outcomes, entity tags, audit rows, the binding rule, races and
//! encrypting again. The "ciphertexts" are made-up bytes: this crate never decrypts.

use std::sync::{Arc, Barrier};

use proptest::prelude::*;
use stuffcloud_core::etag::Condition;
use stuffcloud_core::keyring::{KEY_BYTES, Keyring, NONCE_BYTES, OpenError, key_line};
use stuffcloud_core::secret::Secret;

use super::*;
use crate::store::{Change, DeleteOutcome, Written, etag_for};
use crate::{Credential, CredentialKind};

const KIND: &str = "settings";
const KEY: &str = "smtp";
const STORED: &str = r#"{"host":"a","port":1,"password":{"stored":true}}"#;

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("secrets.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn at(now: i64) -> WriteContext {
    WriteContext {
        now,
        actor: Some("user:1/session".to_owned()),
        dry_run: false,
    }
}

fn dry(now: i64) -> WriteContext {
    WriteContext {
        dry_run: true,
        ..at(now)
    }
}

fn sealed(key_id: &str, byte: u8) -> Sealed {
    Sealed {
        key_id: key_id.to_owned(),
        nonce: [byte; NONCE_BYTES],
        ciphertext: vec![byte; 17],
    }
}

fn write(action: SecretAction) -> Vec<SecretWrite> {
    vec![SecretWrite {
        field: "password",
        binding: &["host", "port"],
        action,
    }]
}

fn set(byte: u8) -> Vec<SecretWrite> {
    write(SecretAction::Set(sealed("k1", byte)))
}

fn if_match(etag: &str) -> Preconditions {
    Preconditions {
        if_match: Some(Condition::parse(&format!("\"{etag}\"")).unwrap()),
        if_none_match: None,
    }
}

fn put(db: &Database, body: &str, secrets: &[SecretWrite], ctx: &WriteContext) -> PutOutcome {
    db.put_with_secrets(KIND, KEY, body, secrets, &Preconditions::default(), ctx)
        .unwrap()
}

// The panics of this file name no outcome: an outcome carries sealed secrets, and those belong in no
// log, not even in the one of a failed test.
fn written(outcome: PutOutcome) -> Written {
    match outcome {
        PutOutcome::Written(written) => written,
        _ => panic!("nothing was written"),
    }
}

fn change(written: &Written) -> Vec<(&'static str, SecretChange)> {
    written
        .effects
        .iter()
        .map(|effect| (effect.field, effect.change))
        .collect()
}

fn audit_rows(db: &Database) -> Vec<(String, String, String)> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .map(|entry| {
            assert_eq!(entry.category, "resource");
            assert_eq!(entry.actor.as_deref(), Some("user:1/session"));
            (entry.action, entry.kind, entry.key)
        })
        .collect()
}

fn row(action: &str, kind: &str, key: &str) -> (String, String, String) {
    (action.to_owned(), kind.to_owned(), key.to_owned())
}

#[test]
fn a_value_is_set_replaced_kept_and_cleared() {
    let (_dir, db) = db();
    let first = written(put(&db, STORED, &set(1), &at(10)));
    assert_eq!(first.change, Change::Created);
    assert_eq!(change(&first), [("password", SecretChange::Set)]);
    let [secret] = &first.secrets[..] else {
        panic!("not exactly one secret");
    };
    assert_eq!(
        (secret.kind.as_str(), secret.key.as_str(), secret.set_at),
        (KIND, KEY, 10)
    );
    assert_eq!(secret.sealed, sealed("k1", 1));
    let place = secret.place();
    assert_eq!(
        (place.kind, place.key, place.field),
        (KIND, KEY, "password")
    );

    // The same body with a new value: an update with a new tag, whatever the value is.
    let second = written(put(&db, STORED, &set(1), &at(20)));
    assert_eq!(second.change, Change::Updated);
    assert_eq!(change(&second), [("password", SecretChange::Replaced)]);
    assert_ne!(second.current.etag, first.current.etag);
    assert_eq!(second.current.updated_at, 20);
    assert!(second.secrets[0].version > first.secrets[0].version);
    assert_eq!(second.secrets[0].set_at, 20);

    // Keeping it changes nothing at all.
    let kept = written(put(&db, STORED, &write(SecretAction::Keep), &at(30)));
    assert_eq!(kept.change, Change::Unchanged);
    assert_eq!(change(&kept), [("password", SecretChange::Kept)]);
    assert_eq!(kept.current, second.current);
    assert_eq!(kept.secrets, second.secrets);

    let read = db.get_with_secrets(KIND, KEY).unwrap().unwrap();
    assert_eq!(read, (second.current.clone(), second.secrets.clone()));
    assert_eq!(db.secrets().unwrap(), second.secrets);

    // Another form: the row goes.
    let body = r#"{"host":"a","port":1,"password":null}"#;
    let cleared = written(put(&db, body, &write(SecretAction::Clear), &at(40)));
    assert_eq!(cleared.change, Change::Updated);
    assert_eq!(change(&cleared), [("password", SecretChange::Cleared)]);
    assert!(cleared.secrets.is_empty() && db.secrets().unwrap().is_empty());
    assert_eq!(cleared.current.etag, etag_for(KIND, KEY, body));
    let again = written(put(&db, body, &write(SecretAction::Clear), &at(50)));
    assert_eq!((again.change, again.effects), (Change::Unchanged, vec![]));

    assert_eq!(
        audit_rows(&db),
        [
            row("secret.set", KIND, "smtp/password"),
            row("created", KIND, KEY),
            row("secret.set", KIND, "smtp/password"),
            row("updated", KIND, KEY),
            row("secret.clear", KIND, "smtp/password"),
            row("updated", KIND, KEY),
        ]
    );
}

#[test]
fn a_version_is_never_used_again() {
    let (_dir, db) = db();
    let first = written(put(&db, STORED, &set(1), &at(1)));
    let DeleteOutcome::Deleted { .. } = db
        .delete(KIND, KEY, &Preconditions::default(), &at(2))
        .unwrap()
    else {
        panic!("deleted");
    };
    // The same document and value again: another tag, so an old `If-Match` does not match.
    let second = written(put(&db, STORED, &set(1), &at(3)));
    assert_ne!(first.current.etag, second.current.etag);
    assert!(matches!(
        db.put_with_secrets(
            KIND,
            KEY,
            STORED,
            &set(2),
            &if_match(&first.current.etag),
            &at(4)
        )
        .unwrap(),
        PutOutcome::PreconditionFailed { .. }
    ));
}

#[test]
fn deleting_a_resource_deletes_its_secrets_only() {
    let (_dir, db) = db();
    let _ = put(&db, STORED, &set(1), &at(1));
    let other = db
        .put_with_secrets(
            KIND,
            "oidc",
            STORED,
            &set(2),
            &Preconditions::default(),
            &at(1),
        )
        .unwrap();
    let other = written(other);
    let _ = db
        .delete(KIND, KEY, &Preconditions::default(), &dry(2))
        .unwrap();
    assert_eq!(db.secrets().unwrap().len(), 2, "a dry run deletes nothing");
    let _ = db
        .delete(KIND, KEY, &Preconditions::default(), &at(3))
        .unwrap();
    assert_eq!(db.secrets().unwrap(), other.secrets);
    assert_eq!(db.get_with_secrets(KIND, KEY).unwrap(), None);
    assert_eq!(
        audit_rows(&db)[4..],
        [
            row("secret.clear", KIND, "smtp/password"),
            row("deleted", KIND, KEY)
        ]
    );
}

#[test]
fn a_secret_is_deleted_with_its_resource_by_the_schema_too() {
    let (_dir, db) = db();
    let _ = put(&db, STORED, &set(1), &at(1));
    let _rows = db
        .lock()
        .unwrap()
        .execute("DELETE FROM resources", [])
        .unwrap();
    assert!(db.secrets().unwrap().is_empty(), "no secret is stored");
}

#[test]
fn a_secret_is_kept_only_where_it_is_and_with_what_it_is_bound_to() {
    let (_dir, db) = db();
    let keep = write(SecretAction::Keep);
    let nothing = PutOutcome::SecretRefused(SecretRefusal::NothingStored { field: "password" });
    assert_eq!(put(&db, STORED, &keep, &at(1)), nothing);
    assert_eq!(db.get(KIND, KEY).unwrap(), None);
    let _ = put(&db, r#"{"host":"a","port":1}"#, &[], &at(1));
    assert_eq!(put(&db, STORED, &keep, &at(1)), nothing);

    let first = written(put(&db, STORED, &set(1), &at(2)));
    let before = audit_rows(&db);
    for (body, changed) in [
        (
            r#"{"host":"b","port":1,"password":{"stored":true}}"#,
            vec!["host"],
        ),
        (
            r#"{"host":"a","port":2,"password":{"stored":true}}"#,
            vec!["port"],
        ),
        (
            r#"{"host":"b","port":2,"password":{"stored":true}}"#,
            vec!["host", "port"],
        ),
    ] {
        for ctx in [at(3), dry(3)] {
            assert_eq!(
                put(&db, body, &keep, &ctx),
                PutOutcome::SecretRefused(SecretRefusal::NeedsReentry {
                    field: "password",
                    changed: changed.clone()
                })
            );
        }
    }
    assert_eq!(audit_rows(&db), before);
    assert_eq!(
        db.get_with_secrets(KIND, KEY).unwrap().unwrap(),
        (first.current, first.secrets)
    );
    // Another field may change, and with the value entered again the host may too.
    let other = r#"{"host":"a","port":1,"from":"x","password":{"stored":true}}"#;
    let kept = written(put(&db, other, &keep, &at(4)));
    assert_eq!(kept.change, Change::Updated);
    assert_eq!(kept.secrets[0].sealed, sealed("k1", 1));
    let moved = r#"{"host":"b","port":1,"password":{"stored":true}}"#;
    assert_eq!(
        change(&written(put(&db, moved, &set(2), &at(5)))),
        [("password", SecretChange::Replaced)]
    );
}

#[test]
fn a_refusal_of_one_field_writes_none_of_them() {
    let (_dir, db) = db();
    let mut both = set(1);
    both.push(SecretWrite {
        field: "other",
        binding: &[],
        action: SecretAction::Keep,
    });
    assert_eq!(
        put(&db, STORED, &both, &at(1)),
        PutOutcome::SecretRefused(SecretRefusal::NothingStored { field: "other" })
    );
    assert!(db.secrets().unwrap().is_empty(), "no secret is stored");
    assert!(db.audit_log().unwrap().is_empty(), "nothing is audited");
}

#[test]
fn a_dry_run_tells_what_would_happen_and_changes_nothing() {
    let (_dir, db) = db();
    let would = written(put(&db, STORED, &set(1), &dry(1)));
    assert_eq!(
        (would.change, change(&would)),
        (Change::Created, vec![("password", SecretChange::Set)])
    );
    assert!(db.secrets().unwrap().is_empty(), "no secret is stored");
    let real = written(put(&db, STORED, &set(1), &at(1)));
    assert_eq!(would.current.etag, real.current.etag);
    let would = written(put(&db, STORED, &set(2), &dry(2)));
    assert_eq!(change(&would), [("password", SecretChange::Replaced)]);
    assert_eq!(db.secrets().unwrap(), real.secrets);
}

#[test]
fn the_tag_covers_every_secret_and_the_body() {
    let secret = |field: &str, version| StoredSecret {
        kind: KIND.to_owned(),
        key: KEY.to_owned(),
        field: field.to_owned(),
        version,
        set_at: 1,
        bound: String::new(),
        sealed: sealed("k1", 1),
    };
    assert_eq!(tagged("{}", &[]), "{}");
    assert_eq!(
        tagged("{}", &[secret("a", 1), secret("b", 12)]),
        "{}\na:1\nb:12"
    );
}

const SERVER: &str = r#"{"host":"smtp.example.com","port":587,"security":"starttls","username":"u","password":{"stored":true},"from":"noreply@example.com","from_name":null}"#;

/// Somebody who can write to the database and has no key (#366): whatever they change about the
/// server, the stored password does not open any more, wherever it is read.
#[test]
fn a_server_changed_in_the_database_makes_the_secret_unusable() {
    let (_dir, db) = db();
    let keys = Keyring::parse(&key_line("k1", &[1; KEY_BYTES]).unwrap()).unwrap();
    let place = Place {
        kind: KIND,
        key: KEY,
        field: "password",
        bound: r#"[["host","smtp.example.com"],["port",587],["security","starttls"]]"#,
    };
    let sealed = keys
        .seal_with_nonce(
            [3; NONCE_BYTES],
            &place,
            &Secret::new("artificial".to_owned()),
        )
        .unwrap();
    let set = write(SecretAction::Set(sealed));
    let first = written(put(&db, SERVER, &set, &at(1)));
    assert_eq!(first.secrets[0].bound, place.bound);
    // Every way to read it agrees.
    let state = || {
        let read = db.get_with_secrets(KIND, KEY).unwrap().unwrap().1;
        assert_eq!(read, db.secrets().unwrap());
        assert_eq!(read.len(), 1);
        let opened = keys.open(&read[0].place(), &read[0].sealed);
        let batch = db.rewrap_secrets("k1", 0, &dry(2), &|secret| {
            assert_eq!(*secret, read[0]);
            Reseal::Current
        });
        assert!(batch.is_ok());
        opened.map(|_value| ())
    };
    let change = |body: &str| {
        let _rows = db
            .lock()
            .unwrap()
            .execute("UPDATE resources SET body = ?1", [body])
            .unwrap();
    };
    assert_eq!(state(), Ok(()));
    for (from, to) in [
        ("smtp.example.com", "smtp.example.net"),
        ("587", "25"),
        ("587", "587.0"),
        ("starttls", "none"),
        (r#""host""#, r#""Host""#),
        ("{", ""),
    ] {
        change(&SERVER.replacen(from, to, 1));
        assert_eq!(state(), Err(OpenError::Refused), "{from} -> {to}");
    }
    // What does not decide where the password goes, and the server as it was.
    for (from, to) in [(r#""u""#, r#""v""#), ("noreply@", "other@"), ("", "")] {
        change(&SERVER.replacen(from, to, 1));
        assert_eq!(state(), Ok(()), "{from} -> {to}");
    }
}

/// A secret whose resource is gone although the schema forbids it is still listed, bound to nothing.
#[test]
fn a_secret_without_its_resource_is_listed() {
    let (_dir, db) = db();
    let _ = put(&db, SERVER, &set(1), &at(1));
    db.lock()
        .unwrap()
        .execute_batch(
            "PRAGMA foreign_keys = OFF; DELETE FROM resources; PRAGMA foreign_keys = ON;",
        )
        .unwrap();
    let secrets = db.secrets().unwrap();
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].bound, r#"[["host"],["port"],["security"]]"#);
}

/// Two writers with the tag they both read: one wins, also when only the secret changes.
#[test]
fn of_two_parallel_writes_with_if_match_one_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("race.sqlite3");
    let db = Database::open(&path).unwrap();
    let _ = db.migrate().unwrap();
    for round in 0..8_u8 {
        let _ = put(&db, STORED, &set(round), &at(1));
        let etag = db.get(KIND, KEY).unwrap().unwrap().etag;
        let barrier = Arc::new(Barrier::new(2));
        // Each with a connection of its own, as two processes have.
        let writers: Vec<_> = [100, 200]
            .into_iter()
            .map(|byte| {
                let (barrier, path, etag) = (Arc::clone(&barrier), path.clone(), etag.clone());
                std::thread::spawn(move || {
                    let db = Database::open(&path).unwrap();
                    let _ = barrier.wait();
                    let outcome = db
                        .put_with_secrets(KIND, KEY, STORED, &set(byte), &if_match(&etag), &at(2))
                        .unwrap();
                    (byte, matches!(outcome, PutOutcome::Written(_)))
                })
            })
            .collect();
        let won: Vec<u8> = writers
            .into_iter()
            .map(|writer| writer.join().unwrap())
            .filter_map(|(byte, won)| won.then_some(byte))
            .collect();
        assert_eq!(won.len(), 1, "round {round}");
        assert_eq!(db.secrets().unwrap()[0].sealed, sealed("k1", won[0]));
    }
}

/// `reseal` as the app does it: the bytes stay recognisable, the key is the new one.
fn to_k2(secret: &StoredSecret) -> Reseal {
    match secret.sealed.key_id.as_str() {
        "lost" => Reseal::Failed,
        "k2" => Reseal::Current,
        _ => Reseal::Sealed(Sealed {
            key_id: "k2".to_owned(),
            ..secret.sealed.clone()
        }),
    }
}

#[test]
fn encrypting_again_changes_the_ciphertext_and_nothing_else() {
    let (_dir, db) = db();
    let before = written(put(&db, STORED, &set(1), &at(1)));
    let nothing = RewrapBatch {
        rewrapped: 0,
        failed: 0,
        next: None,
    };
    let version = before.secrets[0].version;
    // Already under the active key: it is looked at, because another key can have the same id.
    for (answer, failed) in [(Reseal::Current, 0), (Reseal::Failed, 1)] {
        let did = db.rewrap_secrets("k1", 0, &at(2), &|secret| {
            assert_eq!(*secret, before.secrets[0]);
            answer.clone()
        });
        let next = Some(version);
        assert_eq!(
            did.unwrap(),
            RewrapBatch {
                failed,
                next,
                ..nothing
            }
        );
    }
    let would = db.rewrap_secrets("k2", 0, &dry(2), &to_k2).unwrap();
    assert_eq!((would.rewrapped, would.failed), (1, 0));
    assert_eq!(db.secrets().unwrap(), before.secrets);

    let did = db.rewrap_secrets("k2", 0, &at(3), &to_k2).unwrap();
    assert_eq!(
        did,
        RewrapBatch {
            rewrapped: 1,
            failed: 0,
            next: Some(version)
        }
    );
    let (resource, secrets) = db.get_with_secrets(KIND, KEY).unwrap().unwrap();
    assert_eq!(resource, before.current, "the same tag and time");
    assert_eq!(
        secrets,
        [StoredSecret {
            sealed: sealed("k2", 1),
            ..before.secrets[0].clone()
        }]
    );
    // An old tag still matches: nobody else's edit is lost to a rotation.
    assert!(
        if_match(&before.current.etag)
            .allow(db.get(KIND, KEY).unwrap().unwrap().entity_tag().as_ref())
    );
    // Again: nothing to do.
    assert_eq!(
        db.rewrap_secrets("k2", 0, &at(4), &to_k2).unwrap(),
        RewrapBatch {
            next: Some(version),
            ..nothing
        }
    );
    assert_eq!(
        db.rewrap_secrets("k2", version, &at(4), &to_k2).unwrap(),
        nothing
    );
    assert_eq!(
        audit_rows(&db)[2..],
        [row("secret.rewrap", "secrets", "k2")]
    );
}

#[test]
fn a_secret_that_does_not_open_stays_as_it_is() {
    let (_dir, db) = db();
    let before = written(put(
        &db,
        STORED,
        &write(SecretAction::Set(sealed("lost", 1))),
        &at(1),
    ));
    let did = db.rewrap_secrets("k2", 0, &at(2), &to_k2).unwrap();
    assert_eq!((did.rewrapped, did.failed), (0, 1));
    assert_eq!(did.next, Some(before.secrets[0].version));
    assert_eq!(db.secrets().unwrap(), before.secrets);
    assert_eq!(audit_rows(&db).len(), 2, "no row for doing nothing");
}

#[test]
fn many_secrets_take_several_transactions_and_a_stop_between_them_does_no_harm() {
    let (_dir, db) = db();
    let total = REWRAP_BATCH + 1;
    for number in 0..total {
        let _ = db
            .put_with_secrets(
                KIND,
                &format!("group-{number}"),
                STORED,
                &set(7),
                &Preconditions::default(),
                &at(1),
            )
            .unwrap();
    }
    let under = |id: &str| {
        db.secrets()
            .unwrap()
            .iter()
            .filter(|secret| secret.sealed.key_id == id)
            .count()
    };
    let first = db.rewrap_secrets("k2", 0, &at(2), &to_k2).unwrap();
    assert_eq!((first.rewrapped, first.failed), (REWRAP_BATCH, 0));
    assert_eq!((under("k1"), under("k2")), (1, 100));
    // A crash here: the next run starts at 0 again, finds these done and does the rest.
    let again = db.rewrap_secrets("k2", 0, &at(3), &to_k2).unwrap();
    assert_eq!((again.rewrapped, again.failed), (0, 0));
    assert_eq!(again.next, first.next);
    let rest = db
        .rewrap_secrets("k2", again.next.unwrap(), &at(3), &to_k2)
        .unwrap();
    assert_eq!((rest.rewrapped, rest.failed), (1, 0));
    assert_eq!((under("k1"), under("k2")), (0, 101));
    assert!(rest.next > first.next);
}

/// A value that is written while keys are changed is the new value afterwards, never the old one
/// encrypted again.
#[test]
fn a_value_written_during_a_rotation_is_not_lost() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rotation.sqlite3");
    let db = Database::open(&path).unwrap();
    let _ = db.migrate().unwrap();
    for round in 0..8 {
        let _ = put(&db, STORED, &set(1), &at(1));
        let barrier = Arc::new(Barrier::new(2));
        let writer = {
            let (barrier, path) = (Arc::clone(&barrier), path.clone());
            std::thread::spawn(move || {
                let db = Database::open(&path).unwrap();
                let _ = barrier.wait();
                let _ = written(put(&db, STORED, &set(2), &at(2)));
            })
        };
        let _ = barrier.wait();
        let _ = db
            .rewrap_secrets("k2", 0, &at(2), &|secret| {
                // Time for the other writer to try in the middle.
                std::thread::sleep(std::time::Duration::from_millis(5));
                to_k2(secret)
            })
            .unwrap();
        writer.join().unwrap();
        let secrets = db.secrets().unwrap();
        assert_eq!(secrets.len(), 1);
        assert_eq!(secrets[0].sealed.ciphertext, vec![2; 17], "round {round}");
        // Under whichever key: another run finishes the job.
        let _ = db.rewrap_secrets("k2", 0, &at(3), &to_k2).unwrap();
        assert_eq!(db.secrets().unwrap()[0].sealed, sealed("k2", 2));
    }
}

#[test]
fn a_caller_whose_credential_ended_changes_no_secret() {
    let (_dir, db) = db();
    let before = written(put(&db, STORED, &set(1), &at(1)));
    let ended = db.acting_as(
        Credential::Session(crate::ActingSession {
            id: 5,
            token_hash: [0; 32].into(),
            expires_at: 100,
            held: stuffcloud_core::policy::Hold::None,
        }),
        2,
    );
    let refused = |result: Result<(), DbError>| {
        assert!(matches!(
            result,
            Err(DbError::CredentialEnded(CredentialKind::Session))
        ));
    };
    refused(
        ended
            .put_with_secrets(
                KIND,
                KEY,
                STORED,
                &set(2),
                &Preconditions::default(),
                &at(2),
            )
            .map(|_| ()),
    );
    refused(ended.rewrap_secrets("k2", 0, &at(2), &to_k2).map(|_| ()));
    assert_eq!(db.secrets().unwrap(), before.secrets);
}

#[test]
fn the_schema_refuses_what_is_no_ciphertext() {
    let (_dir, db) = db();
    let _ = put(&db, STORED, &[], &at(1));
    let conn = db.lock().unwrap();
    let insert = |key: &str, nonce: i64, ciphertext: i64| {
        conn.execute(
            "INSERT INTO secrets (kind, key, field, key_id, nonce, ciphertext, set_at)
             VALUES ('settings', ?1, 'f', 'k', zeroblob(?2), zeroblob(?3), 1)",
            params![key, nonce, ciphertext],
        )
    };
    for (nonce, ciphertext) in [(23, 17), (25, 17), (24, 16), (24, 0)] {
        assert!(insert(KEY, nonce, ciphertext).is_err());
    }
    assert!(insert("missing", 24, 17).is_err(), "no such resource");
    assert_eq!(insert(KEY, 24, 17).unwrap(), 1);
    assert!(insert(KEY, 24, 17).is_err(), "one per field");
}

#[derive(Debug, Clone)]
enum Step {
    Set(u8, bool),
    Keep(bool),
    Clear,
    Delete,
    Rewrap,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (any::<u8>(), any::<bool>()).prop_map(|(byte, moved)| Step::Set(byte, moved)),
        any::<bool>().prop_map(Step::Keep),
        Just(Step::Clear),
        Just(Step::Delete),
        Just(Step::Rewrap),
    ]
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// Against a model: what is stored is the last value that was set and not cleared, it stays
    /// with its host, and no entity tag of a different state ever comes back.
    #[test]
    fn the_store_follows_the_model(steps in prop::collection::vec(step(), 1..20)) {
        let (_dir, db) = db();
        // The body and the byte of the stored secret.
        let mut model: Option<(String, Option<u8>)> = None;
        let mut tags: Vec<String> = Vec::new();
        for (now, step) in (1..).zip(steps) {
            let before = db.get(KIND, KEY).unwrap();
            let host = |moved: bool| format!(
                r#"{{"host":"{}","port":1,"password":{{"stored":true}}}}"#, if moved { "b" } else { "a" }
            );
            let mut new_secret = false;
            match step {
                Step::Set(byte, moved) => {
                    let _ = written(put(&db, &host(moved), &set(byte), &at(now)));
                    model = Some((host(moved), Some(byte)));
                    new_secret = true;
                }
                Step::Keep(moved) => {
                    let allowed = matches!(&model, Some((body, Some(_))) if *body == host(moved));
                    let outcome = put(&db, &host(moved), &write(SecretAction::Keep), &at(now));
                    prop_assert_eq!(matches!(outcome, PutOutcome::Written(_)), allowed);
                }
                Step::Clear => {
                    let _ = written(put(&db, "{}", &write(SecretAction::Clear), &at(now)));
                    model = Some(("{}".to_owned(), None));
                }
                Step::Delete => {
                    let _ = db.delete(KIND, KEY, &Preconditions::default(), &at(now)).unwrap();
                    model = None;
                }
                Step::Rewrap => {
                    let _ = db.rewrap_secrets("k2", 0, &at(now), &to_k2).unwrap();
                    prop_assert_eq!(&db.get(KIND, KEY).unwrap(), &before);
                }
            }
            let found = db.get_with_secrets(KIND, KEY).unwrap();
            let seen = found.as_ref().map(|(stored, secrets)| {
                (stored.body.clone(), secrets.first().map(|secret| secret.sealed.nonce[0]))
            });
            prop_assert_eq!(&seen, &model);
            if new_secret && let Some((stored, _)) = found {
                prop_assert!(!tags.contains(&stored.etag));
                tags.push(stored.etag);
            }
        }
    }
}
