//! Tests of the encrypted TOTP secrets: how they are stored, what happens without the right key,
//! encrypting existing rows (races and stops in the middle included), and that no plain text stays
//! in the file. Keys are one byte, 32 times.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "test code: the numbers are small test values and times, and an overflow would be a failed test"
)]

use std::sync::Barrier;
use std::sync::atomic::{AtomicU64, Ordering};

use proptest::prelude::*;
use stuffcloud_core::keyring::{KEY_BYTES, Keyring, NONCE_BYTES, OpenError, key_line};
use stuffcloud_core::passkey::{PasskeyId, PasskeyName};
use stuffcloud_core::recovery::{CODE_BYTES, RecoveryCode, SALT_BYTES};
use stuffcloud_core::second_factor::SecondFactor;
use stuffcloud_core::session::{Role, Timeouts, UserKind};
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::{Code, code_at, step_at};

use super::*;
use crate::{
    Blocked, Confirmation, Enrolment, NewPasskey, NewSession, PasskeyAddition, PasskeyUse,
    PasskeyUseOutcome, Rotation, SecondStep, StepUpOutcome, TotpState, Used, User, recovery_entry,
    token_hash,
};

/// 2025-11-19T00:00:00Z in milliseconds: a time step of 30 seconds starts at it.
const NOW: i64 = 1_763_510_400_000;
const STEP_MS: i64 = 30_000;
const T: Timeouts = Timeouts {
    idle_ms: 100_000_000,
    absolute_ms: 1_000_000_000,
};

/// Keys as `app` has them, with nonces that count.
#[derive(Debug)]
struct TestCipher {
    keys: Result<Keyring, Unavailable>,
    nonce: AtomicU64,
}

fn cipher_of(keys: Result<Keyring, Unavailable>) -> Arc<TestCipher> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Arc::new(TestCipher {
        keys,
        nonce: AtomicU64::new(NEXT.fetch_add(1 << 32, Ordering::SeqCst)),
    })
}

fn keys(keys: &[(&str, u8)]) -> Arc<TestCipher> {
    let mut text = String::new();
    for (id, byte) in keys {
        text.push_str(&key_line(id, &[*byte; KEY_BYTES]).unwrap());
        text.push('\n');
    }
    cipher_of(Ok(Keyring::parse(&text).unwrap()))
}

impl SecretCipher for TestCipher {
    fn seal(&self, place: &Place<'_>, secret: &Value) -> Result<Sealed, SealFailure> {
        let ring = self
            .keys
            .as_ref()
            .map_err(|reason| SealFailure::Unavailable(*reason))?;
        let mut nonce = [0; NONCE_BYTES];
        nonce[..8].copy_from_slice(&self.nonce.fetch_add(1, Ordering::SeqCst).to_le_bytes());
        ring.seal_with_nonce(nonce, place, secret)
            .map_err(|error| SealFailure::Failed(error.to_string()))
    }

    fn open(&self, place: &Place<'_>, sealed: &Sealed) -> Result<Value, Unavailable> {
        self.keys
            .as_ref()
            .map_err(|reason| *reason)?
            .open(place, sealed)
            .map_err(|error| match error {
                OpenError::UnknownKey => Unavailable::KeyMissing,
                OpenError::Refused => Unavailable::CannotDecrypt,
            })
    }
}

/// A cipher whose random source fails.
#[derive(Debug)]
struct NoRandomness;

impl SecretCipher for NoRandomness {
    fn seal(&self, _place: &Place<'_>, _secret: &Value) -> Result<Sealed, SealFailure> {
        Err(SealFailure::Failed("no randomness".to_owned()))
    }

    fn open(&self, _place: &Place<'_>, _sealed: &Sealed) -> Result<Value, Unavailable> {
        Err(Unavailable::CannotDecrypt)
    }
}

