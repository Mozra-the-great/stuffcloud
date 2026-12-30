//! Tests of [`crate::second_factor`].

#![expect(
    clippy::arithmetic_side_effects,
    reason = "test code: the numbers are small test values and times, and an overflow would be a failed test"
)]

use stuffcloud_core::recovery::{CODE_BYTES, COUNT, RecoveryCode, set_from};
use stuffcloud_core::session::{Role, Timeouts, UserKind};
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::{code_at, step_at};

use super::*;
use crate::{SessionLookup, User, token_hash};
use rusqlite::TransactionBehavior;

const T: Timeouts = Timeouts {
    idle_ms: 100_000_000,
    absolute_ms: 1_000_000_000,
};

/// 2025-11-19T00:00:00Z in milliseconds: a time step of 30 seconds starts at it.
const NOW: i64 = 1_763_510_400_000;

/// One time step in milliseconds.
const STEP_MS: i64 = 30_000;

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("second-factor.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

fn person(db: &Database, login: &str) -> User {
    db.create_user(login, UserKind::Person, Role::User, None, 1)
        .unwrap()
}

fn session(db: &Database, user: &User, token: u8) -> i64 {
    db.create_session(
        &NewSession {
            user_id: user.id,
            token_hash: hash(token),
            csrf_hash: hash(token.wrapping_add(100)),
            replaces: None,
            max_per_user: None,
        },
        &T,
        NOW,
    )
    .unwrap()
    .id
}

/// A session in a database whose schema is older than this build, which starts none there.
fn old_session(db: &Database, user: &User, token: u8) -> i64 {
    let conn = db.lock().unwrap();
    let _rows = conn
        .execute(
            "INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![
                &hash(token)[..],
                &hash(token.wrapping_add(100))[..],
                user.id,
                NOW
            ],
        )
        .unwrap();
    conn.last_insert_rowid()
}

fn secret() -> Secret {
    Secret::from_bytes(*b"12345678901234567890")
}

/// The code the app shows at `now`.
fn code(secret: &Secret, now: i64) -> Code {
    code_at(secret, u64::try_from(step_at(now / 1000)).unwrap())
}

/// The code of the step `offset` steps from the one `now` is in.
fn code_near(secret: &Secret, now: i64, offset: i64) -> Code {
    code_at(
        secret,
        u64::try_from(step_at(now / 1000).checked_add(offset).unwrap()).unwrap(),
    )
}

/// Ten recovery codes that differ.
fn recovery_set(first: u8) -> Vec<RecoveryCode> {
    let mut random = [[0_u8; CODE_BYTES]; COUNT];
    for (index, chunk) in (first..).zip(random.iter_mut()) {
        *chunk = [index; CODE_BYTES];
    }
    set_from(&random)
}

/// What is stored for a set: every code with a salt of its own (`index + 1` repeated).
fn hashes(codes: &[RecoveryCode]) -> Vec<RecoveryEntry> {
    codes
        .iter()
        .enumerate()
        .map(|(index, code)| recovery_entry(code, [u8::try_from(index).unwrap() + 1; SALT_BYTES]))
        .collect()
}

/// The hash of a recovery code as it was stored before migration `0006`: no salt.
fn legacy_hash(code: &RecoveryCode) -> RecoveryHash {
    let mut plain = Sha256::new();
    plain.update(b"stuffcloud recovery code v1\0");
    plain.update(code.as_bytes());
    plain.finalize().into()
}

/// An account whose second factor is active, with this recovery set; the TOTP code of the
/// confirmation was the one of `NOW`.
fn enrolled(db: &Database, user: &User, codes: &[RecoveryCode]) {
    assert_eq!(
        db.begin_totp(user.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.confirm_totp(
            user.id,
            &code(&secret(), NOW),
            &hashes(codes),
            None,
            None,
            NOW
        )
        .unwrap(),
        Confirmation::Confirmed { ended_sessions: 0 }
    );
}

fn security(db: &Database) -> Vec<(Option<String>, String, String, String)> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.category == "security")
        .map(|entry| (entry.actor, entry.action, entry.kind, entry.key))
        .collect()
}

fn row(
    actor: Option<&str>,
    action: &str,
    kind: &str,
    key: i64,
) -> (Option<String>, String, String, String) {
    (
        actor.map(str::to_owned),
        action.to_owned(),
        kind.to_owned(),
        key.to_string(),
    )
}

fn count(db: &Database, sql: &str) -> i64 {
    db.lock()
        .unwrap()
        .query_row(sql, [], |row| row.get(0))
        .unwrap()
}

/// What the check of a challenge did, with its account: [`SecondStep`] without the session, so
/// that the tests of the factor rules do not depend on sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChallengeOutcome {
    Accepted { user_id: i64, used: Used },
    Rejected { user_id: i64, failure: Failure },
    Blocked { user_id: i64, blocked: Blocked },
    Unknown,
}

impl Database {
    /// The part of [`Database::complete_second_step`] that checks the factor, committed without
    /// a session, for whichever account the challenge belongs to.
    fn complete_challenge(
        &self,
        token_hash: &TokenHash,
        factor: &SecondFactor,
        now: i64,
    ) -> Result<ChallengeOutcome, DbError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let user_id = tx
            .query_row(
                "SELECT user_id FROM second_factor_challenges WHERE token_hash = ?1",
                [&token_hash[..]],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let outcome = settle_challenge(self, &tx, user_id, token_hash, factor, now)?;
        tx.commit()?;
        Ok(match outcome {
            Some(FactorOutcome::Accepted(used)) => ChallengeOutcome::Accepted { user_id, used },
            Some(FactorOutcome::Rejected(failure)) => {
                ChallengeOutcome::Rejected { user_id, failure }
            }
            Some(FactorOutcome::Blocked(blocked)) => ChallengeOutcome::Blocked { user_id, blocked },
            None => ChallengeOutcome::Unknown,
        })
    }
}

fn totp(code: Code) -> SecondFactor {
    SecondFactor::Totp(code)
}

/// How a wrong second factor is counted: the `failures`-th in a row, with the alert that the
/// crossing of the free failures and of the lock cause.
fn failure(failures: u32) -> Failure {
    Failure {
        failures,
        alert: match failures {
            6 => Some(FailureAlert::Paused),
            20 => Some(FailureAlert::Locked),
            _ => None,
        },
    }
}

/// The answer to the `failures`-th wrong code in a row of an account's challenge.
fn rejected(user_id: i64, failures: u32) -> ChallengeOutcome {
    ChallengeOutcome::Rejected {
        user_id,
        failure: failure(failures),
    }
}

fn recovery(code: &RecoveryCode) -> SecondFactor {
    SecondFactor::Recovery(code.clone())
}

#[test]
fn a_recovery_code_is_stored_with_its_own_salt_and_a_domain_hash() {
    let one = RecoveryCode::from_bytes([1; CODE_BYTES]);
    let two = RecoveryCode::from_bytes([2; CODE_BYTES]);
    let salt = [7; SALT_BYTES];
    let entry = recovery_entry(&one, salt);
    assert_eq!(entry.salt, salt);
    assert_eq!(entry, recovery_entry(&one.clone(), salt));
    assert_ne!(entry.hash, recovery_entry(&two, salt).hash);
    // Another salt is another hash: no table works for two codes.
    assert_ne!(entry.hash, recovery_entry(&one, [8; SALT_BYTES]).hash);
    let mut one_bit = salt;
    one_bit[SALT_BYTES - 1] ^= 1;
    assert_ne!(entry.hash, recovery_entry(&one, one_bit).hash);
    // Exactly the SHA-256 of domain, salt and code.
    let mut plain = Sha256::new();
    plain.update(b"stuffcloud recovery code v1\0");
    plain.update(salt);
    plain.update([1_u8; CODE_BYTES]);
    assert_eq!(entry.hash, <[u8; 32]>::from(plain.finalize()));
    // Not the hash of the bare bytes (what a token hash would be), not the unsalted hash of before.
    assert_ne!(entry.hash[..], Sha256::digest([1_u8; CODE_BYTES])[..]);
    assert_ne!(entry.hash, legacy_hash(&one));
    // The unsalted hash is the same function with an empty salt.
    assert_eq!(recovery_digest(&[], &one), legacy_hash(&one));
    // A debug print shows neither the salt nor the hash.
    assert_eq!(format!("{entry:?}"), "RecoveryEntry(..)");
}

#[test]
fn an_account_starts_without_a_second_factor() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    assert_eq!(
        db.second_factor_status(alice.id, NOW).unwrap(),
        SecondFactorStatus {
            totp: TotpState::Off,
            enabled_at: None,
            recovery_codes_remaining: 0,
            recovery_codes_generated_at: None,
            failed_attempts: 0,
            last_failed_at: None,
            passkeys: 0,
            required: false,
            set_up_until: None,
            locked: false,
        }
    );
    assert!(!db.has_second_factor(alice.id).unwrap());
    // Nothing to confirm, switch off, regenerate or log in with.
    assert_eq!(
        db.confirm_totp(alice.id, &code(&secret(), NOW), &[], None, None, NOW)
            .unwrap(),
        Confirmation::NothingPending
    );
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, None, None, NOW)
            .unwrap(),
        Disabling::NothingToDisable
    );
    assert!(!db.reset_second_factor(alice.id, NOW).unwrap());
    assert!(
        !db.regenerate_recovery_codes(alice.id, &hashes(&recovery_set(1)), NOW)
            .unwrap()
    );
    assert_eq!(security(&db), [row(None, "user.created", "user", alice.id)]);
}

#[test]
fn enrolment_is_pending_until_a_code_confirms_it() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    let status = db.second_factor_status(alice.id, NOW).unwrap();
    assert_eq!(status.totp, TotpState::Pending);
    assert_eq!(status.enabled_at, None);
    // A pending credential is no second factor: a login needs nothing yet.
    assert!(!db.has_second_factor(alice.id).unwrap());
    let stored: String = db
        .lock()
        .unwrap()
        .query_row(
            "SELECT data FROM credentials WHERE user_id = ?1 AND kind = 'totp'",
            [alice.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
    // A wrong code (a step outside the window) changes nothing.
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code_near(&secret(), NOW, 5),
            &hashes(&recovery_set(1)),
            None,
            None,
            NOW
        )
        .unwrap(),
        Confirmation::WrongCode
    );
    assert_eq!(
        db.second_factor_status(alice.id, NOW).unwrap().totp,
        TotpState::Pending
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM recovery_codes"), 0);
    // The right code activates it.
    let codes = recovery_set(1);
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code(&secret(), NOW),
            &hashes(&codes),
            None,
            None,
            NOW + 5
        )
        .unwrap(),
        Confirmation::Confirmed { ended_sessions: 0 }
    );
    assert_eq!(
        db.second_factor_status(alice.id, NOW).unwrap(),
        SecondFactorStatus {
            totp: TotpState::Active,
            enabled_at: Some(NOW + 5),
            recovery_codes_remaining: COUNT,
            recovery_codes_generated_at: Some(NOW + 5),
            failed_attempts: 0,
            last_failed_at: None,
            passkeys: 0,
            required: false,
            set_up_until: None,
            locked: false,
        }
    );
    assert!(db.has_second_factor(alice.id).unwrap());
    // Active: no second enrolment, and nothing left to confirm.
    assert_eq!(
        db.begin_totp(alice.id, &Secret::from_bytes([9; 20]), None, NOW)
            .unwrap(),
        Enrolment::AlreadyActive
    );
    assert_eq!(
        db.confirm_totp(alice.id, &code(&secret(), NOW), &[], None, None, NOW)
            .unwrap(),
        Confirmation::NothingPending
    );
    let stored: String = db
        .lock()
        .unwrap()
        .query_row(
            "SELECT data FROM credentials WHERE kind = 'totp'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
    assert_eq!(
        security(&db),
        [
            row(None, "user.created", "user", alice.id),
            row(Some("user:1"), "totp.enrolment_started", "user", alice.id),
            // The wrong code above (#43).
            row(Some("user:1"), "totp.confirmation_failed", "user", alice.id),
            row(Some("user:1"), "totp.enabled", "user", alice.id),
        ]
    );
}

#[test]
fn a_new_enrolment_replaces_a_pending_one() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let other = Secret::from_bytes([7; 20]);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.begin_totp(alice.id, &other, None, NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM credentials WHERE kind = 'totp'"),
        1
    );
    // The first secret is gone; only the second confirms.
    assert_eq!(
        db.confirm_totp(alice.id, &code(&secret(), NOW), &[], None, None, NOW)
            .unwrap(),
        Confirmation::WrongCode
    );
    assert_eq!(
        db.confirm_totp(alice.id, &code(&other, NOW), &[], None, None, NOW)
            .unwrap(),
        Confirmation::Confirmed { ended_sessions: 0 }
    );
}

#[test]
fn an_unknown_account_cannot_enrol() {
    let (_dir, db) = db();
    assert!(matches!(
        db.begin_totp(99, &secret(), None, NOW),
        Err(DbError::Sqlite(_))
    ));
}

#[test]
fn confirming_ends_the_other_sessions_and_keeps_the_given_one() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    let current = session(&db, &alice, 1);
    let _other = session(&db, &alice, 2);
    let _third = session(&db, &alice, 3);
    let bobs = session(&db, &bob, 4);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), Some(current), NOW)
            .unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code(&secret(), NOW),
            &hashes(&recovery_set(1)),
            Some(current),
            None,
            NOW
        )
        .unwrap(),
        Confirmation::Confirmed { ended_sessions: 2 }
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert_eq!(db.session_count(bob.id).unwrap(), 1);
    assert!(matches!(
        db.find_session(&hash(1), &T, NOW).unwrap(),
        SessionLookup::Active(found) if found.id == current
    ));
    assert!(matches!(
        db.find_session(&hash(4), &T, NOW).unwrap(),
        SessionLookup::Active(found) if found.id == bobs
    ));
    let events = security(&db);
    assert!(events.contains(&row(
        Some("user:1"),
        "session.ended_by_second_factor_change",
        "user",
        alice.id
    )));
}

#[test]
fn the_code_that_confirmed_cannot_log_in_again() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    // The confirming code is the one of the current step: it was used.
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    assert_eq!(
        db.complete_challenge(&hash(10), &totp(code(&secret(), NOW)), NOW)
            .unwrap(),
        rejected(alice.id, 1)
    );
    // The next step's code works.
    assert_eq!(
        db.complete_challenge(
            &hash(10),
            &totp(code(&secret(), NOW + STEP_MS)),
            NOW + STEP_MS
        )
        .unwrap(),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::Totp
        }
    );
}

#[test]
fn a_code_works_once_even_in_the_next_window() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let later = NOW + 10 * STEP_MS;
    let used = code(&secret(), later);
    let accepted = ChallengeOutcome::Accepted {
        user_id: alice.id,
        used: Used::Totp,
    };
    let _ = db.create_challenge(alice.id, &hash(10), later).unwrap();
    assert_eq!(
        db.complete_challenge(&hash(10), &totp(used), later)
            .unwrap(),
        accepted
    );
    // Replayed in the same window, one step later and one more: refused each time.
    for (index, replay) in [later, later + STEP_MS, later + 2 * STEP_MS]
        .into_iter()
        .enumerate()
    {
        let token = hash(20 + u8::try_from(index).unwrap());
        let _ = db.create_challenge(alice.id, &token, replay).unwrap();
        assert_eq!(
            db.complete_challenge(&token, &totp(used), replay).unwrap(),
            rejected(alice.id, u32::try_from(index).unwrap() + 1),
            "{replay}"
        );
    }
    // A code of an earlier step than the accepted one is refused too, though inside the window.
    let earlier = code_near(&secret(), later, -1);
    let _ = db.create_challenge(alice.id, &hash(12), later).unwrap();
    assert_eq!(
        db.complete_challenge(&hash(12), &totp(earlier), later)
            .unwrap(),
        rejected(alice.id, 4)
    );
    // The code of the following step is fine, and the step after it.
    let next = code_near(&secret(), later, 1);
    assert_eq!(
        db.complete_challenge(&hash(12), &totp(next), later)
            .unwrap(),
        accepted
    );
    let _ = db.create_challenge(alice.id, &hash(13), later).unwrap();
    let after = code_near(&secret(), later, 1);
    assert_eq!(
        db.complete_challenge(&hash(13), &totp(after), later)
            .unwrap(),
        rejected(alice.id, 1),
        "the step that was just used"
    );
}

#[test]
fn the_window_is_one_step_either_way_at_the_database_too() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let now = NOW + 100 * STEP_MS;
    for (offset, accepted) in [(-2, false), (-1, true), (0, true), (1, true), (2, false)] {
        let _ = db.create_challenge(alice.id, &hash(20), now).unwrap();
        // A fresh account each time would be cleaner; resetting the replay mark is the same.
        let _rows = db
            .lock()
            .unwrap()
            .execute("UPDATE credentials SET last_step = NULL", [])
            .unwrap();
        let outcome = db
            .complete_challenge(&hash(20), &totp(code_near(&secret(), now, offset)), now)
            .unwrap();
        assert_eq!(
            matches!(outcome, ChallengeOutcome::Accepted { .. }),
            accepted,
            "{offset}"
        );
        let _rows = db
            .lock()
            .unwrap()
            .execute("DELETE FROM second_factor_challenges", [])
            .unwrap();
    }
}

#[test]
fn a_recovery_code_works_once() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    assert_eq!(
        db.complete_challenge(&hash(10), &recovery(&codes[3]), NOW)
            .unwrap(),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: 9 }
        }
    );
    assert_eq!(
        db.second_factor_status(alice.id, NOW)
            .unwrap()
            .recovery_codes_remaining,
        9
    );
    // The same code again, in a new challenge: refused.
    let _ = db.create_challenge(alice.id, &hash(11), NOW).unwrap();
    assert_eq!(
        db.complete_challenge(&hash(11), &recovery(&codes[3]), NOW)
            .unwrap(),
        rejected(alice.id, 1)
    );
    // Another code of the set still works, and a code that is not in the set does not.
    assert_eq!(
        db.complete_challenge(&hash(11), &recovery(&codes[4]), NOW)
            .unwrap(),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: 8 }
        }
    );
    let _ = db.create_challenge(alice.id, &hash(12), NOW).unwrap();
    let stranger = RecoveryCode::from_bytes([200; CODE_BYTES]);
    assert_eq!(
        db.complete_challenge(&hash(12), &recovery(&stranger), NOW)
            .unwrap(),
        rejected(alice.id, 1)
    );
    // A used code keeps its row (the count of what is left, and the audit, need it).
    assert_eq!(count(&db, "SELECT COUNT(*) FROM recovery_codes"), 10);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM recovery_codes WHERE used_at IS NOT NULL"
        ),
        2
    );
}

#[test]
fn a_recovery_code_of_another_account_does_not_work() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    let alices = recovery_set(1);
    enrolled(&db, &alice, &alices);
    // Bob has the same secret and his own set.
    enrolled(&db, &bob, &recovery_set(50));
    let _ = db.create_challenge(bob.id, &hash(10), NOW).unwrap();
    assert_eq!(
        db.complete_challenge(&hash(10), &recovery(&alices[0]), NOW)
            .unwrap(),
        rejected(bob.id, 1)
    );
}

#[test]
fn regenerating_voids_the_old_set() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let old = recovery_set(1);
    enrolled(&db, &alice, &old);
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    assert!(matches!(
        db.complete_challenge(&hash(10), &recovery(&old[0]), NOW)
            .unwrap(),
        ChallengeOutcome::Accepted { .. }
    ));
    let new = recovery_set(100);
    assert!(
        db.regenerate_recovery_codes(alice.id, &hashes(&new), NOW + 7)
            .unwrap()
    );
    let status = db.second_factor_status(alice.id, NOW).unwrap();
    assert_eq!(status.recovery_codes_remaining, COUNT);
    assert_eq!(status.recovery_codes_generated_at, Some(NOW + 7));
    assert_eq!(count(&db, "SELECT COUNT(*) FROM recovery_codes"), 10);
    // None of the old codes works, the used one included; every new one does.
    for (index, code) in old.iter().enumerate() {
        // One challenge for each: five wrong codes would end a single one.
        let token = hash(30 + u8::try_from(index).unwrap());
        let _ = db.create_challenge(alice.id, &token, NOW).unwrap();
        // Wrong recovery codes count too, and the sixth is the one that makes the owner hear of it.
        assert_eq!(
            db.complete_challenge(&token, &recovery(code), NOW).unwrap(),
            rejected(alice.id, u32::try_from(index).unwrap() + 1)
        );
    }
    let _ = db.create_challenge(alice.id, &hash(12), NOW).unwrap();
    assert!(matches!(
        db.complete_challenge(&hash(12), &recovery(&new[9]), NOW)
            .unwrap(),
        ChallengeOutcome::Accepted { .. }
    ));
    assert!(security(&db).contains(&row(
        Some("user:1"),
        "recovery_codes.regenerated",
        "user",
        alice.id
    )));
}

#[test]
fn recovery_codes_do_not_work_without_an_active_second_factor() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    // Codes in the table but a credential that was never confirmed: nothing to recover.
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO recovery_codes (user_id, code_hash, salt, created_at) VALUES (?1, ?2, ?3, 0)",
            params![alice.id, &hashes(&codes)[0].hash[..], &hashes(&codes)[0].salt[..]],
        )
        .unwrap();
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    assert_eq!(
        db.complete_challenge(&hash(10), &recovery(&codes[0]), NOW)
            .unwrap(),
        ChallengeOutcome::Unknown
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM recovery_codes WHERE used_at IS NOT NULL"
        ),
        0
    );
}

#[test]
fn a_challenge_ends_after_five_wrong_codes_and_after_a_right_one() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let now = NOW + 10 * STEP_MS;
    let wrong = totp(code_near(&secret(), now, 5));
    let right = totp(code(&secret(), now));
    // Four wrong ones, then the right one still works.
    let _ = db.create_challenge(alice.id, &hash(10), now).unwrap();
    for n in 1..=4 {
        assert_eq!(
            db.complete_challenge(&hash(10), &wrong, now).unwrap(),
            rejected(alice.id, n)
        );
    }
    assert_eq!(
        count(&db, "SELECT failures FROM second_factor_challenges"),
        4
    );
    assert_eq!(
        db.complete_challenge(&hash(10), &right, now).unwrap(),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::Totp
        }
    );
    // Used up: the same token is unknown now.
    assert_eq!(
        db.complete_challenge(&hash(10), &right, now).unwrap(),
        ChallengeOutcome::Unknown
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM second_factor_challenges"),
        0
    );
    // Five wrong ones end a challenge: the fifth is answered as wrong, the sixth finds nothing,
    // not even with the right code.
    let later = now + 5 * STEP_MS;
    let _ = db.create_challenge(alice.id, &hash(11), later).unwrap();
    let right = totp(code(&secret(), later));
    let wrong = totp(code_near(&secret(), later, 5));
    // The right one reset the count: the five of this challenge are all free again.
    for n in 1..=5 {
        assert_eq!(
            db.complete_challenge(&hash(11), &wrong, later).unwrap(),
            rejected(alice.id, n)
        );
    }
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM second_factor_challenges"),
        0
    );
    assert_eq!(
        db.complete_challenge(&hash(11), &right, later).unwrap(),
        ChallengeOutcome::Unknown
    );
}

/// ADR 0041: a refused passkey counts against the password step like a wrong code, and each has its row.
#[test]
fn refused_passkeys_count_against_the_challenge() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    let now = NOW + 10 * STEP_MS;
    let _ = db.create_challenge(alice.id, &hash(10), now).unwrap();
    let refuse = |user: &User, byte, now| db.refuse_second_passkey(user.id, &hash(byte), now);
    let rows = || actions(&db, LOGIN_SECOND_FACTOR_PASSKEY_FAILED);
    assert!(!refuse(&bob, 10, now).unwrap(), "somebody else's");
    assert!(!refuse(&alice, 11, now).unwrap(), "unknown");
    assert!(
        !refuse(&alice, 10, now + CHALLENGE_TTL_MS).unwrap(),
        "expired"
    );
    assert_eq!(rows(), 0);
    assert!(refuse(&alice, 10, now + CHALLENGE_TTL_MS - 1).unwrap());
    let failures = "SELECT failures FROM second_factor_challenges";
    assert_eq!(count(&db, failures), 1);
    // Codes and passkeys share the five.
    let wrong = totp(code_near(&secret(), now, 5));
    assert_eq!(
        db.complete_challenge(&hash(10), &wrong, now).unwrap(),
        rejected(alice.id, 1)
    );
    assert_eq!(count(&db, failures), 2);
    for _ in 3..=5 {
        assert!(refuse(&alice, 10, now).unwrap());
    }
    assert!(!refuse(&alice, 10, now).unwrap(), "used up");
    assert_eq!(rows(), 4);
    assert_eq!(
        standing_of(&db, &alice).0,
        1,
        "a passkey never pauses the app"
    );
    assert!(security(&db).contains(&row(
        Some(actor(alice.id).as_str()),
        "login.second_factor_passkey_failed",
        "user",
        alice.id
    )));
}

#[test]
fn a_challenge_expires_after_five_minutes() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let now = NOW + 10 * STEP_MS;
    let expires = db.create_challenge(alice.id, &hash(10), now).unwrap();
    assert_eq!(expires, now + 300_000);
    // One millisecond before the end it still works (the code of that time).
    let last = expires - 1;
    assert_eq!(
        db.complete_challenge(&hash(10), &totp(code(&secret(), last)), last)
            .unwrap(),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::Totp
        }
    );
    // At the exact end it is gone, and the row is deleted.
    let _ = db.create_challenge(alice.id, &hash(11), now).unwrap();
    assert_eq!(
        db.complete_challenge(&hash(11), &totp(code(&secret(), expires)), expires)
            .unwrap(),
        ChallengeOutcome::Unknown
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM second_factor_challenges"),
        0
    );
}

#[test]
fn a_challenge_names_its_owner_until_it_expires() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    let expires = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    let _ = db.create_challenge(bob.id, &hash(11), NOW).unwrap();
    assert_eq!(db.challenge_owner(&hash(10), NOW).unwrap(), Some(alice.id));
    assert_eq!(db.challenge_owner(&hash(11), NOW).unwrap(), Some(bob.id));
    assert_eq!(db.challenge_owner(&hash(12), NOW).unwrap(), None);
    assert_eq!(
        db.challenge_owner(&hash(10), expires - 1).unwrap(),
        Some(alice.id)
    );
    assert_eq!(db.challenge_owner(&hash(10), expires).unwrap(), None);
    // Looking is not using: nothing changed.
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM second_factor_challenges"),
        2
    );
    assert_eq!(
        count(&db, "SELECT SUM(failures) FROM second_factor_challenges"),
        0
    );
}

/// #43: a challenge that was opened while the clock ran ahead would be open for longer by as much. More than a
/// minute ahead it is over, for a code as for a passkey, and the next one or the purge takes it.
#[test]
fn a_challenge_from_the_future_is_over() {
    for (now, is_open) in [(NOW - 60_000, true), (NOW - 60_001, false)] {
        let (_dir, db) = db();
        let alice = person(&db, "alice");
        let codes = recovery_set(1);
        enrolled(&db, &alice, &codes);
        let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
        assert_eq!(
            db.challenge_owner(&hash(10), now).unwrap(),
            is_open.then_some(alice.id)
        );
        assert_eq!(
            db.refuse_second_passkey(alice.id, &hash(10), now).unwrap(),
            is_open
        );
        assert_eq!(
            db.purge_expired_tokens(now).unwrap(),
            usize::from(!is_open),
            "{now}"
        );
        let _ = db.create_challenge(alice.id, &hash(11), NOW).unwrap();
        let answer = db
            .complete_challenge(&hash(11), &recovery(&codes[0]), now)
            .unwrap();
        assert_eq!(
            matches!(answer, ChallengeOutcome::Accepted { .. }),
            is_open,
            "{answer:?}"
        );
        // Used up or not, the code of one that is over still works.
        assert_eq!(
            db.second_factor_status(alice.id, NOW)
                .unwrap()
                .recovery_codes_remaining,
            if is_open { COUNT - 1 } else { COUNT }
        );
    }
}

/// #43: the same for an authenticator app that was started while the clock ran ahead.
#[test]
fn an_enrolment_from_the_future_is_over() {
    for (now, is_open) in [(NOW - 60_000, true), (NOW - 60_001, false)] {
        let (_dir, db) = db();
        let alice = person(&db, "alice");
        let _ = db.begin_totp(alice.id, &secret(), None, NOW).unwrap();
        let status = db.second_factor_status(alice.id, now).unwrap();
        let expected = if is_open {
            TotpState::Pending
        } else {
            TotpState::Off
        };
        assert_eq!(status.totp, expected);
        let confirmed = db
            .confirm_totp(
                alice.id,
                &code(&secret(), now),
                &hashes(&recovery_set(1)),
                None,
                None,
                now,
            )
            .unwrap();
        let expected = if is_open {
            Confirmation::Confirmed { ended_sessions: 0 }
        } else {
            Confirmation::Expired
        };
        assert_eq!(confirmed, expected);
        assert_eq!(db.purge_expired_tokens(now).unwrap(), usize::from(!is_open));
        assert_eq!(db.has_second_factor(alice.id).unwrap(), is_open);
    }
}

#[test]
fn an_unknown_challenge_is_unknown() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    assert_eq!(
        db.complete_challenge(&hash(77), &totp(code(&secret(), NOW)), NOW)
            .unwrap(),
        ChallengeOutcome::Unknown
    );
}

#[test]
fn a_challenge_of_an_account_that_switched_its_second_factor_off_is_unknown() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    // The credential is removed behind the challenge's back (a direct change, not disable_totp,
    // which would delete the challenge too).
    let _rows = db
        .lock()
        .unwrap()
        .execute("DELETE FROM credentials WHERE kind = 'totp'", [])
        .unwrap();
    assert_eq!(
        db.complete_challenge(&hash(10), &totp(code(&secret(), NOW)), NOW)
            .unwrap(),
        ChallengeOutcome::Unknown
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM second_factor_challenges"),
        0
    );
}

#[test]
fn an_account_has_at_most_five_challenges() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    let _ = db.create_challenge(bob.id, &hash(90), NOW).unwrap();
    for token in 10..16 {
        let _ = db.create_challenge(alice.id, &hash(token), NOW).unwrap();
    }
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM second_factor_challenges WHERE user_id = {}",
                alice.id
            )
        ),
        5
    );
    // The oldest went; bob's is untouched.
    assert_eq!(
        db.complete_challenge(&hash(10), &totp(code(&secret(), NOW)), NOW)
            .unwrap(),
        ChallengeOutcome::Unknown
    );
    assert!(matches!(
        db.complete_challenge(
            &hash(11),
            &totp(code(&secret(), NOW + STEP_MS)),
            NOW + STEP_MS
        )
        .unwrap(),
        ChallengeOutcome::Accepted { .. }
    ));
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM second_factor_challenges WHERE user_id = {}",
                bob.id
            )
        ),
        1
    );
}

#[test]
fn expired_challenges_are_purged() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    let first = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    // Creating one purges the expired ones of everybody.
    let _ = db.create_challenge(bob.id, &hash(11), first).unwrap();
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM second_factor_challenges"),
        1
    );
    // The periodic purge counts them with the other tokens.
    assert_eq!(db.purge_expired_tokens(first + 299_999).unwrap(), 0);
    assert_eq!(db.purge_expired_tokens(first + 300_000).unwrap(), 1);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM second_factor_challenges"),
        0
    );
}

#[test]
fn a_challenge_token_cannot_be_reused() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    assert!(matches!(
        db.create_challenge(alice.id, &hash(10), NOW),
        Err(DbError::Sqlite(_))
    ));
}

#[test]
fn step_up_without_a_second_factor_needs_nothing_more() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let id = session(&db, &alice, 1);
    assert_eq!(
        db.step_up(id, alice.id, None, None, None, NOW + 1000)
            .unwrap(),
        StepUpOutcome::Granted { used: None }
    );
    let SessionLookup::Active(found) = db.find_session(&hash(1), &T, NOW + 2000).unwrap() else {
        panic!("the session is gone");
    };
    assert_eq!(found.stepped_up_at, Some(NOW + 1000));
    // A pending credential is not a second factor either.
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.step_up(id, alice.id, None, None, None, NOW + 5000)
            .unwrap(),
        StepUpOutcome::Granted { used: None }
    );
    assert_eq!(
        security(&db).last().unwrap(),
        &row(Some("user:1"), "step_up.granted", "session", id)
    );
}