fn open_at(dir: &tempfile::TempDir) -> Database {
    let db = Database::open(&dir.path().join("totp.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    db
}

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = open_at(&dir);
    (dir, db)
}

fn person(db: &Database, login: &str) -> User {
    db.create_user(login, UserKind::Person, Role::User, None, 1)
        .unwrap()
}

fn secret(byte: u8) -> Secret {
    Secret::from_bytes([byte; 20])
}

fn code(secret: &Secret, now: i64) -> Code {
    code_at(secret, u64::try_from(step_at(now / 1000)).unwrap())
}

fn recovery() -> RecoveryCode {
    RecoveryCode::from_bytes([7; CODE_BYTES])
}

fn begin(db: &Database, user: &User, secret: &Secret) {
    assert_eq!(
        db.begin_totp(user.id, secret, None, NOW).unwrap(),
        Enrolment::Started
    );
}

fn confirm(db: &Database, user: &User, code: Code) -> Confirmation {
    let entries = [recovery_entry(&recovery(), [1; SALT_BYTES])];
    db.confirm_totp(user.id, &code, &entries, None, None, NOW)
        .unwrap()
}

/// An account with an active authenticator; the code of `NOW` is used up.
fn enrolled(db: &Database, login: &str, secret: &Secret) -> User {
    let user = person(db, login);
    begin(db, &user, secret);
    assert_eq!(
        confirm(db, &user, code(secret, NOW)),
        Confirmation::Confirmed { ended_sessions: 0 }
    );
    user
}

/// The second step of a login at `now`; `number` makes its tokens new.
fn login(db: &Database, user: &User, factor: &SecondFactor, number: u8, now: i64) -> SecondStep {
    let hash = |first: u8| {
        let mut bytes = [first; 32];
        bytes[31] = number;
        bytes[30] = u8::try_from(user.id).unwrap();
        token_hash(&Token::from_bytes(bytes))
    };
    let challenge = hash(1);
    let _expires = db.create_challenge(user.id, &challenge, now).unwrap();
    let new = NewSession {
        user_id: user.id,
        token_hash: hash(2),
        csrf_hash: hash(3),
        replaces: None,
        max_per_user: None,
    };
    db.complete_second_step(&challenge, factor, &new, &T, now)
        .unwrap()
}

fn data(db: &Database, user: &User) -> String {
    db.lock()
        .unwrap()
        .query_row(
            "SELECT data FROM credentials WHERE user_id = ?1 AND kind = 'totp'",
            [user.id],
            |row| row.get(0),
        )
        .unwrap()
}

/// Whether `text` is the secret [`secret`] makes of `byte`. Not `assert_eq!`: a failed one would
/// print secrets into the log of the CI.
fn is_plain(text: &str, byte: u8) -> bool {
    text == secret(byte).to_base32()
}

fn set_data(db: &Database, user: &User, data: &str) {
    let rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE credentials SET data = ?1 WHERE user_id = ?2 AND kind = 'totp'",
            params![data, user.id],
        )
        .unwrap();
    assert_eq!(rows, 1);
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: None,
        dry_run,
    }
}

/// Every batch; the counts together.
fn rewrap(db: &Database, which: TotpRewrap<'_>, cipher: &TestCipher) -> (u32, u32) {
    let (mut rewrapped, mut failed, mut after) = (0, 0, Some(0));
    while let Some(id) = after {
        let batch = db.rewrap_totp(which, id, &ctx(false), cipher).unwrap();
        rewrapped += batch.rewrapped;
        failed += batch.failed;
        after = batch.next;
    }
    (rewrapped, failed)
}

/// Whether a file of the database holds `text`.
fn on_disk(dir: &tempfile::TempDir, text: &str) -> bool {
    std::fs::read_dir(dir.path()).unwrap().any(|entry| {
        std::fs::read(entry.unwrap().path())
            .unwrap_or_default()
            .windows(text.len())
            .any(|window| window == text.as_bytes())
    })
}

#[test]
fn with_a_key_a_secret_is_only_ever_stored_encrypted() {
    let (dir, db) = db();
    db.set_cipher(keys(&[("k1", 1)]));
    let alice = person(&db, "alice");
    begin(&db, &alice, &secret(1));
    assert!(data(&db, &alice).starts_with("sealed1:k1:"));
    // Replacing a pending one, confirming and logging in.
    begin(&db, &alice, &secret(2));
    let pending = data(&db, &alice);
    assert_eq!(
        confirm(&db, &alice, code(&secret(1), NOW)),
        Confirmation::WrongCode
    );
    assert_eq!(
        confirm(&db, &alice, code(&secret(2), NOW)),
        Confirmation::Confirmed { ended_sessions: 0 }
    );
    assert_eq!(data(&db, &alice), pending);
    let later = NOW + STEP_MS;
    let right = SecondFactor::Totp(code(&secret(2), later));
    assert!(matches!(
        login(&db, &alice, &right, 1, later),
        SecondStep::LoggedIn {
            used: Used::Totp,
            ..
        }
    ));
    assert!(matches!(
        login(&db, &alice, &right, 2, later),
        SecondStep::Rejected(_)
    ));
    for byte in [1, 2] {
        assert!(!on_disk(&dir, &secret(byte).to_base32()));
    }
    // Two enrolments of one secret do not look alike.
    let bob = person(&db, "bob");
    begin(&db, &bob, &secret(2));
    assert_ne!(data(&db, &bob), pending);
}

#[test]
fn without_a_key_it_is_plain_text_as_before() {
    for cipher in [None, Some(cipher_of(Err(Unavailable::KeyNotConfigured)))] {
        let (dir, db) = db();
        if let Some(cipher) = cipher {
            db.set_cipher(cipher);
        }
        let alice = enrolled(&db, "alice", &secret(1));
        assert!(is_plain(&data(&db, &alice), 1));
        assert!(on_disk(&dir, &secret(1).to_base32()), "the search works");
        assert_eq!(
            db.totp_secrets().unwrap(),
            [StoredTotp {
                user_id: alice.id,
                credential_id: 1,
                form: TotpForm::Plain
            }]
        );
        let later = NOW + STEP_MS;
        let right = SecondFactor::Totp(code(&secret(1), later));
        assert!(matches!(
            login(&db, &alice, &right, 1, later),
            SecondStep::LoggedIn { .. }
        ));
    }
}