#[test]
fn step_up_with_a_second_factor_needs_a_good_code() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let id = session(&db, &alice, 1);
    let now = NOW + 10 * STEP_MS;
    let stepped = |at: i64| match db.find_session(&hash(1), &T, at).unwrap() {
        SessionLookup::Active(found) => found.stepped_up_at,
        other => panic!("{other:?}"),
    };
    // No code, a wrong code: refused, nothing marked.
    assert_eq!(
        db.step_up(id, alice.id, None, None, None, now).unwrap(),
        StepUpOutcome::SecondFactorRequired
    );
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            None,
            Some(&totp(code_near(&secret(), now, 4))),
            None,
            now
        )
        .unwrap(),
        StepUpOutcome::Rejected(failure(1))
    );
    assert_eq!(stepped(now), None);
    // The right code marks the session at `now`.
    let good = totp(code(&secret(), now));
    assert_eq!(
        db.step_up(id, alice.id, None, Some(&good), None, now)
            .unwrap(),
        StepUpOutcome::Granted {
            used: Some(Used::Totp)
        }
    );
    assert_eq!(stepped(now), Some(now));
    // The same code does not step up again; a recovery code does, once.
    assert_eq!(
        db.step_up(id, alice.id, None, Some(&good), None, now + 1)
            .unwrap(),
        StepUpOutcome::Rejected(failure(1))
    );
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            None,
            Some(&recovery(&codes[0])),
            None,
            now + 2
        )
        .unwrap(),
        StepUpOutcome::Granted {
            used: Some(Used::RecoveryCode { remaining: 9 })
        }
    );
    assert_eq!(stepped(now + 3), Some(now + 2));
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            None,
            Some(&recovery(&codes[0])),
            None,
            now + 3
        )
        .unwrap(),
        StepUpOutcome::Rejected(failure(1))
    );
    assert_eq!(stepped(now + 3), Some(now + 2));
}

#[test]
fn step_up_marks_only_the_session_of_the_account() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    let alices = session(&db, &alice, 1);
    let bobs = session(&db, &bob, 2);
    // Bob's id with Alice's account, and an id nobody has.
    assert_eq!(
        db.step_up(bobs, alice.id, None, None, None, NOW).unwrap(),
        StepUpOutcome::NoSession
    );
    assert_eq!(
        db.step_up(999, alice.id, None, None, None, NOW).unwrap(),
        StepUpOutcome::NoSession
    );
    assert_eq!(
        db.step_up(alices, alice.id, None, None, None, NOW).unwrap(),
        StepUpOutcome::Granted { used: None }
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sessions WHERE stepped_up_at IS NOT NULL"
        ),
        1
    );
    let SessionLookup::Active(found) = db.find_session(&hash(2), &T, NOW).unwrap() else {
        panic!("bob's session is gone");
    };
    assert_eq!(found.stepped_up_at, None);
}

#[test]
fn switching_the_second_factor_off_removes_everything_and_ends_other_sessions() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    enrolled(&db, &bob, &recovery_set(50));
    let current = session(&db, &alice, 1);
    let _other = session(&db, &alice, 2);
    let _bobs = session(&db, &bob, 3);
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, Some(current), None, NOW + 9)
            .unwrap(),
        Disabling::Disabled
    );
    assert_eq!(
        db.second_factor_status(alice.id, NOW).unwrap(),
        SecondFactorStatus {
            totp: TotpState::Off,
            enabled_at: None,
            recovery_codes_remaining: 0,
            recovery_codes_generated_at: None,
            failed_attempts: 0,
            last_failed_at: None,
            passkeys: 0,
            required: false,
            set_up_until: None,
            locked: false,
        }
    );
    assert!(!db.has_second_factor(alice.id).unwrap());
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert_eq!(db.session_count(bob.id).unwrap(), 1);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM second_factor_challenges"),
        0
    );
    // Bob keeps everything.
    assert!(db.has_second_factor(bob.id).unwrap());
    assert_eq!(
        db.second_factor_status(bob.id, NOW)
            .unwrap()
            .recovery_codes_remaining,
        COUNT
    );
    // Nothing is left to switch off a second time.
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, None, None, NOW)
            .unwrap(),
        Disabling::NothingToDisable
    );
    let events = security(&db);
    assert!(events.contains(&row(Some("user:1"), "totp.disabled", "user", alice.id)));
    assert!(events.contains(&row(
        Some("user:1"),
        "session.ended_by_second_factor_change",
        "user",
        alice.id
    )));
}

#[test]
fn abandoning_an_enrolment_keeps_the_other_sessions() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let first = session(&db, &alice, 1);
    let _second = session(&db, &alice, 2);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, Some(first), None, NOW)
            .unwrap(),
        Disabling::Disabled
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(
        db.second_factor_status(alice.id, NOW).unwrap().totp,
        TotpState::Off
    );
    assert!(
        !security(&db)
            .iter()
            .any(|entry| entry.1 == "session.ended_by_second_factor_change")
    );
}

#[test]
fn the_operator_reset_ends_every_session_without_an_actor() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let _first = session(&db, &alice, 1);
    let _second = session(&db, &alice, 2);
    assert!(db.reset_second_factor(alice.id, NOW + 3).unwrap());
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    assert!(!db.has_second_factor(alice.id).unwrap());
    assert_eq!(count(&db, "SELECT COUNT(*) FROM recovery_codes"), 0);
    let events = security(&db);
    assert!(events.contains(&row(None, "totp.reset_by_operator", "user", alice.id)));
    assert!(events.contains(&row(
        Some("user:1"),
        "session.ended_by_second_factor_change",
        "user",
        alice.id
    )));
    // The account can enrol again.
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
}

#[test]
fn a_broken_secret_is_reported_and_never_accepted() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE credentials SET data = 'not base32' WHERE kind = 'totp'",
            [],
        )
        .unwrap();
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    assert!(matches!(
        db.complete_challenge(&hash(10), &totp(code(&secret(), NOW)), NOW),
        Err(DbError::Corrupt("a stored TOTP secret is not valid"))
    ));
    // The same for a pending credential.
    let bob = person(&db, "bob");
    assert_eq!(
        db.begin_totp(bob.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE credentials SET data = 'x' WHERE user_id = ?1 AND kind = 'totp'",
            [bob.id],
        )
        .unwrap();
    assert!(matches!(
        db.confirm_totp(bob.id, &code(&secret(), NOW), &[], None, None, NOW),
        Err(DbError::Corrupt("a stored TOTP secret is not valid"))
    ));
}

#[test]
fn nothing_secret_reaches_the_audit_log() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let id = session(&db, &alice, 1);
    let later = NOW + 10 * STEP_MS;
    let _ = db.create_challenge(alice.id, &hash(10), later).unwrap();
    let _ = db
        .complete_challenge(&hash(10), &recovery(&codes[0]), later)
        .unwrap();
    let _ = db
        .step_up(
            id,
            alice.id,
            None,
            Some(&totp(code(&secret(), later))),
            None,
            later,
        )
        .unwrap();
    let _ = db.regenerate_recovery_codes(alice.id, &hashes(&recovery_set(9)), later);
    let _ = db
        .disable_totp(alice.id, &|_| true, Some(id), None, later)
        .unwrap();
    let everything = format!("{:?}", db.audit_log().unwrap());
    let secret_text = secret().to_base32();
    let leaked: Vec<String> = codes
        .iter()
        .flat_map(|code| [code.to_text(), code.to_text().replace('-', "")])
        .chain([secret_text, "alice".to_owned()])
        .chain(
            hashes(&codes)
                .iter()
                .flat_map(|entry| [migrate::hex(&entry.hash), migrate::hex(&entry.salt)]),
        )
        .filter(|needle| everything.contains(needle.as_str()))
        .collect();
    assert_eq!(leaked, Vec::<String>::new());
    // The flow left these rows, in this order.
    let actions: Vec<String> = security(&db).into_iter().map(|entry| entry.1).collect();
    assert_eq!(
        actions,
        [
            "user.created",
            "totp.enrolment_started",
            "totp.enabled",
            "session.created",
            "recovery_code.used",
            "step_up.granted",
            "recovery_codes.regenerated",
            "totp.disabled",
        ]
    );
}

// ---- wrong codes in a row (ADR 0020 addendum, #283) ----

use proptest::prelude::*;
use stuffcloud_core::second_factor::LOCK_AFTER_FAILURES;

/// 6 hours: the longest wait.
const SIX_HOURS: i64 = 21_600_000;

/// The second step of a login: a challenge with the token `token`, made at `at`, and `factor`
/// given at `at`.
fn attempt(
    db: &Database,
    user: &User,
    token: u8,
    factor: &SecondFactor,
    at: i64,
) -> ChallengeOutcome {
    let _ = db.create_challenge(user.id, &hash(token), at).unwrap();
    db.complete_challenge(&hash(token), factor, at).unwrap()
}

/// A code that is wrong at `at` and a little after (the code of a step that is 10 away).
fn wrong_at(at: i64) -> SecondFactor {
    totp(code_near(&secret(), at, 10))
}

fn stranger() -> SecondFactor {
    recovery(&RecoveryCode::from_bytes([200; CODE_BYTES]))
}

fn standing_of(db: &Database, user: &User) -> (u32, Option<i64>) {
    let status = db.second_factor_status(user.id, NOW).unwrap();
    (status.failed_attempts, status.last_failed_at)
}

fn actions(db: &Database, wanted: &str) -> usize {
    security(db)
        .iter()
        .filter(|entry| entry.1 == wanted)
        .count()
}

fn blocked(user: &User, blocked: Blocked) -> ChallengeOutcome {
    ChallengeOutcome::Blocked {
        user_id: user.id,
        blocked,
    }
}

#[test]
fn the_count_cannot_be_negative_and_a_huge_one_is_reported() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    assert_eq!(standing_of(&db, &alice), (0, None));
    assert!(
        db.lock()
            .unwrap()
            .execute("UPDATE credentials SET failed_attempts = -1", [])
            .is_err()
    );
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE credentials SET failed_attempts = 9999999999 WHERE kind = 'totp'",
            [],
        )
        .unwrap();
    assert!(matches!(
        db.second_factor_status(alice.id, NOW),
        Err(DbError::Corrupt("a stored failure count is out of range"))
    ));
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    assert!(matches!(
        db.complete_challenge(&hash(10), &totp(code(&secret(), NOW)), NOW),
        Err(DbError::Corrupt("a stored failure count is out of range"))
    ));
}

#[test]
fn every_wrong_second_factor_is_counted_and_audited_without_sampling() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    enrolled(&db, &bob, &recovery_set(50));
    let start = NOW + 100 * STEP_MS;
    // Three wrong codes and two wrong recovery codes.
    for n in 1..=3 {
        assert_eq!(
            attempt(
                &db,
                &alice,
                10 + u8::try_from(n).unwrap(),
                &wrong_at(start),
                start
            ),
            rejected(alice.id, n)
        );
    }
    for n in 4..=5 {
        assert_eq!(
            attempt(
                &db,
                &alice,
                10 + u8::try_from(n).unwrap(),
                &stranger(),
                start + 7
            ),
            rejected(alice.id, n)
        );
    }
    assert_eq!(standing_of(&db, &alice), (5, Some(start + 7)));
    // One audit row per wrong one, with ids only, and no sampled `login.failed`; bob is not
    // touched.
    assert_eq!(actions(&db, LOGIN_SECOND_FACTOR_FAILED), 5);
    assert_eq!(actions(&db, "login.failed"), 0);
    assert!(security(&db).contains(&row(
        Some(actor(alice.id).as_str()),
        "login.second_factor_failed",
        "user",
        alice.id
    )));
    assert_eq!(standing_of(&db, &bob), (0, None));
}

#[test]
fn only_a_right_second_factor_resets_the_count() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let start = NOW + 100 * STEP_MS;
    for n in 1..=3 {
        let _ = attempt(
            &db,
            &alice,
            10 + u8::try_from(n).unwrap(),
            &wrong_at(start),
            start,
        );
    }
    assert_eq!(standing_of(&db, &alice), (3, Some(start)));
    // A right password and nothing more is a challenge that nobody completes; a restart is a
    // new connection to the same file.
    let _ = db.create_challenge(alice.id, &hash(60), start + 1).unwrap();
    assert_eq!(standing_of(&db, &alice), (3, Some(start)));
    let path = db.lock().unwrap().path().map(std::path::PathBuf::from);
    drop(db);
    let reopened = Database::open(&path.unwrap()).unwrap();
    assert_eq!(standing_of(&reopened, &alice), (3, Some(start)));
    // A right TOTP code starts the count again.
    let right = totp(code(&secret(), start + STEP_MS));
    assert_eq!(
        attempt(&reopened, &alice, 61, &right, start + STEP_MS),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::Totp
        }
    );
    assert_eq!(standing_of(&reopened, &alice), (0, None));
    // So does a right recovery code.
    for n in 1..=2 {
        let _ = attempt(
            &reopened,
            &alice,
            70 + u8::try_from(n).unwrap(),
            &wrong_at(start),
            start + 2 * STEP_MS,
        );
    }
    assert_eq!(
        standing_of(&reopened, &alice),
        (2, Some(start + 2 * STEP_MS))
    );
    assert_eq!(
        attempt(
            &reopened,
            &alice,
            80,
            &recovery(&codes[0]),
            start + 3 * STEP_MS
        ),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: 9 }
        }
    );
    assert_eq!(standing_of(&reopened, &alice), (0, None));
}

#[test]
fn the_authenticator_app_pauses_after_the_free_failures() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let start = NOW + 100 * STEP_MS;
    for n in 1..=5 {
        assert_eq!(
            attempt(
                &db,
                &alice,
                10 + u8::try_from(n).unwrap(),
                &wrong_at(start),
                start
            ),
            rejected(alice.id, n)
        );
    }
    // The sixth is still checked, starts the first wait, and is the one that alerts.
    assert_eq!(
        attempt(&db, &alice, 20, &wrong_at(start), start),
        ChallengeOutcome::Rejected {
            user_id: alice.id,
            failure: Failure {
                failures: 6,
                alert: Some(FailureAlert::Paused)
            }
        }
    );
    // A challenge that lives through the pause: the code is not checked and not counted.
    let _ = db.create_challenge(alice.id, &hash(30), start).unwrap();
    let right = totp(code(&secret(), start));
    assert_eq!(
        db.complete_challenge(&hash(30), &right, start).unwrap(),
        blocked(&alice, Blocked::Paused { wait_ms: 60_000 })
    );
    assert_eq!(
        db.complete_challenge(&hash(30), &wrong_at(start), start + 59_999)
            .unwrap(),
        blocked(&alice, Blocked::Paused { wait_ms: 1 })
    );
    assert_eq!(standing_of(&db, &alice), (6, Some(start)));
    assert_eq!(
        count(
            &db,
            "SELECT failures FROM second_factor_challenges ORDER BY id DESC LIMIT 1"
        ),
        0
    );
    assert_eq!(actions(&db, LOGIN_SECOND_FACTOR_FAILED), 6);
    // At the end of the wait the right code is checked and accepted: the count starts again.
    let after = start + 60_000;
    assert_eq!(
        db.complete_challenge(&hash(30), &totp(code(&secret(), after)), after)
            .unwrap(),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::Totp
        }
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
}

#[test]
fn the_wait_doubles_with_every_wrong_code() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let mut now = NOW + 100 * STEP_MS;
    for n in 1..=5 {
        let _ = attempt(
            &db,
            &alice,
            10 + u8::try_from(n).unwrap(),
            &wrong_at(now),
            now,
        );
    }
    // The sixth to the ninth wrong code make the next one wait 1, 2, 4 and 8 minutes.
    for (index, wait) in [60_000_i64, 120_000, 240_000, 480_000]
        .into_iter()
        .enumerate()
    {
        let n = 6 + u32::try_from(index).unwrap();
        let token = 20 + u8::try_from(index).unwrap();
        assert_eq!(
            attempt(&db, &alice, token, &wrong_at(now), now),
            rejected(alice.id, n)
        );
        assert_eq!(
            attempt(&db, &alice, token + 50, &wrong_at(now), now),
            blocked(&alice, Blocked::Paused { wait_ms: wait }),
            "{n}"
        );
        now += wait;
    }
}

#[test]
fn a_recovery_code_is_never_held_back_and_ends_the_pause() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let start = NOW + 100 * STEP_MS;
    for n in 1..=6 {
        let _ = attempt(
            &db,
            &alice,
            10 + u8::try_from(n).unwrap(),
            &wrong_at(start),
            start,
        );
    }
    assert_eq!(
        attempt(&db, &alice, 30, &totp(code(&secret(), start)), start),
        blocked(&alice, Blocked::Paused { wait_ms: 60_000 })
    );
    // A wrong recovery code during the wait is checked and counted.
    assert_eq!(
        attempt(&db, &alice, 31, &stranger(), start),
        rejected(alice.id, 7)
    );
    // A right one is accepted at the same moment and ends the pause for the app too.
    assert_eq!(
        attempt(&db, &alice, 32, &recovery(&codes[1]), start),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: 9 }
        }
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
    assert!(matches!(
        attempt(&db, &alice, 33, &totp(code(&secret(), start)), start),
        ChallengeOutcome::Accepted { .. }
    ));
}

#[test]
fn twenty_wrong_codes_lock_the_authenticator_app_until_a_recovery_code() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let start = NOW + 100 * STEP_MS;
    // 19 wrong ones in a row (set directly: the waits are tested above, this is about the end).
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE credentials SET failed_attempts = 19, last_failed_at = ?1 WHERE kind = 'totp'",
            [start],
        )
        .unwrap();
    // The wait after the 19th is the longest, to the millisecond.
    let wait = start + SIX_HOURS;
    assert_eq!(
        attempt(&db, &alice, 10, &totp(code(&secret(), wait - 1)), wait - 1),
        blocked(&alice, Blocked::Paused { wait_ms: 1 })
    );
    // The 20th wrong one locks it, alerts once and writes the lock row.
    assert_eq!(
        attempt(&db, &alice, 11, &wrong_at(wait), wait),
        ChallengeOutcome::Rejected {
            user_id: alice.id,
            failure: Failure {
                failures: 20,
                alert: Some(FailureAlert::Locked)
            }
        }
    );
    assert_eq!(standing_of(&db, &alice), (20, Some(wait)));
    assert_eq!(actions(&db, SECOND_FACTOR_LOCKED), 1);
    assert_eq!(actions(&db, LOGIN_SECOND_FACTOR_FAILED), 1);
    // Locked: a right code is never checked, whenever it comes, and nothing is counted.
    for (index, at) in [wait, wait + SIX_HOURS, wait + 400 * 24 * 3_600_000]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            attempt(
                &db,
                &alice,
                20 + u8::try_from(index).unwrap(),
                &totp(code(&secret(), at)),
                at
            ),
            blocked(&alice, Blocked::Locked),
            "{at}"
        );
    }
    assert_eq!(standing_of(&db, &alice), (20, Some(wait)));
    // Wrong recovery codes are still counted (the count stops at the lock) and audited, and
    // alert nobody a second time.
    assert_eq!(
        attempt(&db, &alice, 30, &stranger(), wait + 1),
        ChallengeOutcome::Rejected {
            user_id: alice.id,
            failure: Failure {
                failures: 20,
                alert: None
            }
        }
    );
    assert_eq!(standing_of(&db, &alice), (20, Some(wait + 1)));
    assert_eq!(actions(&db, LOGIN_SECOND_FACTOR_FAILED), 2);
    assert_eq!(actions(&db, SECOND_FACTOR_LOCKED), 1);
    // A right recovery code unlocks it.
    assert_eq!(
        attempt(&db, &alice, 31, &recovery(&codes[2]), wait + 2),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: 9 }
        }
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
    let later = wait + 3 * STEP_MS;
    assert!(matches!(
        attempt(&db, &alice, 32, &totp(code(&secret(), later)), later),
        ChallengeOutcome::Accepted { .. }
    ));
}

#[test]
fn the_step_up_shares_the_count_and_its_rule() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let id = session(&db, &alice, 1);
    let start = NOW + 100 * STEP_MS;
    // Wrong codes at step-up are counted, audited under their own action, and kept although
    // the step-up failed.
    for n in 1..=5 {
        assert_eq!(
            db.step_up(id, alice.id, None, Some(&wrong_at(start)), None, start)
                .unwrap(),
            StepUpOutcome::Rejected(failure(n))
        );
    }
    assert_eq!(standing_of(&db, &alice), (5, Some(start)));
    assert_eq!(actions(&db, STEP_UP_SECOND_FACTOR_FAILED), 5);
    assert_eq!(actions(&db, LOGIN_SECOND_FACTOR_FAILED), 0);
    // The login and the step-up are one count: a wrong login code is the sixth.
    assert_eq!(
        attempt(&db, &alice, 10, &wrong_at(start), start),
        rejected(alice.id, 6)
    );
    // Paused: the step-up refuses the right code without marking the session or counting.
    let right = totp(code(&secret(), start));
    assert_eq!(
        db.step_up(id, alice.id, None, Some(&right), None, start)
            .unwrap(),
        StepUpOutcome::Blocked(Blocked::Paused { wait_ms: 60_000 })
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sessions WHERE stepped_up_at IS NOT NULL"
        ),
        0
    );
    assert_eq!(standing_of(&db, &alice), (6, Some(start)));
    // A recovery code steps up and resets the count; then the app works again.
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            None,
            Some(&recovery(&codes[0])),
            None,
            start + 1
        )
        .unwrap(),
        StepUpOutcome::Granted {
            used: Some(Used::RecoveryCode { remaining: 9 })
        }
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
    let later = start + 2 * STEP_MS;
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            None,
            Some(&totp(code(&secret(), later))),
            None,
            later
        )
        .unwrap(),
        StepUpOutcome::Granted {
            used: Some(Used::Totp)
        }
    );
    // Locked: the step-up says so too, and asking without a code counts nothing.
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE credentials SET failed_attempts = 20, last_failed_at = ?1 WHERE kind = 'totp'",
            [later],
        )
        .unwrap();
    let much_later = later + 3 * STEP_MS;
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            None,
            Some(&totp(code(&secret(), much_later))),
            None,
            much_later
        )
        .unwrap(),
        StepUpOutcome::Blocked(Blocked::Locked)
    );
    assert_eq!(
        db.step_up(id, alice.id, None, None, None, much_later)
            .unwrap(),
        StepUpOutcome::SecondFactorRequired
    );
    assert_eq!(standing_of(&db, &alice), (20, Some(later)));
}

#[test]
fn a_failed_step_up_does_not_mark_the_session_and_counts_for_the_account_only() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    enrolled(&db, &bob, &recovery_set(50));
    let id = session(&db, &alice, 1);
    let start = NOW + 100 * STEP_MS;
    assert_eq!(
        db.step_up(id, alice.id, None, Some(&wrong_at(start)), None, start)
            .unwrap(),
        StepUpOutcome::Rejected(failure(1))
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sessions WHERE stepped_up_at IS NOT NULL"
        ),
        0
    );
    assert_eq!(standing_of(&db, &alice), (1, Some(start)));
    assert_eq!(standing_of(&db, &bob), (0, None));
}

#[test]
fn switching_the_second_factor_off_and_on_again_starts_the_count_over() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let start = NOW + 100 * STEP_MS;
    for n in 1..=4 {
        let _ = attempt(
            &db,
            &alice,
            10 + u8::try_from(n).unwrap(),
            &wrong_at(start),
            start,
        );
    }
    assert_eq!(standing_of(&db, &alice), (4, Some(start)));
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, None, None, start)
            .unwrap(),
        Disabling::Disabled
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
    enrolled(&db, &alice, &recovery_set(1));
    assert_eq!(standing_of(&db, &alice), (0, None));
    // The operator's reset removes the count with the credential too.
    for n in 1..=2 {
        let _ = attempt(
            &db,
            &alice,
            30 + u8::try_from(n).unwrap(),
            &wrong_at(start),
            start,
        );
    }
    assert_eq!(standing_of(&db, &alice), (2, Some(start)));
    assert!(db.reset_second_factor(alice.id, start).unwrap());
    assert_eq!(standing_of(&db, &alice), (0, None));
}

#[test]
fn a_wrong_confirmation_of_a_pending_credential_is_not_counted() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
    // Only a holder of a session can try it, and it has its own throttle in `app`.
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code_near(&secret(), NOW, 5),
            &[],
            None,
            None,
            NOW
        )
        .unwrap(),
        Confirmation::WrongCode
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
}

/// #43: a wrong code at the set-up has a row, at most one a minute, and the enrolment goes on.
#[test]
fn a_wrong_confirmation_leaves_a_row_once_a_minute() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let _started = db.begin_totp(alice.id, &secret(), None, NOW).unwrap();
    let confirm = |code: &Code, now: i64| {
        db.confirm_totp(alice.id, code, &hashes(&recovery_set(1)), None, None, now)
            .unwrap()
    };
    for (now, rows) in [(NOW, 1), (NOW + 59_999, 1), (NOW + 60_000, 2)] {
        assert_eq!(
            confirm(&code_near(&secret(), now, 5), now),
            Confirmation::WrongCode
        );
        assert_eq!(actions(&db, "totp.confirmation_failed"), rows, "{now}");
    }
    assert!(security(&db).contains(&row(
        Some(&actor(alice.id)),
        "totp.confirmation_failed",
        USER_KIND,
        alice.id
    )));
    let now = NOW + 60_000;
    assert_eq!(
        confirm(&code(&secret(), now), now),
        Confirmation::Confirmed { ended_sessions: 0 }
    );
    assert_eq!(actions(&db, "totp.confirmation_failed"), 2);
}

/// What a person or an attacker can do to an account, for the property test.
#[derive(Debug, Clone, Copy)]
enum Step {
    WrongCode,
    WrongRecoveryCode,
    RightRecoveryCode,
    PasswordOnly,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        5 => Just(Step::WrongCode),
        3 => Just(Step::WrongRecoveryCode),
        1 => Just(Step::RightRecoveryCode),
        2 => Just(Step::PasswordOnly),
    ]
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// The stored count only grows (to the lock) until a right second factor resets it; a
    /// right password and a new challenge change nothing; a locked app refuses every code, and
    /// a recovery code always works.
    #[test]
    fn the_stored_count_follows_the_rule(steps in proptest::collection::vec(step(), 0..40)) {
        let (_dir, db) = db();
        let alice = person(&db, "alice");
        let codes = recovery_set(1);
        enrolled(&db, &alice, &codes);
        let mut unused = codes.iter();
        let mut model = 0_u32;
        let mut now = NOW + 100 * STEP_MS;
        for (index, step) in steps.into_iter().enumerate() {
            // Far apart: the waits of the rule never get in the way of what is counted here.
            now += 2 * SIX_HOURS;
            let token = 10 + u8::try_from(index).unwrap();
            let before = model;
            match step {
                Step::WrongCode => {
                    let outcome = attempt(&db, &alice, token, &wrong_at(now), now);
                    if before >= LOCK_AFTER_FAILURES {
                        prop_assert_eq!(outcome, blocked(&alice, Blocked::Locked));
                    } else {
                        model = before + 1;
                        prop_assert!(
                            matches!(outcome, ChallengeOutcome::Rejected { .. }),
                            "{outcome:?}"
                        );
                    }
                }
                Step::WrongRecoveryCode => {
                    let outcome = attempt(&db, &alice, token, &stranger(), now);
                    model = (before + 1).min(LOCK_AFTER_FAILURES);
                    prop_assert!(
                            matches!(outcome, ChallengeOutcome::Rejected { .. }),
                            "{outcome:?}"
                        );
                }
                Step::RightRecoveryCode => {
                    if let Some(code) = unused.next() {
                        let outcome = attempt(&db, &alice, token, &recovery(code), now);
                        prop_assert!(
                            matches!(outcome, ChallengeOutcome::Accepted { .. }),
                            "{outcome:?}"
                        );
                        model = 0;
                    }
                }
                Step::PasswordOnly => {
                    let _ = db.create_challenge(alice.id, &hash(token), now).unwrap();
                }
            }
            let (stored, _last) = standing_of(&db, &alice);
            prop_assert_eq!(stored, model);
            prop_assert!(model >= before || matches!(step, Step::RightRecoveryCode));
            prop_assert!(stored <= LOCK_AFTER_FAILURES);
        }
    }
}

// ---- rotation of the session (ADR 0020 addendum, #282) ----

fn rotation(byte: u8) -> Rotation {
    Rotation {
        token_hash: hash(byte),
        csrf_hash: hash(byte.wrapping_add(100)),
    }
}

fn active_session(db: &Database, token: u8, now: i64) -> Session {
    match db.find_session(&hash(token), &T, now).unwrap() {
        SessionLookup::Active(found) => found,
        other => panic!("{other:?}"),
    }
}

#[test]
fn confirming_rotates_the_kept_session_and_ends_the_others() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let kept = session(&db, &alice, 1);
    let _other = session(&db, &alice, 2);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), Some(kept), NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code(&secret(), NOW),
            &hashes(&recovery_set(1)),
            Some(kept),
            Some(&rotation(7)),
            NOW + 5
        )
        .unwrap(),
        Confirmation::Confirmed { ended_sessions: 1 }
    );
    // The old tokens are dead, the new ones are the same session with the same age.
    assert_eq!(
        db.find_session(&hash(1), &T, NOW + 6).unwrap(),
        SessionLookup::Unknown
    );
    let found = active_session(&db, 7, NOW + 6);
    assert_eq!(found.id, kept);
    assert_eq!(found.created_at, NOW);
    assert_eq!(found.csrf_hash, hash(107));
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert!(security(&db).contains(&row(
        Some(actor(alice.id).as_str()),
        "session.rotated",
        "session",
        kept
    )));
}

#[test]
fn confirming_for_a_session_that_is_gone_changes_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let kept = session(&db, &alice, 1);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), Some(kept + 100), NOW)
            .unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code(&secret(), NOW),
            &hashes(&recovery_set(1)),
            Some(kept + 100),
            Some(&rotation(7)),
            NOW + 5
        )
        .unwrap(),
        Confirmation::NoSession
    );
    // Rolled back: still pending, no codes, the existing session untouched and not rotated.
    assert_eq!(
        db.second_factor_status(alice.id, NOW).unwrap().totp,
        TotpState::Pending
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM recovery_codes"), 0);
    assert_eq!(active_session(&db, 1, NOW).id, kept);
    assert_eq!(actions(&db, "session.rotated"), 0);
    assert_eq!(actions(&db, "totp.enabled"), 0);
}

#[test]
fn a_rotation_without_a_kept_session_has_nothing_to_rotate() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let _only = session(&db, &alice, 1);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code(&secret(), NOW),
            &[],
            None,
            Some(&rotation(7)),
            NOW + 5
        )
        .unwrap(),
        Confirmation::Confirmed { ended_sessions: 1 }
    );
    assert_eq!(actions(&db, "session.rotated"), 0);
    // Switching off with a rotation but no kept session changes no token either.
    let _third = session(&db, &alice, 3);
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, None, Some(&rotation(8)), NOW + 6)
            .unwrap(),
        Disabling::Disabled
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    assert_eq!(actions(&db, "session.rotated"), 0);
}

#[test]
fn switching_off_rotates_the_kept_session_and_ends_the_others() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let kept = session(&db, &alice, 1);
    let _other = session(&db, &alice, 2);
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, Some(kept), Some(&rotation(7)), NOW + 9)
            .unwrap(),
        Disabling::Disabled
    );
    assert_eq!(
        db.find_session(&hash(1), &T, NOW + 10).unwrap(),
        SessionLookup::Unknown
    );
    assert_eq!(active_session(&db, 7, NOW + 10).id, kept);
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert_eq!(actions(&db, "session.rotated"), 1);
}

#[test]
fn abandoning_an_enrolment_rotates_the_kept_session_and_keeps_the_others() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let kept = session(&db, &alice, 1);
    let _other = session(&db, &alice, 2);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, Some(kept), Some(&rotation(7)), NOW)
            .unwrap(),
        Disabling::Disabled
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(active_session(&db, 7, NOW).id, kept);
    // Nothing to remove: nothing rotates.
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, Some(kept), Some(&rotation(9)), NOW)
            .unwrap(),
        Disabling::NothingToDisable
    );
    assert_eq!(
        db.find_session(&hash(9), &T, NOW).unwrap(),
        SessionLookup::Unknown
    );
}

#[test]
fn switching_off_for_a_session_that_is_gone_changes_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let kept = session(&db, &alice, 1);
    assert_eq!(
        db.disable_totp(
            alice.id,
            &|_| true,
            Some(kept + 100),
            Some(&rotation(7)),
            NOW + 9
        )
        .unwrap(),
        Disabling::NoSession
    );
    assert!(db.has_second_factor(alice.id).unwrap());
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert_eq!(actions(&db, "totp.disabled"), 0);
}

#[test]
fn a_step_up_rotates_the_session_it_marks() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let id = session(&db, &alice, 1);
    let other = session(&db, &alice, 2);
    assert_eq!(
        db.step_up(id, alice.id, None, None, Some(&rotation(7)), NOW + 1000)
            .unwrap(),
        StepUpOutcome::Granted { used: None }
    );
    // The old token is dead; the new one is the stepped-up session; the other is not touched.
    assert_eq!(
        db.find_session(&hash(1), &T, NOW + 2000).unwrap(),
        SessionLookup::Unknown
    );
    let found = active_session(&db, 7, NOW + 2000);
    assert_eq!(found.id, id);
    assert_eq!(found.stepped_up_at, Some(NOW + 1000));
    assert_eq!(found.csrf_hash, hash(107));
    let untouched = active_session(&db, 2, NOW + 2000);
    assert_eq!(untouched.id, other);
    assert_eq!(untouched.stepped_up_at, None);
    assert_eq!(actions(&db, "session.rotated"), 1);
    assert_eq!(actions(&db, "step_up.granted"), 1);
}