/// #373: the credential is part of the binding, not only the account: the ciphertext of an app that was
/// removed does not open as the one that came after it, so an old row cannot be put back.
#[test]
fn a_secret_belongs_to_one_credential_of_the_account() {
    let (_dir, db) = db();
    let keys = keys(&[("k1", 1)]);
    db.set_cipher(Arc::<TestCipher>::clone(&keys));
    let alice = enrolled(&db, "alice", &secret(1));
    let first = db.totp_secrets().unwrap().remove(0);
    let old = data(&db, &alice);
    // The number of a removed credential may be given again; bob's keeps the next one apart.
    let bob = person(&db, "bob");
    begin(&db, &bob, &secret(3));
    assert!(db.reset_second_factor(alice.id, NOW).unwrap());
    begin(&db, &alice, &secret(2));
    let second = db
        .totp_secrets()
        .unwrap()
        .into_iter()
        .find(|totp| totp.user_id == alice.id)
        .unwrap();
    assert_ne!(first.credential_id, second.credential_id);
    assert_eq!(second.unavailable(&*keys), None);
    assert_eq!(first.unavailable(&*keys), None, "in its own place it opens");
    let moved = StoredTotp {
        form: first.form,
        ..second
    };
    assert_eq!(moved.unavailable(&*keys), Some(Unavailable::CannotDecrypt));
    set_data(&db, &alice, &old);
    assert_eq!(
        confirm(&db, &alice, code(&secret(1), NOW)),
        Confirmation::Unavailable(Unavailable::CannotDecrypt)
    );
}

/// ADR 0020, addendum for #395: SQLite gives the number of the newest credential out again after it was
/// removed. The place is the same then, so an old text of the account opens again, and nothing warns.
#[test]
fn an_old_text_opens_again_when_the_number_of_its_credential_does() {
    let (_dir, db) = db();
    db.set_cipher(keys(&[("k1", 1)]));
    let alice = enrolled(&db, "alice", &secret(1));
    let id = |db: &Database| db.totp_secrets().unwrap().remove(0).credential_id;
    let (old, number) = (data(&db, &alice), id(&db));
    assert!(db.reset_second_factor(alice.id, NOW).unwrap());
    begin(&db, &alice, &secret(2));
    assert_eq!(id(&db), number);
    set_data(&db, &alice, &old);
    assert_eq!(db.foreign_plain_totp().unwrap(), [0_i64; 0]);
    let entered = confirm(&db, &alice, code(&secret(1), NOW));
    assert!(
        matches!(entered, Confirmation::Confirmed { .. }),
        "{entered:?}"
    );
}

/// #373: plain text that turns up after all of it was encrypted was not written by the app.
#[test]
fn plain_text_that_the_app_did_not_write_is_found() {
    let (_dir, db) = db();
    let keys = keys(&[("k1", 1)]);
    // From the time without a key: explained.
    let alice = enrolled(&db, "alice", &secret(1));
    let bob = enrolled(&db, "bob", &secret(2));
    let foreign = || db.foreign_plain_totp().unwrap();
    assert_eq!(foreign(), [0_i64; 0]);
    assert_eq!(rewrap(&db, TotpRewrap::PlainText, &keys), (2, 0));
    assert!(!db.remove_plain_text().unwrap());
    assert_eq!(foreign(), [0_i64; 0]);
    set_data(&db, &bob, &secret(4).to_base32());
    assert_eq!(foreign(), [bob.id]);
    set_data(&db, &alice, &secret(4).to_base32());
    assert_eq!(foreign(), [alice.id, bob.id]);
    // Encrypted, they look like all others.
    assert_eq!(rewrap(&db, TotpRewrap::PlainText, &keys), (2, 0));
    assert_eq!(foreign(), [0_i64; 0]);
    // The key is taken away and the app itself writes plain text again: that is explained.
    let carol = enrolled(&db, "carol", &secret(5));
    assert!(is_plain(&data(&db, &carol), 5));
    assert_eq!(foreign(), [0_i64; 0]);
}

#[test]
fn a_key_that_cannot_be_used_stores_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    db.set_cipher(keys(&[("k1", 1)]));
    begin(&db, &alice, &secret(1));
    let before = data(&db, &alice);
    db.set_cipher(cipher_of(Err(Unavailable::KeyInvalid)));
    assert_eq!(
        db.begin_totp(alice.id, &secret(2), None, NOW).unwrap(),
        Enrolment::Unavailable(Unavailable::KeyInvalid)
    );
    db.set_cipher(Arc::new(NoRandomness));
    let error = db.begin_totp(alice.id, &secret(2), None, NOW).unwrap_err();
    assert_eq!(
        error.to_string(),
        "a secret could not be encrypted: no randomness"
    );
    assert!(data(&db, &alice).eq(&before), "the pending one stays");
    assert_eq!(
        db.audit_log()
            .unwrap()
            .iter()
            .filter(|entry| entry.action == "totp.enrolment_started")
            .count(),
        1
    );
}

#[test]
fn a_lost_or_wrong_key_checks_and_counts_nothing_and_a_recovery_code_works() {
    let (_dir, db) = db();
    db.set_cipher(keys(&[("k1", 1)]));
    let alice = enrolled(&db, "alice", &secret(1));
    let later = NOW + STEP_MS;
    let right = SecondFactor::Totp(code(&secret(1), later));
    let wrong = SecondFactor::Totp(code(&secret(9), later));
    let sealed = data(&db, &alice);
    let session = {
        let new = NewSession {
            user_id: alice.id,
            token_hash: token_hash(&Token::from_bytes([80; 32])),
            csrf_hash: token_hash(&Token::from_bytes([81; 32])),
            replaces: None,
            max_per_user: None,
        };
        db.create_session(&new, &T, later).unwrap().id
    };
    let audited = db.audit_log().unwrap().len();
    for (number, (cipher, reason)) in (1..).zip([
        (
            cipher_of(Err(Unavailable::KeyNotConfigured)),
            Unavailable::KeyNotConfigured,
        ),
        (
            cipher_of(Err(Unavailable::KeyInvalid)),
            Unavailable::KeyInvalid,
        ),
        (keys(&[("k2", 2)]), Unavailable::KeyMissing),
        (keys(&[("k1", 2)]), Unavailable::CannotDecrypt),
    ]) {
        db.set_cipher(cipher);
        let blocked = Blocked::Unavailable(reason);
        for factor in [&right, &wrong] {
            assert_eq!(
                login(&db, &alice, factor, number, later),
                SecondStep::Blocked(blocked)
            );
            assert_eq!(
                db.step_up(session, alice.id, None, Some(factor), None, later)
                    .unwrap(),
                StepUpOutcome::Blocked(blocked)
            );
            // The challenge of a blocked attempt is still there: delete it for the next one.
            let _ended = db
                .lock()
                .unwrap()
                .execute("DELETE FROM second_factor_challenges", [])
                .unwrap();
        }
    }
    let status = db.second_factor_status(alice.id, later).unwrap();
    assert_eq!(status.totp, TotpState::Active);
    assert_eq!((status.failed_attempts, status.last_failed_at), (0, None));
    assert_eq!(
        db.wrong_codes_in_window(alice.id, later).unwrap(),
        stuffcloud_core::second_factor::Window::default()
    );
    assert_eq!(db.audit_log().unwrap().len(), audited);
    assert_eq!(data(&db, &alice), sealed);
    // The way out for the person: a recovery code, then switch it off and start again.
    assert!(matches!(
        login(&db, &alice, &SecondFactor::Recovery(recovery()), 20, later),
        SecondStep::LoggedIn {
            used: Used::RecoveryCode { remaining: 0 },
            ..
        }
    ));
    let _off = db
        .disable_totp(alice.id, &|_| true, None, None, later)
        .unwrap();
    begin(&db, &alice, &secret(3));
    // For the operator: the reset.
    db.set_cipher(keys(&[("k3", 3)]));
    assert!(db.reset_second_factor(alice.id, later).unwrap());
    assert_eq!(db.totp_secrets().unwrap(), []);
}

/// A passkey needs no secret of the authenticator app: the login, the second step and the step-up
/// work with every fault of the key, and leave the stored secret and the counts alone.
#[test]
fn a_passkey_works_while_the_secret_does_not_open() {
    let (_dir, db) = db();
    db.set_cipher(keys(&[("k1", 1)]));
    let alice = enrolled(&db, "alice", &secret(1));
    let later = NOW + STEP_MS;
    let hash = |byte: u8| token_hash(&Token::from_bytes([byte; 32]));
    let new = |byte: u8| NewSession {
        user_id: alice.id,
        token_hash: hash(byte),
        csrf_hash: hash(byte + 100),
        replaces: None,
        max_per_user: None,
    };
    let rotation = |byte: u8| Rotation {
        token_hash: hash(byte),
        csrf_hash: hash(byte + 100),
    };
    let session = db.create_session(&new(1), &T, later).unwrap().id;
    let passkey = NewPasskey {
        user_id: alice.id,
        public_id: PasskeyId::from_bytes([1; 16]),
        credential_id: vec![1; 16],
        public_key: vec![1],
        user_handle: vec![7; 64],
        rp_id: "app.example.com".to_owned(),
        name: PasskeyName::parse("Phone").unwrap(),
        sign_count: 0,
        backup_eligible: true,
        backed_up: true,
        transports: vec!["internal"],
    };
    let added = db
        .add_passkey(&passkey, &[], session, &rotation(2), later)
        .unwrap();
    let PasskeyAddition::Added { passkey, .. } = added else {
        panic!("{added:?}");
    };
    let used = PasskeyUse {
        passkey_id: passkey.id,
        user_id: alice.id,
        sign_count: 0,
        backed_up: true,
    };
    let sealed = data(&db, &alice);
    let right = SecondFactor::Totp(code(&secret(1), later));
    for (number, (cipher, reason)) in (1..).zip([
        (
            cipher_of(Err(Unavailable::KeyNotConfigured)),
            Unavailable::KeyNotConfigured,
        ),
        (
            cipher_of(Err(Unavailable::KeyInvalid)),
            Unavailable::KeyInvalid,
        ),
        (keys(&[("k2", 2)]), Unavailable::KeyMissing),
        (keys(&[("k1", 2)]), Unavailable::CannotDecrypt),
    ]) {
        db.set_cipher(cipher);
        let byte = 10 * number;
        // The password step that a code cannot complete now is completed by the passkey.
        let challenge = hash(byte);
        let _expires = db.create_challenge(alice.id, &challenge, later).unwrap();
        assert_eq!(
            db.complete_second_step(&challenge, &right, &new(byte + 1), &T, later)
                .unwrap(),
            SecondStep::Blocked(Blocked::Unavailable(reason))
        );
        for (challenge, token) in [(Some(&challenge), byte + 2), (None, byte + 3)] {
            let outcome = db
                .complete_passkey_login(&used, challenge, &new(token), &T, later)
                .unwrap();
            let PasskeyUseOutcome::Accepted(session) = outcome else {
                panic!("{outcome:?}");
            };
            assert_eq!(session.user.id, alice.id);
        }
        assert_eq!(
            db.step_up_with_passkey(session, &used, &rotation(byte + 4), later)
                .unwrap(),
            PasskeyUseOutcome::Accepted(())
        );
        let status = db.second_factor_status(alice.id, later).unwrap();
        assert_eq!(status.totp, TotpState::Active);
        assert_eq!((status.failed_attempts, status.last_failed_at), (0, None));
        assert_eq!(data(&db, &alice), sealed);
    }
    // The key is back: the code that was never judged still works.
    db.set_cipher(keys(&[("k1", 1)]));
    assert!(matches!(
        login(&db, &alice, &right, 1, later),
        SecondStep::LoggedIn {
            used: Used::Totp,
            ..
        }
    ));
}