#[test]
fn a_refused_step_up_rotates_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let id = session(&db, &alice, 1);
    let start = NOW + 100 * STEP_MS;
    // No code, a wrong code, and a session that does not exist.
    assert_eq!(
        db.step_up(id, alice.id, None, None, Some(&rotation(7)), start)
            .unwrap(),
        StepUpOutcome::SecondFactorRequired
    );
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            None,
            Some(&wrong_at(start)),
            Some(&rotation(7)),
            start
        )
        .unwrap(),
        StepUpOutcome::Rejected(failure(1))
    );
    assert_eq!(
        db.step_up(
            999,
            alice.id,
            None,
            Some(&recovery(&codes[0])),
            Some(&rotation(7)),
            start
        )
        .unwrap(),
        StepUpOutcome::NoSession
    );
    assert_eq!(
        db.find_session(&hash(7), &T, start).unwrap(),
        SessionLookup::Unknown
    );
    assert_eq!(active_session(&db, 1, start).id, id);
    assert_eq!(actions(&db, "session.rotated"), 0);
    // The recovery code of the attempt for a session that does not exist was not used up.
    assert_eq!(
        db.second_factor_status(alice.id, NOW)
            .unwrap()
            .recovery_codes_remaining,
        COUNT
    );
}

// ---- hardening (ADR 0020 addendum, #284) ----

use stuffcloud_core::account::{Identifier, Login};

use crate::migrate::{self, MIGRATIONS, checksum};
use crate::{ResetIssue, RoleChange};

/// How many sign-in challenges an account has open.
fn challenges_of(db: &Database, user: &User) -> i64 {
    db.lock()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM second_factor_challenges WHERE user_id = ?1",
            [user.id],
            |row| row.get(0),
        )
        .unwrap()
}

fn last_step_of(db: &Database, user: &User) -> Option<i64> {
    db.lock()
        .unwrap()
        .query_row(
            "SELECT last_step FROM credentials WHERE user_id = ?1 AND kind = 'totp'",
            [user.id],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn a_password_change_ends_the_open_challenges_of_that_account_only() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    enrolled(&db, &bob, &recovery_set(50));
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    let _ = db.create_challenge(alice.id, &hash(11), NOW).unwrap();
    let _ = db.create_challenge(bob.id, &hash(12), NOW).unwrap();
    // An account that does not exist is refused and ends nothing.
    assert!(matches!(
        db.set_password(999, "phc", None, NOW),
        Err(DbError::UnknownUser(999))
    ));
    assert_eq!(challenges_of(&db, &alice), 2);
    assert_eq!(
        db.set_password(alice.id, "new-phc", None, NOW + 1).unwrap(),
        0
    );
    assert_eq!(challenges_of(&db, &alice), 0);
    assert_eq!(challenges_of(&db, &bob), 1);
    // The code that was phished for the old password finishes nothing, is not used up and is not
    // counted against the account.
    let phished = totp(code(&secret(), NOW + 2));
    assert_eq!(
        db.complete_challenge(&hash(10), &phished, NOW + 2).unwrap(),
        ChallengeOutcome::Unknown
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
    assert_eq!(last_step_of(&db, &alice), Some(step_at(NOW / 1000)));
    // The other account's challenge still works.
    assert!(matches!(
        db.complete_challenge(
            &hash(12),
            &totp(code(&secret(), NOW + STEP_MS)),
            NOW + STEP_MS
        )
        .unwrap(),
        ChallengeOutcome::Accepted { .. }
    ));
}

#[test]
fn a_password_reset_ends_the_open_challenges_of_that_account_only() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    enrolled(&db, &bob, &recovery_set(50));
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    let _ = db.create_challenge(bob.id, &hash(12), NOW).unwrap();
    let login = Login::parse("alice").unwrap();
    assert!(matches!(
        db.issue_password_reset(&login, &hash(40), None, NOW + 10_000, NOW)
            .unwrap(),
        ResetIssue::Issued(_)
    ));
    // A token that is unknown, or expired, redeems nothing and ends nothing.
    assert_eq!(
        db.redeem_password_reset(&hash(41), "x", false, NOW + 1)
            .unwrap(),
        None
    );
    assert_eq!(
        db.redeem_password_reset(&hash(40), "x", false, NOW + 10_000)
            .unwrap(),
        None
    );
    assert_eq!(challenges_of(&db, &alice), 1);
    assert!(
        db.redeem_password_reset(&hash(40), "reset-phc", false, NOW + 1)
            .unwrap()
            .is_some()
    );
    assert_eq!(challenges_of(&db, &alice), 0);
    assert_eq!(challenges_of(&db, &bob), 1);
    assert_eq!(
        db.complete_challenge(
            &hash(10),
            &totp(code(&secret(), NOW + STEP_MS)),
            NOW + STEP_MS
        )
        .unwrap(),
        ChallengeOutcome::Unknown
    );
}

#[test]
fn a_change_of_role_ends_the_open_challenges_and_the_same_role_does_not() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    enrolled(&db, &bob, &recovery_set(50));
    let _ = db.create_challenge(alice.id, &hash(10), NOW).unwrap();
    let _ = db.create_challenge(bob.id, &hash(12), NOW).unwrap();
    // Setting the role the account has changes nothing at all.
    assert_eq!(
        db.set_role(alice.id, Role::User, None, NOW + 1).unwrap(),
        RoleChange {
            previous: Role::User,
            ended_sessions: 0
        }
    );
    assert_eq!(challenges_of(&db, &alice), 1);
    // A change ends the challenge, so the login that began under the old role starts again.
    let change = db
        .set_role(alice.id, Role::Admin, Some("user:9"), NOW + 2)
        .unwrap();
    assert_eq!(change.previous, Role::User);
    assert_eq!(challenges_of(&db, &alice), 0);
    assert_eq!(challenges_of(&db, &bob), 1);
    assert_eq!(
        db.complete_challenge(
            &hash(10),
            &totp(code(&secret(), NOW + STEP_MS)),
            NOW + STEP_MS
        )
        .unwrap(),
        ChallengeOutcome::Unknown
    );
}

#[test]
fn a_pending_enrolment_is_confirmed_only_by_the_session_that_started_it() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let first = session(&db, &alice, 1);
    let second = session(&db, &alice, 2);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), Some(first), NOW)
            .unwrap(),
        Enrolment::Started
    );
    let confirm = |keep: Option<i64>| {
        db.confirm_totp(
            alice.id,
            &code(&secret(), NOW),
            &hashes(&recovery_set(1)),
            keep,
            None,
            NOW + 1,
        )
        .unwrap()
    };
    // Another session, and no session at all, cannot; nothing changes.
    assert_eq!(confirm(Some(second)), Confirmation::OtherSession);
    assert_eq!(confirm(None), Confirmation::OtherSession);
    assert_eq!(confirm(Some(first + 1000)), Confirmation::OtherSession);
    assert_eq!(
        db.second_factor_status(alice.id, NOW + 1).unwrap().totp,
        TotpState::Pending
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM recovery_codes"), 0);
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(actions(&db, "totp.enabled"), 0);
    // From the right session a wrong code is a wrong code, not a problem of the session.
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code_near(&secret(), NOW, 5),
            &[],
            Some(first),
            None,
            NOW + 1
        )
        .unwrap(),
        Confirmation::WrongCode
    );
    assert_eq!(
        confirm(Some(first)),
        Confirmation::Confirmed { ended_sessions: 1 }
    );
}

#[test]
fn an_enrolment_without_a_session_is_confirmed_without_one() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let only = session(&db, &alice, 1);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    // Bound to nothing: no session can claim it.
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code(&secret(), NOW),
            &[],
            Some(only),
            None,
            NOW + 1
        )
        .unwrap(),
        Confirmation::OtherSession
    );
    assert_eq!(
        db.confirm_totp(alice.id, &code(&secret(), NOW), &[], None, None, NOW + 1)
            .unwrap(),
        Confirmation::Confirmed { ended_sessions: 1 }
    );
}

#[test]
fn starting_again_binds_the_enrolment_to_the_new_session() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let first = session(&db, &alice, 1);
    let second = session(&db, &alice, 2);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), Some(first), NOW)
            .unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.begin_totp(alice.id, &secret(), Some(second), NOW + 1)
            .unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM credentials WHERE kind = 'totp'"),
        1
    );
    let confirm = |keep: i64| {
        db.confirm_totp(
            alice.id,
            &code(&secret(), NOW),
            &hashes(&recovery_set(1)),
            Some(keep),
            None,
            NOW + 2,
        )
        .unwrap()
    };
    assert_eq!(confirm(first), Confirmation::OtherSession);
    assert_eq!(
        confirm(second),
        Confirmation::Confirmed { ended_sessions: 1 }
    );
}

#[test]
fn a_pending_enrolment_expires_to_the_millisecond() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let only = session(&db, &alice, 1);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), Some(only), NOW).unwrap(),
        Enrolment::Started
    );
    let ttl = PENDING_TOTP_TTL_MS;
    let confirm = |code_ms: i64, now: i64| {
        db.confirm_totp(
            alice.id,
            &code(&secret(), code_ms),
            &hashes(&recovery_set(1)),
            Some(only),
            None,
            now,
        )
        .unwrap()
    };
    // Too late, with a right code: the expiry is checked before the code.
    for late in [NOW + ttl, NOW + ttl + 1, NOW + 10 * ttl] {
        assert_eq!(confirm(late, late), Confirmation::Expired, "{late}");
    }
    // A wrong code that is too late is still too late, not a wrong code.
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code_near(&secret(), NOW + ttl, 5),
            &[],
            Some(only),
            None,
            NOW + ttl
        )
        .unwrap(),
        Confirmation::Expired
    );
    // Nothing changed: the row stays until the purge, and it reads as none from the last
    // millisecond on.
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM credentials WHERE kind = 'totp'"),
        1
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM recovery_codes"), 0);
    assert_eq!(
        db.second_factor_status(alice.id, NOW + ttl - 1)
            .unwrap()
            .totp,
        TotpState::Pending
    );
    let gone = db.second_factor_status(alice.id, NOW + ttl).unwrap();
    assert_eq!(
        gone,
        SecondFactorStatus {
            totp: TotpState::Off,
            enabled_at: None,
            recovery_codes_remaining: 0,
            recovery_codes_generated_at: None,
            failed_attempts: 0,
            last_failed_at: None,
            passkeys: 0,
            required: false,
            set_up_until: None,
            locked: false,
        }
    );
    // One millisecond earlier it is still good.
    assert_eq!(
        confirm(NOW + ttl - 1, NOW + ttl - 1),
        Confirmation::Confirmed { ended_sessions: 0 }
    );
}

#[test]
fn an_expired_enrolment_can_be_started_again() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let only = session(&db, &alice, 1);
    assert_eq!(
        db.begin_totp(alice.id, &secret(), Some(only), NOW).unwrap(),
        Enrolment::Started
    );
    let later = NOW + PENDING_TOTP_TTL_MS;
    let other = Secret::from_bytes(*b"abcdefghijklmnopqrst");
    assert_eq!(
        db.begin_totp(alice.id, &other, Some(only), later).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM credentials WHERE kind = 'totp'"),
        1
    );
    assert_eq!(
        count(
            &db,
            &format!("SELECT created_at FROM credentials WHERE created_at = {later}")
        ),
        later
    );
    // The first secret is gone with its row; the new one confirms.
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code(&secret(), later + 1),
            &[],
            Some(only),
            None,
            later + 1
        )
        .unwrap(),
        Confirmation::WrongCode
    );
    assert_eq!(
        db.confirm_totp(
            alice.id,
            &code(&other, later + 1),
            &hashes(&recovery_set(1)),
            Some(only),
            None,
            later + 1
        )
        .unwrap(),
        Confirmation::Confirmed { ended_sessions: 0 }
    );
}

#[test]
fn expired_pending_enrolments_are_purged_and_nothing_else() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    let carol = person(&db, "carol");
    let ttl = PENDING_TOTP_TTL_MS;
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.begin_totp(bob.id, &secret(), None, NOW + 1000).unwrap(),
        Enrolment::Started
    );
    enrolled(&db, &carol, &recovery_set(1));
    let pending = |user: &User| {
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM credentials WHERE user_id = {} AND confirmed_at IS NULL",
                user.id
            ),
        )
    };
    // One millisecond early: nothing goes.
    assert_eq!(db.purge_expired_tokens(NOW + ttl - 1).unwrap(), 0);
    assert_eq!((pending(&alice), pending(&bob)), (1, 1));
    // On the millisecond: the first one goes, the second one (started later) stays.
    assert_eq!(db.purge_expired_tokens(NOW + ttl).unwrap(), 1);
    assert_eq!((pending(&alice), pending(&bob)), (0, 1));
    assert_eq!(db.purge_expired_tokens(NOW + ttl + 999).unwrap(), 0);
    assert_eq!(db.purge_expired_tokens(NOW + ttl + 1000).unwrap(), 1);
    assert_eq!((pending(&alice), pending(&bob)), (0, 0));
    // An active credential and its recovery codes are never purged, however old.
    assert_eq!(db.purge_expired_tokens(NOW + 1000 * ttl).unwrap(), 0);
    assert!(db.has_second_factor(carol.id).unwrap());
    // The age of an active credential never makes it "none": only a pending one runs out.
    let status = db.second_factor_status(carol.id, NOW + 1000 * ttl).unwrap();
    assert_eq!(status.totp, TotpState::Active);
    assert_eq!(status.enabled_at, Some(NOW));
    assert_eq!(status.recovery_codes_remaining, COUNT);
}

#[test]
fn every_recovery_code_of_a_set_is_stored_with_a_salt_of_its_own() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let rows: Vec<(Vec<u8>, Vec<u8>)> = {
        let conn = db.lock().unwrap();
        let mut statement = conn
            .prepare("SELECT salt, code_hash FROM recovery_codes WHERE user_id = ?1 ORDER BY id")
            .unwrap();
        statement
            .query_map([alice.id], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(rows.len(), COUNT);
    let mut salts: Vec<&Vec<u8>> = rows.iter().map(|(salt, _hash)| salt).collect();
    salts.sort();
    salts.dedup();
    assert_eq!(salts.len(), COUNT, "no two codes share a salt");
    for ((salt, stored), code) in rows.iter().zip(&codes) {
        assert_eq!(salt.len(), SALT_BYTES);
        assert_eq!(stored.len(), 32);
        assert_eq!(stored[..], recovery_digest(salt, code)[..]);
    }
}

/// The rows of a table of recovery codes get a salt that is NULL or exactly 16 bytes.
#[test]
fn a_salt_of_the_wrong_length_is_refused_by_the_table() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let insert = |salt: Option<&[u8]>| {
        db.lock().unwrap().execute(
            "INSERT INTO recovery_codes (user_id, code_hash, salt, created_at)
             VALUES (?1, randomblob(32), ?2, 0)",
            params![alice.id, salt],
        )
    };
    assert!(insert(None).is_ok());
    assert!(insert(Some(&[0; SALT_BYTES])).is_ok());
    assert!(insert(Some(&[0; SALT_BYTES - 1])).is_err());
    assert!(insert(Some(&[0; SALT_BYTES + 1])).is_err());
    assert!(insert(Some(&[])).is_err());
}

#[test]
fn a_recovery_code_matches_only_with_its_own_salt() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let now = NOW + 100 * STEP_MS;
    {
        let conn = db.lock().unwrap();
        // Row 1: another salt than the hash was made with. Row 2: no salt at all (the unsalted
        // form of before), but a hash that was made with one.
        let _rows = conn
            .execute(
                "UPDATE recovery_codes SET salt = ?1 WHERE user_id = ?2 AND code_hash = ?3",
                params![
                    &[99_u8; SALT_BYTES][..],
                    alice.id,
                    &hashes(&codes)[0].hash[..]
                ],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "UPDATE recovery_codes SET salt = NULL WHERE user_id = ?1 AND code_hash = ?2",
                params![alice.id, &hashes(&codes)[1].hash[..]],
            )
            .unwrap();
    }
    for (token, code) in (20_u8..).zip(&codes[..2]) {
        let outcome = attempt(&db, &alice, token, &recovery(code), now);
        assert!(
            matches!(outcome, ChallengeOutcome::Rejected { .. }),
            "{outcome:?}"
        );
    }
    // The rows nobody touched still match.
    let outcome = attempt(&db, &alice, 30, &recovery(&codes[2]), now);
    assert_eq!(
        outcome,
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: 9 }
        }
    );
}