#[test]
fn a_pending_enrolment_that_does_not_open_stays_pending() {
    let (_dir, db) = db();
    db.set_cipher(keys(&[("k1", 1)]));
    let alice = person(&db, "alice");
    begin(&db, &alice, &secret(1));
    db.set_cipher(keys(&[("k2", 2)]));
    assert_eq!(
        confirm(&db, &alice, code(&secret(1), NOW)),
        Confirmation::Unavailable(Unavailable::KeyMissing)
    );
    db.set_cipher(keys(&[("k2", 2), ("k1", 1)]));
    assert_eq!(
        confirm(&db, &alice, code(&secret(1), NOW)),
        Confirmation::Confirmed { ended_sessions: 0 }
    );
}

#[test]
fn a_secret_opens_only_for_its_account_and_credential() {
    let (_dir, db) = db();
    let cipher = keys(&[("k1", 1)]);
    db.set_cipher(cipher.clone());
    let alice = enrolled(&db, "alice", &secret(1));
    let mallory = enrolled(&db, "mallory", &secret(2));
    let later = NOW + STEP_MS;
    let copied = data(&db, &mallory);
    set_data(&db, &alice, &copied);
    assert_eq!(
        login(
            &db,
            &alice,
            &SecondFactor::Totp(code(&secret(2), later)),
            1,
            later
        ),
        SecondStep::Blocked(Blocked::Unavailable(Unavailable::CannotDecrypt))
    );
    let found: Vec<_> = db
        .totp_secrets()
        .unwrap()
        .iter()
        .map(|stored| stored.unavailable(&*cipher))
        .collect();
    assert_eq!(found, [Some(Unavailable::CannotDecrypt), None]);
}

#[test]
fn a_stored_text_that_is_damaged_is_a_problem_of_the_server() {
    let (_dir, db) = db();
    let cipher = keys(&[("k1", 1)]);
    db.set_cipher(cipher.clone());
    let alice = enrolled(&db, "alice", &secret(1));
    let later = NOW + STEP_MS;
    let right = SecondFactor::Totp(code(&secret(1), later));
    set_data(&db, &alice, "sealed1:k1:cut off");
    assert_eq!(db.totp_secrets().unwrap()[0].form, TotpForm::Damaged);
    assert_eq!(
        db.totp_secrets().unwrap()[0].unavailable(&*cipher),
        Some(Unavailable::CannotDecrypt)
    );
    assert_eq!(
        login(&db, &alice, &right, 1, later),
        SecondStep::Blocked(Blocked::Unavailable(Unavailable::CannotDecrypt))
    );
    assert_eq!(
        rewrap(&db, TotpRewrap::All { active: "k2" }, &keys(&[("k2", 2)])),
        (0, 1)
    );
    // Not a secret at all, in plain text or inside a ciphertext.
    let place_key = place_key(alice.id, db.totp_secrets().unwrap()[0].credential_id);
    let inside = cipher
        .seal(&place(&place_key), &Value::new("not base32".to_owned()))
        .unwrap()
        .to_text();
    for wrong in ["not base32", &inside] {
        set_data(&db, &alice, wrong);
        assert_eq!(
            open(
                Some(&*cipher),
                alice.id,
                db.totp_secrets().unwrap()[0].credential_id,
                wrong
            )
            .unwrap_err()
            .to_string(),
            DbError::Corrupt("a stored TOTP secret is not valid").to_string()
        );
    }
}

#[test]
fn existing_rows_are_encrypted_and_keep_everything_else() {
    let (_dir, db) = db();
    let alice = enrolled(&db, "alice", &secret(1));
    let bob = person(&db, "bob");
    begin(&db, &bob, &secret(2));
    let later = NOW + STEP_MS;
    assert!(matches!(
        login(
            &db,
            &alice,
            &SecondFactor::Totp(code(&secret(9), NOW)),
            1,
            NOW
        ),
        SecondStep::Rejected(_)
    ));
    let others = |db: &Database| -> Vec<String> {
        db.lock()
            .unwrap()
            .prepare(
                "SELECT quote(id) || quote(user_id) || quote(created_at) || quote(confirmed_at)
                     || quote(last_step) || quote(failed_attempts) || quote(last_failed_at)
                     || quote(enrolment_session_id)
                 FROM credentials ORDER BY id",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let before = others(&db);
    let one = keys(&[("k1", 1)]);

    // A dry run changes nothing.
    let batch = db
        .rewrap_totp(TotpRewrap::PlainText, 0, &ctx(true), &*one)
        .unwrap();
    assert_eq!((batch.rewrapped, batch.failed), (2, 0));
    assert!(is_plain(&data(&db, &alice), 1));

    assert_eq!(rewrap(&db, TotpRewrap::PlainText, &one), (2, 0));
    assert_eq!(others(&db), before);
    for user in [&alice, &bob] {
        assert!(data(&db, user).starts_with("sealed1:k1:"));
    }
    // Again: nothing to do, and nothing in the audit log.
    let audited = db.audit_log().unwrap();
    let last = audited.last().unwrap();
    assert_eq!(
        (last.action.as_str(), last.kind.as_str(), last.key.as_str()),
        (SECRET_REWRAP, TOTP_SECRETS_KIND, "k1")
    );
    assert_eq!(rewrap(&db, TotpRewrap::PlainText, &one), (0, 0));
    assert_eq!(rewrap(&db, TotpRewrap::All { active: "k1" }, &one), (0, 0));
    assert_eq!(db.audit_log().unwrap().len(), audited.len());

    // A new key: at the start only plain text is looked at, `rewrap` takes the others.
    let two = keys(&[("k2", 2), ("k1", 1)]);
    db.set_cipher(two.clone());
    let carol = person(&db, "carol");
    db.set_cipher(cipher_of(Err(Unavailable::KeyNotConfigured)));
    begin(&db, &carol, &secret(3));
    db.set_cipher(two.clone());
    assert_eq!(rewrap(&db, TotpRewrap::PlainText, &two), (1, 0));
    assert!(data(&db, &alice).starts_with("sealed1:k1:"));
    assert_eq!(rewrap(&db, TotpRewrap::All { active: "k2" }, &two), (2, 0));
    let only_two = keys(&[("k2", 2)]);
    db.set_cipher(only_two.clone());
    for stored in db.totp_secrets().unwrap() {
        assert_eq!(stored.unavailable(&*only_two), None);
    }

    // The code that was used before is still used up, the next one is good.
    assert!(matches!(
        login(
            &db,
            &alice,
            &SecondFactor::Totp(code(&secret(1), NOW)),
            2,
            NOW
        ),
        SecondStep::Rejected(_)
    ));
    assert!(matches!(
        login(
            &db,
            &alice,
            &SecondFactor::Totp(code(&secret(1), later)),
            3,
            later
        ),
        SecondStep::LoggedIn { .. }
    ));
}

#[test]
fn one_that_does_not_open_stays_and_the_others_go_on() {
    let (_dir, db) = db();
    db.set_cipher(keys(&[("lost", 9)]));
    let alice = enrolled(&db, "alice", &secret(1));
    db.set_cipher(keys(&[("k1", 1)]));
    let bob = enrolled(&db, "bob", &secret(2));
    let sealed = data(&db, &alice);
    assert_eq!(
        rewrap(
            &db,
            TotpRewrap::All { active: "k2" },
            &keys(&[("k2", 2), ("k1", 1)])
        ),
        (1, 1)
    );
    assert_eq!(data(&db, &alice), sealed);
    assert!(data(&db, &bob).starts_with("sealed1:k2:"));
    // Another key with the id of the active one: the row under that id does not open and is
    // counted, and it stays too.
    let of_bob = data(&db, &bob);
    let wrong = keys(&[("k2", 7), ("lost", 9)]);
    let all = TotpRewrap::All { active: "k2" };
    let dry = db.rewrap_totp(all, 0, &ctx(true), &*wrong).unwrap();
    assert_eq!((dry.rewrapped, dry.failed), (1, 1));
    assert_eq!(data(&db, &bob), of_bob);
    // The start looks at plain text only.
    assert_eq!(rewrap(&db, TotpRewrap::PlainText, &wrong), (0, 0));
    // A cipher that cannot encrypt loses nothing either.
    let batch = db
        .rewrap_totp(
            TotpRewrap::All { active: "k3" },
            0,
            &ctx(false),
            &NoRandomness,
        )
        .unwrap();
    assert_eq!((batch.rewrapped, batch.failed), (0, 2));
    assert_eq!(data(&db, &alice), sealed);
}

#[test]
fn a_stop_between_two_batches_is_taken_up_again() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_at(&dir);
    let batch_size = REWRAP_BATCH;
    for number in 0..=batch_size {
        let user = person(&db, &format!("user{number}"));
        begin(&db, &user, &secret(1));
    }
    let one = keys(&[("k1", 1)]);
    let first = db
        .rewrap_totp(TotpRewrap::PlainText, 0, &ctx(false), &*one)
        .unwrap();
    assert_eq!((first.rewrapped, first.failed), (batch_size, 0));
    assert_eq!(first.next, Some(i64::from(batch_size)));
    // The process ends here; nothing was cleaned up yet.
    drop(db);
    let db = open_at(&dir);
    assert!(db.has_plain_text().unwrap());
    assert!(db.remove_plain_text().unwrap(), "one row is still plain");
    assert_eq!(rewrap(&db, TotpRewrap::PlainText, &one), (1, 0));
    // And again before the clean-up.
    drop(db);
    let db = open_at(&dir);
    assert!(db.has_plain_text().unwrap());
    assert!(!db.remove_plain_text().unwrap());
    assert!(!on_disk(&dir, &secret(1).to_base32()));
    assert!(
        db.totp_secrets()
            .unwrap()
            .iter()
            .all(|stored| stored.unavailable(&*one).is_none())
    );
}

#[test]
fn the_plain_text_of_before_is_gone_from_the_file_and_the_log() {
    let (dir, db) = db();
    // As a database from before this change: replaced secrets were not overwritten.
    db.lock()
        .unwrap()
        .execute_batch("PRAGMA secure_delete = OFF;")
        .unwrap();
    let mut texts = Vec::new();
    for number in 1..=40 {
        let user = person(&db, &format!("user{number}"));
        begin(&db, &user, &secret(number));
        texts.push(secret(number).to_base32());
        if number > 20 {
            assert!(db.reset_second_factor(user.id, NOW).unwrap());
        }
    }
    assert!(db.has_plain_text().unwrap());
    let one = keys(&[("k1", 1)]);
    db.set_cipher(one.clone());
    assert_eq!(rewrap(&db, TotpRewrap::PlainText, &one), (20, 0));
    // Encrypting alone is not enough: this is what the clean-up is for.
    assert!(texts.iter().any(|text| on_disk(&dir, text)));
    assert!(!db.remove_plain_text().unwrap());
    for text in &texts {
        assert!(!on_disk(&dir, text));
    }
    assert!(!db.has_plain_text().unwrap());
    assert_eq!(db.totp_secrets().unwrap().len(), 20);
    // Nothing left to do, and plain text written later is noticed.
    assert!(!db.remove_plain_text().unwrap());
    db.set_cipher(cipher_of(Err(Unavailable::KeyNotConfigured)));
    begin(&db, &person(&db, "late"), &secret(50));
    assert!(db.has_plain_text().unwrap());
    assert!(db.remove_plain_text().unwrap());
}

#[test]
fn a_new_database_is_clean_after_the_first_look() {
    let (_dir, db) = db();
    assert!(db.has_plain_text().unwrap());
    assert!(!db.remove_plain_text().unwrap());
    assert!(!db.has_plain_text().unwrap());
    db.set_cipher(keys(&[("k1", 1)]));
    begin(&db, &person(&db, "alice"), &secret(1));
    assert!(!db.has_plain_text().unwrap());
}

#[test]
fn a_reader_that_holds_the_log_leaves_the_clean_up_for_later() {
    let (dir, db) = db();
    db.lock()
        .unwrap()
        .busy_timeout(std::time::Duration::from_millis(50))
        .unwrap();
    let mut other = Connection::open(dir.path().join("totp.sqlite3")).unwrap();
    let reading = other.transaction().unwrap();
    let _users: i64 = reading
        .query_row("SELECT count(*) FROM users", [], |row| row.get(0))
        .unwrap();
    assert!(db.remove_plain_text().unwrap());
    assert!(db.has_plain_text().unwrap());
    reading.commit().unwrap();
    assert!(!db.remove_plain_text().unwrap());
    assert!(!db.has_plain_text().unwrap());
}

#[test]
fn deleted_data_is_overwritten() {
    let (_dir, db) = db();
    let on: i64 = db
        .lock()
        .unwrap()
        .query_row("PRAGMA secure_delete", [], |row| row.get(0))
        .unwrap();
    assert_eq!(on, 1);
}

#[test]
fn every_handle_has_the_keys() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let new = NewSession {
        user_id: alice.id,
        token_hash: token_hash(&Token::from_bytes([80; 32])),
        csrf_hash: token_hash(&Token::from_bytes([81; 32])),
        replaces: None,
        max_per_user: None,
    };
    let session = db.create_session(&new, &T, NOW).unwrap();
    let acting = db.acting_as(
        crate::Credential::Session(crate::ActingSession {
            id: session.id,
            token_hash: new.token_hash,
            expires_at: NOW + 1,
            held: stuffcloud_core::policy::Hold::None,
        }),
        NOW,
    );
    db.set_cipher(keys(&[("k1", 1)]));
    let _started = acting.begin_totp(alice.id, &secret(1), None, NOW).unwrap();
    assert!(data(&db, &alice).starts_with("sealed1:k1:"));
}