#[test]
fn a_recovery_code_from_before_the_salt_still_works_once() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    // A code as migration 0006 found it: no salt, the domain-separated SHA-256 of the code.
    let old = RecoveryCode::from_bytes([77; CODE_BYTES]);
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO recovery_codes (user_id, code_hash, created_at) VALUES (?1, ?2, ?3)",
            params![alice.id, &legacy_hash(&old)[..], NOW],
        )
        .unwrap();
    let now = NOW + 100 * STEP_MS;
    assert_eq!(
        db.second_factor_status(alice.id, now)
            .unwrap()
            .recovery_codes_remaining,
        COUNT + 1
    );
    assert_eq!(
        attempt(&db, &alice, 20, &recovery(&old), now),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: COUNT }
        }
    );
    // Once: the second use is a wrong code.
    assert!(matches!(
        attempt(&db, &alice, 21, &recovery(&old), now),
        ChallengeOutcome::Rejected { .. }
    ));
    // The salted codes work next to it.
    assert_eq!(
        attempt(&db, &alice, 22, &recovery(&codes[3]), now),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode {
                remaining: COUNT - 1
            }
        }
    );
}

#[test]
fn using_a_recovery_code_uses_up_exactly_its_row() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let now = NOW + 100 * STEP_MS;
    assert!(matches!(
        attempt(&db, &alice, 20, &recovery(&codes[4]), now),
        ChallengeOutcome::Accepted { .. }
    ));
    let used: Vec<i64> = {
        let conn = db.lock().unwrap();
        let mut statement = conn
            .prepare("SELECT id FROM recovery_codes WHERE used_at = ?1")
            .unwrap();
        statement
            .query_map([now], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(used.len(), 1);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM recovery_codes WHERE used_at IS NULL"
        ),
        i64::try_from(COUNT).unwrap() - 1
    );
    assert_eq!(actions(&db, "recovery_code.used"), 1);
    // The row of the code is the fifth one of the set.
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM recovery_codes WHERE id = {} AND code_hash = x'{}'",
                used[0],
                migrate::hex(&hashes(&codes)[4].hash)
            )
        ),
        1
    );
}

#[test]
fn a_recovery_code_of_one_account_does_not_work_for_another() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    // The same codes with the same salts: the two accounts hold identical rows.
    let shared = recovery_set(1);
    enrolled(&db, &alice, &shared);
    enrolled(&db, &bob, &shared);
    let now = NOW + 100 * STEP_MS;
    assert_eq!(
        attempt(&db, &bob, 20, &recovery(&shared[0]), now),
        ChallengeOutcome::Accepted {
            user_id: bob.id,
            used: Used::RecoveryCode {
                remaining: COUNT - 1
            }
        }
    );
    assert_eq!(
        db.second_factor_status(alice.id, now)
            .unwrap()
            .recovery_codes_remaining,
        COUNT
    );
    // A code that only alice has is a wrong code for bob.
    let only_alice = recovery_set(100);
    let _ = db
        .regenerate_recovery_codes(alice.id, &hashes(&only_alice), now)
        .unwrap();
    assert!(matches!(
        attempt(&db, &bob, 21, &recovery(&only_alice[0]), now),
        ChallengeOutcome::Rejected { .. }
    ));
    assert_eq!(
        db.second_factor_status(alice.id, now)
            .unwrap()
            .recovery_codes_remaining,
        COUNT
    );
}

/// The rows of a database as the first build of A-05 (schema version 4) left them: a password,
/// an active authenticator, an enrolment nobody confirmed, three unsalted recovery codes and an
/// open challenge.
fn insert_version_four_rows(db: &Database, alice: &User, bob: &User, old_codes: &[RecoveryCode]) {
    let conn = db.lock().unwrap();
    let _rows = conn
        .execute(
            "INSERT INTO credentials (user_id, kind, data, created_at, last_used_at)
             VALUES (?1, 'password', 'phc-of-alice', ?2, ?2)",
            params![alice.id, NOW],
        )
        .unwrap();
    // Alice has an active authenticator that was used once.
    let _rows = conn
        .execute(
            "INSERT INTO credentials (user_id, kind, data, created_at, confirmed_at, last_step, last_used_at)
             VALUES (?1, 'totp', ?2, ?3, ?3, ?4, ?3)",
            params![alice.id, secret().to_base32(), NOW, step_at(NOW / 1000)],
        )
        .unwrap();
    // Bob started an enrolment and never confirmed it.
    let _rows = conn
        .execute(
            "INSERT INTO credentials (user_id, kind, data, created_at)
             VALUES (?1, 'totp', ?2, ?3)",
            params![bob.id, secret().to_base32(), NOW],
        )
        .unwrap();
    for code in &old_codes[..3] {
        let _rows = conn
            .execute(
                "INSERT INTO recovery_codes (user_id, code_hash, created_at) VALUES (?1, ?2, ?3)",
                params![alice.id, &legacy_hash(code)[..], NOW],
            )
            .unwrap();
    }
    let _rows = conn
        .execute(
            "INSERT INTO second_factor_challenges (token_hash, user_id, created_at, expires_at, failures)
             VALUES (?1, ?2, ?3, ?4, 2)",
            params![&hash(10)[..], alice.id, NOW, NOW + CHALLENGE_TTL_MS],
        )
        .unwrap();
}

/// Runs migration `0005` and then `0006` on the database of [`insert_version_four_rows`] and
/// checks what each leaves behind: counters, versions and checksums.
fn run_migrations_five_and_six(db: &Database, users: [&User; 2]) {
    // Migration 0005 on that database: the credential rows get a count of 0 and no moment.
    let report = migrate::migrate(&mut db.lock().unwrap(), &MIGRATIONS[..5]).unwrap();
    assert_eq!(report.applied, vec![5]);
    for user in users {
        let (failed, last): (i64, Option<i64>) = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT failed_attempts, last_failed_at FROM credentials
                 WHERE user_id = ?1 AND kind = 'totp'",
                [user.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((failed, last), (0, None));
    }
    // Migration 0006 on top (the later ones are applied by their own test).
    let report = migrate::migrate(&mut db.lock().unwrap(), &MIGRATIONS[..6]).unwrap();
    assert_eq!(report.applied, vec![6]);
    assert_eq!(report.version, 6);
    let again = migrate::migrate(&mut db.lock().unwrap(), &MIGRATIONS[..6]).unwrap();
    assert_eq!(again.applied, Vec::<u32>::new());
    for version in [5_i64, 6] {
        let recorded: String = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT checksum FROM schema_migrations WHERE version = ?1",
                [version],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            recorded,
            checksum(MIGRATIONS[usize::try_from(version).unwrap() - 1].sql)
        );
    }
}

/// An enrolment from before migration `0006` has no session on record: no session can confirm
/// it, and it expires like any other.
fn assert_old_enrolment_is_unconfirmable(db: &Database, bob: &User, bob_session: i64) {
    assert_eq!(
        db.second_factor_status(bob.id, NOW + 1).unwrap().totp,
        TotpState::Pending
    );
    assert_eq!(
        db.confirm_totp(
            bob.id,
            &code(&secret(), NOW + 1),
            &[],
            Some(bob_session),
            None,
            NOW + 1
        )
        .unwrap(),
        Confirmation::OtherSession
    );
    assert_eq!(
        db.confirm_totp(
            bob.id,
            &code(&secret(), NOW + PENDING_TOTP_TTL_MS),
            &[],
            Some(bob_session),
            None,
            NOW + PENDING_TOTP_TTL_MS
        )
        .unwrap(),
        Confirmation::Expired
    );
}

#[test]
fn migrations_five_and_six_keep_the_rows_of_an_existing_database() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("upgrade.sqlite3")).unwrap();
    // A database as the first build of A-05 (schema version 4) left it.
    let report = migrate::migrate(&mut db.lock().unwrap(), &MIGRATIONS[..4]).unwrap();
    assert_eq!(report.applied, vec![1, 2, 3, 4]);
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    let alice_session = old_session(&db, &alice, 1);
    let bob_session = old_session(&db, &bob, 2);
    let old_codes = recovery_set(1);
    insert_version_four_rows(&db, &alice, &bob, &old_codes);

    run_migrations_five_and_six(&db, [&alice, &bob]);
    // The code of today reads tables and columns of later migrations (passkeys, disabled accounts).
    let _report = db.migrate().unwrap();

    // The rows are what they were.
    assert_eq!(
        db.second_factor_status(alice.id, NOW + 1).unwrap(),
        SecondFactorStatus {
            totp: TotpState::Active,
            enabled_at: Some(NOW),
            recovery_codes_remaining: 3,
            recovery_codes_generated_at: Some(NOW),
            failed_attempts: 0,
            last_failed_at: None,
            passkeys: 0,
            required: false,
            set_up_until: None,
            locked: false,
        }
    );
    assert_eq!(last_step_of(&db, &alice), Some(step_at(NOW / 1000)));
    assert_eq!(
        db.password_record(&Identifier::Login(Login::parse("alice").unwrap()))
            .unwrap()
            .and_then(|record| record.hash)
            .as_deref(),
        Some("phc-of-alice")
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM recovery_codes WHERE salt IS NULL"
        ),
        3
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM credentials WHERE enrolment_session_id IS NOT NULL"
        ),
        0
    );
    assert!(matches!(
        db.find_session(&hash(1), &T, NOW).unwrap(),
        SessionLookup::Active(found) if found.id == alice_session
    ));
    assert_old_enrolment_is_unconfirmable(&db, &bob, bob_session);
    // The challenge that was open keeps working, with a recovery code of before the salt.
    assert_eq!(
        db.complete_challenge(&hash(10), &recovery(&old_codes[1]), NOW + 1)
            .unwrap(),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: 2 }
        }
    );
    // A new set replaces the unsalted ones with salted ones, and the owner can ask for one.
    let fresh = recovery_set(100);
    assert!(
        db.regenerate_recovery_codes(alice.id, &hashes(&fresh), NOW + 2)
            .unwrap()
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM recovery_codes WHERE salt IS NULL"
        ),
        0
    );
    assert!(matches!(
        attempt(&db, &alice, 11, &recovery(&old_codes[0]), NOW + 3),
        ChallengeOutcome::Rejected { .. }
    ));
    assert!(matches!(
        attempt(&db, &alice, 12, &recovery(&fresh[0]), NOW + 4),
        ChallengeOutcome::Accepted { .. }
    ));
}

proptest! {
    /// An entry is the SHA-256 of domain, salt and code, whatever they are; a salt that differs
    /// in any byte, and no salt at all, give another hash.
    #[test]
    fn an_entry_hashes_domain_salt_and_code(
        code in any::<[u8; CODE_BYTES]>(),
        salt in any::<[u8; SALT_BYTES]>(),
        flip in 0..SALT_BYTES,
    ) {
        let code = RecoveryCode::from_bytes(code);
        let entry = recovery_entry(&code, salt);
        let mut plain = Sha256::new();
        plain.update(b"stuffcloud recovery code v1\0");
        plain.update(salt);
        plain.update(code.as_bytes());
        prop_assert_eq!(entry.salt, salt);
        prop_assert_eq!(entry.hash, <[u8; 32]>::from(plain.finalize()));
        let mut other = salt;
        other[flip] ^= 0x80;
        prop_assert_ne!(recovery_entry(&code, other).hash, entry.hash);
        prop_assert_ne!(legacy_hash(&code), entry.hash);
    }
}

crate::tests::database_proptest! {
    #![cases(12)]

    /// Whatever the salts of a set are (even equal ones), each code works once and only its own
    /// row is used up.
    #[test]
    fn every_code_of_a_set_works_once_whatever_the_salts(
        salts in proptest::collection::vec(any::<[u8; SALT_BYTES]>(), COUNT),
        pick in 0..COUNT,
    ) {
        let (_dir, db) = db();
        let alice = person(&db, "alice");
        let codes = recovery_set(1);
        let entries: Vec<RecoveryEntry> = codes
            .iter()
            .zip(&salts)
            .map(|(code, salt)| recovery_entry(code, *salt))
            .collect();
        prop_assert_eq!(
            db.begin_totp(alice.id, &secret(), None, NOW).unwrap(),
            Enrolment::Started
        );
        prop_assert_eq!(
            db.confirm_totp(alice.id, &code(&secret(), NOW), &entries, None, None, NOW).unwrap(),
            Confirmation::Confirmed { ended_sessions: 0 }
        );
        let now = NOW + 100 * STEP_MS;
        prop_assert_eq!(
            attempt(&db, &alice, 20, &recovery(&codes[pick]), now),
            ChallengeOutcome::Accepted {
                user_id: alice.id,
                used: Used::RecoveryCode { remaining: COUNT - 1 }
            }
        );
        let outcome = attempt(&db, &alice, 21, &recovery(&codes[pick]), now);
        prop_assert!(matches!(outcome, ChallengeOutcome::Rejected { .. }), "{:?}", outcome);
        prop_assert_eq!(
            count(&db, "SELECT COUNT(*) FROM recovery_codes WHERE used_at IS NOT NULL"),
            1
        );
    }
}

// ---- the rolling cap on wrong codes (ADR 0020 addendum, #289) ----

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

/// How many wrong codes the windows of all credentials hold.
fn window_rows(db: &Database) -> i64 {
    count(db, "SELECT COUNT(*) FROM second_factor_failures")
}

fn window_of(db: &Database, user: &User, now: i64) -> Window {
    db.wrong_codes_in_window(user.id, now).unwrap()
}

fn window(count: usize, wait_ms: Option<i64>) -> Window {
    Window { count, wait_ms }
}

/// The answer to a code that was not checked because the cap is reached.
fn capped(user: &User, wait_ms: i64) -> ChallengeOutcome {
    blocked(user, Blocked::Capped { wait_ms })
}

/// The wrong codes `which` of a series that starts at `start`, two hours apart (so no wait of the
/// count in a row gets in the way, and ten of them fit into 18 hours), each in a challenge of its
/// own. Every one must be checked and counted.
fn wrong_codes(db: &Database, user: &User, start: i64, which: std::ops::Range<i64>) {
    for n in which {
        let at = start + n * 2 * HOUR;
        let token = 10 + u8::try_from(n).unwrap();
        let outcome = attempt(db, user, token, &wrong_at(at), at);
        assert!(
            matches!(outcome, ChallengeOutcome::Rejected { .. }),
            "{n}: {outcome:?}"
        );
    }
}

/// Window rows written straight to the table, for a credential of `user`.
fn insert_window_rows(db: &Database, user: &User, times: &[i64]) {
    let conn = db.lock().unwrap();
    for at in times {
        let _rows = conn
            .execute(
                "INSERT INTO second_factor_failures (credential_id, at)
                 SELECT id, ?2 FROM credentials WHERE user_id = ?1 AND kind = 'totp'",
                params![user.id, at],
            )
            .unwrap();
    }
}

#[test]
fn the_tenth_wrong_code_in_a_day_caps_the_authenticator_app_to_the_millisecond() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let start = NOW + 100 * STEP_MS;
    // Nine wrong codes are checked and written to the window.
    wrong_codes(&db, &alice, start, 0..9);
    let ninth = start + 8 * 2 * HOUR;
    assert_eq!(window_of(&db, &alice, ninth), window(9, None));
    assert_eq!(window_rows(&db), 9);
    // The tenth is checked like the others, and is the last one that is.
    wrong_codes(&db, &alice, start, 9..10);
    let tenth = start + 9 * 2 * HOUR;
    let wait = start + DAY - tenth;
    assert_eq!(wait, 6 * HOUR);
    assert_eq!(window_of(&db, &alice, tenth), window(10, Some(wait)));
    assert_eq!(window_rows(&db), 10);
    // Capped: a right code is not checked, nothing is counted, no row is written, the challenge
    // stays; the answer counts down to the millisecond.
    assert_eq!(
        attempt(&db, &alice, 50, &totp(code(&secret(), tenth)), tenth),
        capped(&alice, wait)
    );
    assert_eq!(
        attempt(&db, &alice, 51, &wrong_at(tenth + 1), tenth + 1),
        capped(&alice, wait - 1)
    );
    assert_eq!(standing_of(&db, &alice), (10, Some(tenth)));
    assert_eq!(window_rows(&db), 10);
    assert_eq!(actions(&db, LOGIN_SECOND_FACTOR_FAILED), 10);
    // One millisecond before the first wrong code is a day old: still capped.
    let edge = start + DAY;
    assert_eq!(
        attempt(&db, &alice, 52, &totp(code(&secret(), edge - 1)), edge - 1),
        capped(&alice, 1)
    );
    // At the millisecond it is a day old it is forgotten: the right code is checked and accepted.
    assert_eq!(
        attempt(&db, &alice, 53, &totp(code(&secret(), edge)), edge),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::Totp
        }
    );
    assert_eq!(window_of(&db, &alice, edge), window(9, None));
    assert_eq!(standing_of(&db, &alice), (0, None));
}