#[test]
fn an_enrolment_a_confirmation_a_login_and_two_rotations_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_at(&dir);
    let one = keys(&[("k1", 1)]);
    let two = keys(&[("k2", 2), ("k1", 1)]);
    db.set_cipher(two.clone());
    for round in 0..12_u8 {
        // Everybody starts with plain text or the old key.
        db.set_cipher(if round % 2 == 0 {
            cipher_of(Err(Unavailable::KeyNotConfigured))
        } else {
            one.clone()
        });
        let active = enrolled(&db, &format!("active{round}"), &secret(1));
        let pending = person(&db, &format!("pending{round}"));
        begin(&db, &pending, &secret(2));
        let fresh = person(&db, &format!("fresh{round}"));
        db.set_cipher(two.clone());
        let later = NOW + STEP_MS;
        let barrier = Barrier::new(5);
        // A second process has a connection of its own.
        let other = open_at(&dir);
        std::thread::scope(|scope| {
            let logged_in = scope.spawn(|| {
                let _leader = barrier.wait();
                login(
                    &db,
                    &active,
                    &SecondFactor::Totp(code(&secret(1), later)),
                    round,
                    later,
                )
            });
            let confirmed = scope.spawn(|| {
                let _leader = barrier.wait();
                confirm(&db, &pending, code(&secret(2), NOW))
            });
            let begun = scope.spawn(|| {
                let _leader = barrier.wait();
                begin(&db, &fresh, &secret(3));
            });
            let rotations = [&db, &other].map(|handle| {
                let (barrier, two) = (&barrier, &two);
                scope.spawn(move || {
                    let _leader = barrier.wait();
                    rewrap(handle, TotpRewrap::All { active: "k2" }, two)
                })
            });
            assert!(matches!(
                logged_in.join().unwrap(),
                SecondStep::LoggedIn { .. }
            ));
            assert_eq!(
                confirmed.join().unwrap(),
                Confirmation::Confirmed { ended_sessions: 0 }
            );
            begun.join().unwrap();
            let done: u32 = rotations
                .into_iter()
                .map(|rotation| {
                    let (rewrapped, failed) = rotation.join().unwrap();
                    assert_eq!(failed, 0);
                    rewrapped
                })
                .sum();
            assert_eq!(done, 2, "each row once, by one of the two");
        });
        for (user, byte) in [(&active, 1), (&pending, 2), (&fresh, 3)] {
            let text = data(&db, user);
            assert!(text.starts_with("sealed1:k2:"));
            let id = db
                .totp_secrets()
                .unwrap()
                .iter()
                .find(|stored| stored.user_id == user.id)
                .unwrap()
                .credential_id;
            let opened = open(Some(&*two), user.id, id, &text).unwrap().unwrap();
            assert!(is_plain(&opened.to_base32(), byte));
        }
        // The code of the login is used up whatever came first.
        assert!(matches!(
            login(
                &db,
                &active,
                &SecondFactor::Totp(code(&secret(1), later)),
                round + 100,
                later
            ),
            SecondStep::Rejected(_)
        ));
    }
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// Any order of enrolments and rotations: the secret of every account is the one it got last.
    #[test]
    fn no_order_of_rotations_loses_a_secret(
        steps in proptest::collection::vec((0_usize..3, 0_u8..4, any::<u8>()), 1..12),
    ) {
        let (_dir, db) = db();
        let ring = keys(&[("k1", 1), ("k2", 2), ("k3", 3)]);
        let actives = [
            keys(&[("k1", 1), ("k2", 2), ("k3", 3)]),
            keys(&[("k2", 2), ("k3", 3), ("k1", 1)]),
            keys(&[("k3", 3), ("k1", 1), ("k2", 2)]),
        ];
        let users = ["a", "b", "c"].map(|login| person(&db, &format!("user-{login}")));
        let mut expected: [Option<u8>; 3] = [None; 3];
        for (index, what, byte) in steps {
            if what == 0 {
                let active = &actives[index];
                let id = ["k1", "k2", "k3"][index];
                prop_assert_eq!(rewrap(&db, TotpRewrap::All { active: id }, active).1, 0);
            } else {
                db.set_cipher(if what == 1 {
                    cipher_of(Err(Unavailable::KeyNotConfigured))
                } else {
                    actives[usize::from(what) - 1].clone()
                });
                begin(&db, &users[index], &secret(byte));
                expected[index] = Some(byte);
            }
        }
        for (user, byte) in users.iter().zip(expected) {
            let Some(byte) = byte else { continue };
            let stored = db
                .totp_secrets()
                .unwrap()
                .into_iter()
                .find(|stored| stored.user_id == user.id)
                .unwrap();
            let opened = open(Some(&*ring), user.id, stored.credential_id, &data(&db, user))
                .unwrap()
                .unwrap();
            prop_assert!(is_plain(&opened.to_base32(), byte));
        }
    }
}