#[test]
fn a_right_second_factor_and_a_restart_do_not_clear_the_window() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let start = NOW + 100 * STEP_MS;
    // Six wrong codes an hour apart, then the owner's right code: the count in a row starts
    // again, the window does not.
    for n in 0..6 {
        let at = start + n * HOUR;
        assert_eq!(
            attempt(
                &db,
                &alice,
                10 + u8::try_from(n).unwrap(),
                &wrong_at(at),
                at
            ),
            rejected(alice.id, u32::try_from(n).unwrap() + 1)
        );
    }
    let owner = start + 6 * HOUR;
    assert_eq!(
        attempt(&db, &alice, 20, &totp(code(&secret(), owner)), owner),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::Totp
        }
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
    assert_eq!(window_of(&db, &alice, owner), window(6, None));
    // Four more wrong codes: the tenth of the day although only four in a row.
    for n in 1..=4 {
        let at = owner + n * HOUR;
        assert_eq!(
            attempt(
                &db,
                &alice,
                30 + u8::try_from(n).unwrap(),
                &wrong_at(at),
                at
            ),
            rejected(alice.id, u32::try_from(n).unwrap())
        );
    }
    let tenth = owner + 4 * HOUR;
    assert_eq!(standing_of(&db, &alice), (4, Some(tenth)));
    let wait = start + DAY - tenth;
    assert_eq!(window_of(&db, &alice, tenth), window(10, Some(wait)));
    assert_eq!(
        attempt(&db, &alice, 40, &totp(code(&secret(), tenth)), tenth),
        capped(&alice, wait)
    );
    // A recovery code is the way out: it works, resets the count in a row, and the app stays
    // capped.
    assert_eq!(
        attempt(&db, &alice, 41, &recovery(&codes[3]), tenth),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: 9 }
        }
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
    let later = tenth + STEP_MS;
    assert_eq!(
        attempt(&db, &alice, 42, &totp(code(&secret(), later)), later),
        capped(&alice, wait - STEP_MS)
    );
    // A restart is a new connection to the same file: nothing is forgotten.
    let path = db.lock().unwrap().path().map(std::path::PathBuf::from);
    drop(db);
    let reopened = Database::open(&path.unwrap()).unwrap();
    assert_eq!(
        window_of(&reopened, &alice, later),
        window(10, Some(wait - STEP_MS))
    );
    assert_eq!(
        attempt(&reopened, &alice, 43, &totp(code(&secret(), later)), later),
        capped(&alice, wait - STEP_MS)
    );
    // And a day after the first wrong code the app is open again.
    let open = start + DAY;
    assert!(matches!(
        attempt(&reopened, &alice, 44, &totp(code(&secret(), open)), open),
        ChallengeOutcome::Accepted { .. }
    ));
}

#[test]
fn wrong_recovery_codes_are_never_held_back_and_do_not_fill_the_window() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let start = NOW + 100 * STEP_MS;
    // A wrong recovery code is counted in a row, and writes no row to the window.
    assert_eq!(
        attempt(&db, &alice, 9, &stranger(), start - HOUR),
        rejected(alice.id, 1)
    );
    assert_eq!(window_rows(&db), 0);
    assert_eq!(window_of(&db, &alice, start), window(0, None));
    // At the cap, wrong recovery codes are still checked (and counted in a row up to the lock),
    // and the window keeps its ten rows and its wait.
    wrong_codes(&db, &alice, start, 0..10);
    let tenth = start + 9 * 2 * HOUR;
    for n in 0..15 {
        let outcome = attempt(&db, &alice, 100 + n, &stranger(), tenth + i64::from(n));
        assert!(
            matches!(outcome, ChallengeOutcome::Rejected { .. }),
            "{n}: {outcome:?}"
        );
    }
    assert_eq!(window_rows(&db), 10);
    let now = tenth + 15;
    assert_eq!(
        window_of(&db, &alice, now),
        window(10, Some(start + DAY - now))
    );
    // A right recovery code is accepted at the cap.
    assert!(matches!(
        attempt(&db, &alice, 120, &recovery(&codes[0]), now),
        ChallengeOutcome::Accepted { .. }
    ));
}

#[test]
fn the_window_belongs_to_the_credential() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    enrolled(&db, &bob, &recovery_set(50));
    let start = NOW + 100 * STEP_MS;
    wrong_codes(&db, &alice, start, 0..10);
    let tenth = start + 9 * 2 * HOUR;
    // Bob has not been guessed at: his window is empty and his code is checked.
    assert_eq!(window_of(&db, &bob, tenth), window(0, None));
    assert!(matches!(
        attempt(&db, &bob, 60, &totp(code(&secret(), tenth)), tenth),
        ChallengeOutcome::Accepted { .. }
    ));
    // Switching the second factor off removes the window with the credential, and a new
    // credential starts with an empty one.
    assert_eq!(window_rows(&db), 10);
    assert_eq!(
        db.disable_totp(alice.id, &|_| true, None, None, tenth)
            .unwrap(),
        Disabling::Disabled
    );
    assert_eq!(window_rows(&db), 0);
    assert_eq!(window_of(&db, &alice, tenth), window(0, None));
    enrolled(&db, &alice, &recovery_set(1));
    assert_eq!(window_of(&db, &alice, tenth), window(0, None));
    // The operator's reset removes it too.
    wrong_codes(&db, &alice, start + DAY, 0..10);
    assert_eq!(window_rows(&db), 10);
    assert!(db.reset_second_factor(alice.id, tenth + DAY).unwrap());
    assert_eq!(window_rows(&db), 0);
    // Nothing to show without an active authenticator: none, a pending one, or no such account.
    assert_eq!(window_of(&db, &alice, tenth), Window::default());
    assert_eq!(
        db.begin_totp(alice.id, &secret(), None, tenth).unwrap(),
        Enrolment::Started
    );
    assert_eq!(window_of(&db, &alice, tenth), Window::default());
    assert_eq!(
        db.wrong_codes_in_window(9999, tenth).unwrap(),
        Window::default()
    );
}

#[test]
fn the_login_and_the_step_up_share_one_window() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let id = session(&db, &alice, 1);
    let start = NOW + 100 * STEP_MS;
    // Five wrong codes at a step-up and five at a login are ten in the window.
    for n in 0..5 {
        let at = start + n * 2 * HOUR;
        assert_eq!(
            db.step_up(id, alice.id, None, Some(&wrong_at(at)), None, at)
                .unwrap(),
            StepUpOutcome::Rejected(failure(u32::try_from(n).unwrap() + 1))
        );
    }
    for n in 5..10 {
        let at = start + n * 2 * HOUR;
        assert_eq!(
            attempt(
                &db,
                &alice,
                10 + u8::try_from(n).unwrap(),
                &wrong_at(at),
                at
            ),
            rejected(alice.id, u32::try_from(n).unwrap() + 1)
        );
    }
    let tenth = start + 9 * 2 * HOUR;
    let wait = start + DAY - tenth;
    // Capped at a step-up too: the right code is not checked and the session is not marked.
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            None,
            Some(&totp(code(&secret(), tenth))),
            None,
            tenth
        )
        .unwrap(),
        StepUpOutcome::Blocked(Blocked::Capped { wait_ms: wait })
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sessions WHERE stepped_up_at IS NOT NULL"
        ),
        0
    );
    assert_eq!(window_rows(&db), 10);
    // A recovery code steps up.
    assert_eq!(
        db.step_up(id, alice.id, None, Some(&recovery(&codes[0])), None, tenth)
            .unwrap(),
        StepUpOutcome::Granted {
            used: Some(Used::RecoveryCode { remaining: 9 })
        }
    );
}

#[test]
fn the_lock_wins_and_then_whichever_of_cap_and_pause_ends_later() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let start = NOW + 100 * STEP_MS;
    // Twelve rows in the window (more than the cap, as after a clock that went back): the wait
    // is the one of the tenth newest, which is nine seconds before the newest.
    let times: Vec<i64> = (0..12).map(|n| start - n * 1000).collect();
    insert_window_rows(&db, &alice, &times);
    assert_eq!(window_of(&db, &alice, start), window(10, Some(DAY - 9000)));
    // Eight wrong ones in a row pause the app for four minutes; the cap ends later and answers.
    let set_count = |failures: u32| {
        let _rows = db
            .lock()
            .unwrap()
            .execute(
                "UPDATE credentials SET failed_attempts = ?1, last_failed_at = ?2 WHERE kind = 'totp'",
                params![failures, start],
            )
            .unwrap();
    };
    set_count(8);
    assert_eq!(
        attempt(&db, &alice, 10, &totp(code(&secret(), start)), start),
        capped(&alice, DAY - 9000)
    );
    // The tenth newest is nearly a day old: the cap ends before the pause, whose wait is the
    // answer (#291); in the same millisecond, and a moment later, it is the cap.
    let pause = 4 * 60_000;
    for (token, cap, answer) in [
        (13, 1, Blocked::Paused { wait_ms: pause }),
        (14, pause - 1, Blocked::Paused { wait_ms: pause }),
        (15, pause, Blocked::Capped { wait_ms: pause }),
        (16, pause + 1, Blocked::Capped { wait_ms: pause + 1 }),
    ] {
        clear_window(&db);
        insert_window_rows(&db, &alice, &[start + cap - DAY; 10]);
        assert_eq!(
            attempt(&db, &alice, token, &totp(code(&secret(), start)), start),
            blocked(&alice, answer),
            "{cap}"
        );
    }
    // Twenty in a row lock it, and the lock answers before the cap does.
    set_count(20);
    assert_eq!(
        attempt(&db, &alice, 11, &totp(code(&secret(), start)), start),
        blocked(&alice, Blocked::Locked)
    );
    // Without the cap the same eight in a row are the pause.
    clear_window(&db);
    set_count(8);
    assert_eq!(
        attempt(&db, &alice, 12, &totp(code(&secret(), start)), start),
        blocked(
            &alice,
            Blocked::Paused {
                wait_ms: 4 * 60_000
            }
        )
    );
}

fn clear_window(db: &Database) {
    let _rows = db
        .lock()
        .unwrap()
        .execute("DELETE FROM second_factor_failures", [])
        .unwrap();
}

/// #331: a pause booked while the clock ran a year ahead runs down from the first attempt after
/// the correction, at a login and at a step-up, instead of starting again with every attempt.
#[test]
fn a_pause_from_the_future_runs_down_from_the_next_attempt() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let session = session(&db, &alice, 2);
    let start = NOW + 100 * STEP_MS;
    let ahead = || {
        let _rows = db
            .lock()
            .unwrap()
            .execute(
                "UPDATE credentials SET failed_attempts = 6, last_failed_at = ?1 WHERE kind = 'totp'",
                [start + 365 * DAY],
            )
            .unwrap();
    };
    let paused = |wait_ms: i64| Blocked::Paused { wait_ms };
    ahead();
    let right = totp(code(&secret(), start));
    assert_eq!(
        attempt(&db, &alice, 10, &right, start),
        blocked(&alice, paused(60_000))
    );
    assert_eq!(standing_of(&db, &alice), (6, Some(start)));
    assert_eq!(
        attempt(&db, &alice, 11, &right, start + 59_999),
        blocked(&alice, paused(1))
    );
    ahead();
    let step_up = |at: i64| {
        db.step_up(
            session,
            alice.id,
            None,
            Some(&totp(code(&secret(), at))),
            None,
            at,
        )
        .unwrap()
    };
    assert_eq!(step_up(start), StepUpOutcome::Blocked(paused(60_000)));
    assert_eq!(standing_of(&db, &alice), (6, Some(start)));
    assert!(matches!(
        step_up(start + 60_000),
        StepUpOutcome::Granted { .. }
    ));
}

/// #342: ten wrong codes booked while the clock ran a year ahead hold the app back for a day from
/// the first attempt after the correction, and not for a year; another account's rows keep their
/// times.
#[test]
fn a_cap_from_the_future_runs_down_from_the_next_attempt() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    enrolled(&db, &alice, &recovery_set(1));
    enrolled(&db, &bob, &recovery_set(2));
    let start = NOW + 100 * STEP_MS;
    let ahead = start + 365 * DAY;
    insert_window_rows(&db, &alice, &[ahead; 10]);
    insert_window_rows(&db, &bob, &[ahead; 10]);
    // Reading the state changes nothing, and never names a longer wait than the rule.
    assert_eq!(window_of(&db, &alice, start), window(10, Some(DAY)));
    assert_eq!(window_of(&db, &alice, start + 5), window(10, Some(DAY)));
    let right = |at: i64| totp(code(&secret(), at));
    assert_eq!(
        attempt(&db, &alice, 10, &right(start), start),
        capped(&alice, DAY)
    );
    assert_eq!(
        attempt(&db, &alice, 11, &right(start + DAY - 1), start + DAY - 1),
        capped(&alice, 1)
    );
    assert!(matches!(
        attempt(&db, &alice, 12, &right(start + DAY), start + DAY),
        ChallengeOutcome::Accepted { .. }
    ));
    assert_eq!(window_of(&db, &bob, start + DAY), window(10, Some(DAY)));
}

#[test]
fn the_window_holds_at_most_ten_rows_and_forgets_a_row_that_is_a_day_old() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    enrolled(&db, &alice, &recovery_set(1));
    let start = NOW + 100 * STEP_MS;
    // Wrong codes 25 hours apart: every write first deletes the row that is more than a day
    // old, so there is one row at a time.
    for n in 0..15 {
        let at = start + n * (DAY + HOUR);
        let outcome = attempt(
            &db,
            &alice,
            10 + u8::try_from(n).unwrap(),
            &wrong_at(at),
            at,
        );
        assert!(
            matches!(outcome, ChallengeOutcome::Rejected { .. }),
            "{n}: {outcome:?}"
        );
        assert_eq!(window_rows(&db), 1, "{n}");
        assert_eq!(window_of(&db, &alice, at), window(1, None));
    }
    // A write deletes the rows a day old to the millisecond: one that is a day old is gone, one
    // that is a millisecond younger stays.
    let last = start + 14 * (DAY + HOUR);
    let _rows = db
        .lock()
        .unwrap()
        .execute("DELETE FROM second_factor_failures", [])
        .unwrap();
    let write = last + DAY + 5 * HOUR;
    insert_window_rows(&db, &alice, &[write - DAY, write - DAY + 1]);
    assert_eq!(
        attempt(&db, &alice, 40, &wrong_at(write), write),
        rejected(alice.id, 16)
    );
    let aged: i64 = db
        .lock()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM second_factor_failures WHERE at = ?1",
            [write - DAY],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(aged, 0);
    assert_eq!(window_rows(&db), 2);
    // The periodic purge does the same for credentials nobody guesses at any more: a row a day
    // old goes, a younger one stays.
    let _rows = db
        .lock()
        .unwrap()
        .execute("DELETE FROM second_factor_challenges", [])
        .unwrap();
    assert_eq!(db.purge_expired_tokens(write + DAY - 1).unwrap(), 1);
    assert_eq!(window_rows(&db), 1);
    assert_eq!(db.purge_expired_tokens(write + DAY).unwrap(), 1);
    assert_eq!(window_rows(&db), 0);
}

#[test]
fn a_recovery_code_whose_row_cannot_be_used_up_is_not_accepted() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let now = NOW + 100 * STEP_MS;
    // A trigger that skips the update stands in for a row that somebody else used up between
    // the look-up and the update: the statement changes no row.
    db.lock()
        .unwrap()
        .execute_batch(
            "CREATE TEMP TRIGGER keep_unused BEFORE UPDATE ON recovery_codes
             BEGIN SELECT RAISE(IGNORE); END;",
        )
        .unwrap();
    assert_eq!(
        attempt(&db, &alice, 10, &recovery(&codes[0]), now),
        rejected(alice.id, 1)
    );
    assert_eq!(actions(&db, "recovery_code.used"), 0);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM recovery_codes WHERE used_at IS NULL"
        ),
        10
    );
    // Without the trigger the same code is accepted once.
    db.lock()
        .unwrap()
        .execute_batch("DROP TRIGGER keep_unused")
        .unwrap();
    assert_eq!(
        attempt(&db, &alice, 11, &recovery(&codes[0]), now),
        ChallengeOutcome::Accepted {
            user_id: alice.id,
            used: Used::RecoveryCode { remaining: 9 }
        }
    );
    assert_eq!(actions(&db, "recovery_code.used"), 1);
}

/// What an owner or an attacker does to the authenticator app, for the property test.
#[derive(Debug, Clone, Copy)]
enum Move {
    Right,
    Wrong,
    WrongRecovery,
    RightRecovery,
}

fn a_move() -> impl Strategy<Value = (Move, i64)> {
    (
        prop_oneof![
            4 => Just(Move::Wrong),
            2 => Just(Move::Right),
            2 => Just(Move::WrongRecovery),
            1 => Just(Move::RightRecovery),
        ],
        // From a second to about 14 hours later than the move before.
        1_000_i64..50_000_000,
    )
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// Whatever the owner and the attacker do and whenever, no 24 hours hold more than
    /// `CAP_WRONG_CODES` checked wrong codes of the app; the stored window is exactly the wrong
    /// codes that were checked; a capped app answers `Capped` (or `Locked`, which comes first, or
    /// `Paused` when that ends later) and an app below the cap never does; a right second factor
    /// clears nothing of it.
    #[test]
    fn no_day_holds_more_than_the_cap_whatever_is_done_in_between(
        plan in proptest::collection::vec(a_move(), 0..40),
    ) {
        let (_dir, db) = db();
        let alice = person(&db, "alice");
        let codes = recovery_set(1);
        enrolled(&db, &alice, &codes);
        let mut unused = codes.iter();
        let mut now = NOW + 100 * STEP_MS;
        let mut checked_wrong: Vec<i64> = Vec::new();
        for (index, (step, advance)) in plan.into_iter().enumerate() {
            now += advance;
            let token = 10 + u8::try_from(index).unwrap();
            let before = in_window(&checked_wrong, now);
            let factor = match step {
                Move::Right => Some(totp(code(&secret(), now))),
                Move::Wrong => Some(wrong_at(now)),
                Move::WrongRecovery => Some(stranger()),
                Move::RightRecovery => unused.next().map(recovery),
            };
            let Some(factor) = factor else { continue };
            let outcome = attempt(&db, &alice, token, &factor, now);
            if matches!(factor, SecondFactor::Totp(_)) {
                match outcome {
                    ChallengeOutcome::Rejected { .. } => {
                        prop_assert!(before.wait_ms.is_none(), "{outcome:?}");
                        checked_wrong.push(now);
                    }
                    ChallengeOutcome::Blocked { blocked: Blocked::Capped { wait_ms }, .. } => {
                        prop_assert_eq!(Some(wait_ms), before.wait_ms);
                    }
                    ChallengeOutcome::Blocked { blocked: Blocked::Locked, .. } => {}
                    ChallengeOutcome::Blocked { blocked: Blocked::Paused { wait_ms }, .. } => {
                        prop_assert!(before.wait_ms.is_none_or(|cap| cap < wait_ms), "{outcome:?}");
                    }
                    _ => {
                        // Accepted: not capped.
                        prop_assert!(before.wait_ms.is_none(), "{outcome:?}");
                    }
                }
            } else {
                // A recovery code is always checked, and never writes to the window.
                prop_assert!(!matches!(outcome, ChallengeOutcome::Blocked { .. }), "{outcome:?}");
            }
            // The stored window is the checked wrong codes of the last day, never more rows
            // than the cap.
            prop_assert_eq!(window_of(&db, &alice, now), in_window(&checked_wrong, now));
            prop_assert!(window_rows(&db) <= i64::try_from(CAP_WRONG_CODES).unwrap());
        }
        for start in &checked_wrong {
            let in_a_day = checked_wrong
                .iter()
                .filter(|at| **at >= *start && **at < *start + CAP_WINDOW_MS)
                .count();
            prop_assert!(in_a_day <= CAP_WRONG_CODES, "{in_a_day} from {start}");
        }
    }
}

/// A database at schema version 6 with an active authenticator whose count in a row is 3.
fn version_six_database() -> (tempfile::TempDir, Database, User) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("window.sqlite3")).unwrap();
    let report = migrate::migrate(&mut db.lock().unwrap(), &MIGRATIONS[..6]).unwrap();
    assert_eq!(report.applied, vec![1, 2, 3, 4, 5, 6]);
    let alice = person(&db, "alice");
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO credentials
                 (user_id, kind, data, created_at, confirmed_at, last_step, last_used_at,
                  failed_attempts, last_failed_at)
             VALUES (?1, 'totp', ?2, ?3, ?3, ?4, ?3, 3, ?3)",
            params![alice.id, secret().to_base32(), NOW, step_at(NOW / 1000)],
        )
        .unwrap();
    (dir, db, alice)
}

#[test]
fn migration_seven_adds_the_window_to_an_existing_database() {
    let (_dir, db, alice) = version_six_database();
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sqlite_schema WHERE name = 'second_factor_failures'"
        ),
        0
    );
    let report = migrate::migrate(&mut db.lock().unwrap(), &MIGRATIONS[..7]).unwrap();
    assert_eq!(report.applied, vec![7]);
    assert_eq!(report.version, 7);
    assert_eq!(
        migrate::migrate(&mut db.lock().unwrap(), &MIGRATIONS[..7])
            .unwrap()
            .applied,
        Vec::<u32>::new()
    );
    let recorded: String = db
        .lock()
        .unwrap()
        .query_row(
            "SELECT checksum FROM schema_migrations WHERE version = 7",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(recorded, checksum(MIGRATIONS[6].sql));
    // The code of today reads tables of later migrations (passkeys).
    let _report = db.migrate().unwrap();
    // The table is empty, the credential and its count in a row are what they were, and the
    // window of the old credential starts empty.
    assert_eq!(window_rows(&db), 0);
    assert_eq!(standing_of(&db, &alice), (3, Some(NOW)));
    assert_eq!(window_of(&db, &alice, NOW), window(0, None));
    // The old credential works with the window: a wrong code is the fourth in a row and the first
    // in the window; a cascade removes it with the credential.
    let at = NOW + 100 * STEP_MS;
    assert_eq!(
        attempt(&db, &alice, 10, &wrong_at(at), at),
        rejected(alice.id, 4)
    );
    assert_eq!(window_of(&db, &alice, at), window(1, None));
    assert_eq!(window_rows(&db), 1);
    assert!(db.reset_second_factor(alice.id, at).unwrap());
    assert_eq!(window_rows(&db), 0);
}

#[test]
fn the_window_table_refuses_a_row_without_a_credential() {
    let (_dir, db, _alice) = version_six_database();
    let _report = db.migrate().unwrap();
    let refused = db.lock().unwrap().execute(
        "INSERT INTO second_factor_failures (credential_id, at) VALUES (9999, ?1)",
        [NOW],
    );
    assert!(refused.is_err());
    let missing = db.lock().unwrap().execute(
        "INSERT INTO second_factor_failures (credential_id) VALUES (1)",
        [],
    );
    assert!(missing.is_err());
}

// ---- the second step and its session are one transaction (ADR 0020 addendum, #305) ----

/// The session a login of `user` asks for, with the token `token`.
fn wanted(user: &User, token: u8) -> NewSession {
    NewSession {
        user_id: user.id,
        token_hash: hash(token),
        csrf_hash: hash(token.wrapping_add(100)),
        replaces: None,
        max_per_user: None,
    }
}

/// The second step of a login with the open challenge `challenge`; the session gets `token`.
fn second_step(
    db: &Database,
    user: &User,
    challenge: u8,
    factor: &SecondFactor,
    token: u8,
    now: i64,
) -> Result<SecondStep, DbError> {
    db.complete_second_step(&hash(challenge), factor, &wanted(user, token), &T, now)
}

/// Makes every statement of the kind `event` (for example `INSERT ON sessions`) fail from now on.
fn break_statement(db: &Database, event: &str) {
    db.lock()
        .unwrap()
        .execute_batch(&format!(
            "CREATE TEMP TRIGGER injected BEFORE {event}
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END;"
        ))
        .unwrap();
}

fn repair(db: &Database) {
    db.lock()
        .unwrap()
        .execute_batch("DROP TRIGGER injected")
        .unwrap();
}

/// Everything a second factor changes: the state of the account, the last accepted step, the
/// open challenges and their wrong codes, the window, the sessions and the audit log.
type Snapshot = (SecondFactorStatus, Option<i64>, [i64; 4], usize);

fn snapshot(db: &Database, user: &User) -> Snapshot {
    (
        db.second_factor_status(user.id, NOW).unwrap(),
        last_step_of(db, user),
        [
            challenges_of(db, user),
            count(
                db,
                "SELECT coalesce(sum(failures), 0) FROM second_factor_challenges",
            ),
            window_rows(db),
            count(db, "SELECT COUNT(*) FROM sessions"),
        ],
        db.audit_log().unwrap().len(),
    )
}

#[test]
fn a_right_second_factor_starts_the_session_and_says_what_was_used() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let now = NOW + 10 * STEP_MS;
    let _ = db.create_challenge(alice.id, &hash(10), now).unwrap();
    let _ = db.create_challenge(alice.id, &hash(11), now).unwrap();
    let by_code = second_step(&db, &alice, 10, &totp(code(&secret(), now)), 1, now).unwrap();
    let SecondStep::LoggedIn { session, used } = by_code else {
        panic!("the right code was refused");
    };
    assert_eq!(used, Used::Totp);
    assert_eq!(used.recovery_codes_remaining(), None);
    assert_eq!(session.user, alice);
    assert_eq!(session.created_at, now);
    assert_eq!(active_session(&db, 1, now), session);
    // The challenge is used up: a right recovery code starts nothing with it.
    assert_eq!(
        second_step(&db, &alice, 10, &recovery(&codes[0]), 2, now).unwrap(),
        SecondStep::Unknown
    );
    let by_recovery = second_step(&db, &alice, 11, &recovery(&codes[0]), 2, now).unwrap();
    let SecondStep::LoggedIn { used, .. } = by_recovery else {
        panic!("the recovery code was refused");
    };
    assert_eq!(used, Used::RecoveryCode { remaining: 9 });
    assert_eq!(used.recovery_codes_remaining(), Some(9));
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(challenges_of(&db, &alice), 0);
}

#[test]
fn a_refused_second_step_starts_no_session() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let bob = person(&db, "bob");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    enrolled(&db, &bob, &recovery_set(50));
    let now = NOW + 10 * STEP_MS;
    let _ = db.create_challenge(alice.id, &hash(10), now).unwrap();
    assert_eq!(
        second_step(&db, &alice, 10, &stranger(), 1, now).unwrap(),
        SecondStep::Rejected(failure(1))
    );
    // The challenge of one account never starts a session of another, and nothing is used up.
    let before = snapshot(&db, &alice);
    assert_eq!(
        second_step(&db, &bob, 10, &recovery(&codes[0]), 1, now).unwrap(),
        SecondStep::Unknown
    );
    assert_eq!(snapshot(&db, &alice), before);
    // Paused after the sixth wrong one: not checked.
    for n in 2..=5 {
        assert_eq!(
            attempt(&db, &alice, 20 + u8::try_from(n).unwrap(), &stranger(), now),
            rejected(alice.id, n)
        );
    }
    assert_eq!(
        attempt(&db, &alice, 30, &stranger(), now),
        rejected(alice.id, 6)
    );
    let _ = db.create_challenge(alice.id, &hash(31), now).unwrap();
    assert_eq!(
        second_step(&db, &alice, 31, &totp(code(&secret(), now)), 1, now).unwrap(),
        SecondStep::Blocked(Blocked::Paused { wait_ms: 60_000 })
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM sessions"), 0);
}

/// #305: when the session cannot be stored, the right code (of either kind) and the challenge
/// stay as they were, nothing is counted, and the same request works afterwards.
#[test]
fn a_session_that_cannot_be_stored_uses_nothing_up_and_counts_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let now = NOW + 10 * STEP_MS;
    let _ = db.create_challenge(alice.id, &hash(10), now).unwrap();
    let _ = db.create_challenge(alice.id, &hash(11), now).unwrap();
    // A wrong code before, so that a reset of the count would show.
    assert_eq!(
        second_step(&db, &alice, 10, &wrong_at(now), 1, now).unwrap(),
        SecondStep::Rejected(failure(1))
    );
    let before = snapshot(&db, &alice);
    let factors = [(10, totp(code(&secret(), now))), (11, recovery(&codes[3]))];
    // The session row, and the audit row that is written after it.
    for event in [
        "INSERT ON sessions",
        "INSERT ON audit_log WHEN NEW.action = 'session.created'",
    ] {
        break_statement(&db, event);
        for (challenge, factor) in &factors {
            assert!(
                matches!(
                    second_step(&db, &alice, *challenge, factor, 1, now),
                    Err(DbError::Sqlite(_))
                ),
                "{event}"
            );
            assert_eq!(snapshot(&db, &alice), before, "{event}");
        }
        repair(&db);
    }
    for (token, (challenge, factor)) in (1..).zip(&factors) {
        assert!(matches!(
            second_step(&db, &alice, *challenge, factor, token, now).unwrap(),
            SecondStep::LoggedIn { .. }
        ));
    }
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
}

/// #305: the same for a step-up whose mark, rotation or audit row cannot be stored.
#[test]
fn a_step_up_that_cannot_be_stored_uses_nothing_up_and_rotates_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    enrolled(&db, &alice, &codes);
    let id = session(&db, &alice, 1);
    let now = NOW + 10 * STEP_MS;
    let before = snapshot(&db, &alice);
    let factors = [totp(code(&secret(), now)), recovery(&codes[3])];
    for event in [
        "UPDATE OF stepped_up_at ON sessions",
        "UPDATE OF token_hash ON sessions",
        "INSERT ON audit_log WHEN NEW.action = 'step_up.granted'",
    ] {
        break_statement(&db, event);
        for factor in &factors {
            assert!(
                matches!(
                    db.step_up(id, alice.id, None, Some(factor), Some(&rotation(7)), now),
                    Err(DbError::Sqlite(_))
                ),
                "{event}"
            );
            assert_eq!(snapshot(&db, &alice), before, "{event}");
            assert_eq!(active_session(&db, 1, NOW).stepped_up_at, None, "{event}");
        }
        repair(&db);
    }
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            None,
            Some(&factors[0]),
            Some(&rotation(7)),
            now
        )
        .unwrap(),
        StepUpOutcome::Granted {
            used: Some(Used::Totp)
        }
    );
    assert_eq!(active_session(&db, 7, now).stepped_up_at, Some(now));
}

/// #307: a login whose password was changed or reset after its password step starts no session.
/// The change ends the challenge in its own transaction, so the second step, which is one
/// transaction too, finds either the old password with its challenge or neither.
#[test]
fn the_second_step_starts_a_session_only_for_the_unchanged_password() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    let _ended = db.set_password(alice.id, "first", None, NOW).unwrap();
    enrolled(&db, &alice, &codes);
    let now = NOW + 10 * STEP_MS;
    let link = hash(60);
    for (token, change) in [(10, "change"), (11, "reset")] {
        let _ = db.create_challenge(alice.id, &hash(token), now).unwrap();
        if change == "change" {
            let _ended = db.set_password(alice.id, "second", None, now).unwrap();
        } else {
            let login = Login::parse("alice").unwrap();
            let _ = db
                .issue_password_reset(&login, &link, None, now + 1000, now)
                .unwrap();
            assert!(
                db.redeem_password_reset(&link, "third", false, now)
                    .unwrap()
                    .is_some()
            );
        }
        assert_eq!(
            second_step(&db, &alice, token, &recovery(&codes[0]), 1, now).unwrap(),
            SecondStep::Unknown,
            "{change}"
        );
    }
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    // The recovery code was not used up, and it finishes a login with the new password.
    let _ = db.create_challenge(alice.id, &hash(12), now).unwrap();
    assert!(matches!(
        second_step(&db, &alice, 12, &recovery(&codes[0]), 1, now).unwrap(),
        SecondStep::LoggedIn { .. }
    ));
}

/// #327: a step-up counts only for the password it was checked against. After a change in
/// between nothing is marked, rotated or counted, and the code is not used up.
#[test]
fn a_step_up_with_a_password_that_was_changed_meanwhile_does_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let codes = recovery_set(1);
    let _ended = db.set_password(alice.id, "first", None, NOW).unwrap();
    enrolled(&db, &alice, &codes);
    let id = session(&db, &alice, 1);
    let now = NOW + 10 * STEP_MS;
    assert_eq!(
        db.change_password(alice.id, "first", "second", Some(id), now)
            .unwrap(),
        crate::PasswordChange::Changed { ended_sessions: 0 }
    );
    let before = security(&db);
    let factor = totp(code(&secret(), now));
    let rotation = Rotation {
        token_hash: hash(50),
        csrf_hash: hash(51),
    };
    // The old password, and "the account has none"; with a code, without one, with a wrong one.
    let wrong = totp(code_near(&secret(), now, 4));
    for verified in [Some("first"), None] {
        for given in [Some(&factor), None, Some(&wrong)] {
            assert_eq!(
                db.step_up(id, alice.id, verified, given, Some(&rotation), now)
                    .unwrap(),
                StepUpOutcome::PasswordChanged
            );
        }
    }
    assert_eq!(security(&db), before);
    let SessionLookup::Active(found) = db.find_session(&hash(1), &T, now).unwrap() else {
        panic!("the session is gone or was rotated");
    };
    assert_eq!(found.stepped_up_at, None);
    // The same code still counts with the password as it is now.
    assert_eq!(
        db.step_up(id, alice.id, Some("second"), Some(&factor), None, now)
            .unwrap(),
        StepUpOutcome::Granted {
            used: Some(Used::Totp)
        }
    );
}
