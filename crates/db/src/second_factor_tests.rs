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
use crate::{NewSession, SessionLookup, User, token_hash};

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

fn hashes(codes: &[RecoveryCode]) -> Vec<RecoveryHash> {
    codes.iter().map(recovery_hash).collect()
}

/// An account whose second factor is active, with this recovery set; the TOTP code of the
/// confirmation was the one of `NOW`.
fn enrolled(db: &Database, user: &User, codes: &[RecoveryCode]) {
    assert_eq!(
        db.begin_totp(user.id, &secret(), NOW).unwrap(),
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
fn a_recovery_code_is_stored_as_a_salted_domain_hash() {
    let one = RecoveryCode::from_bytes([1; CODE_BYTES]);
    let two = RecoveryCode::from_bytes([2; CODE_BYTES]);
    assert_eq!(recovery_hash(&one), recovery_hash(&one.clone()));
    assert_ne!(recovery_hash(&one), recovery_hash(&two));
    let mut plain = Sha256::new();
    plain.update(b"stuffcloud recovery code v1\0");
    plain.update([1_u8; CODE_BYTES]);
    assert_eq!(recovery_hash(&one), <[u8; 32]>::from(plain.finalize()));
    // Not the hash of the bare bytes, which is what a token hash would be.
    assert_ne!(
        recovery_hash(&one)[..],
        Sha256::digest([1_u8; CODE_BYTES])[..]
    );
}

#[test]
fn an_account_starts_without_a_second_factor() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    assert_eq!(
        db.second_factor_status(alice.id).unwrap(),
        SecondFactorStatus {
            totp: TotpState::Off,
            enabled_at: None,
            recovery_codes_remaining: 0,
            recovery_codes_generated_at: None,
            failed_attempts: 0,
            last_failed_at: None,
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
        db.disable_totp(alice.id, None, None, NOW).unwrap(),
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
        Enrolment::Started
    );
    let status = db.second_factor_status(alice.id).unwrap();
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
        db.second_factor_status(alice.id).unwrap().totp,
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
        db.second_factor_status(alice.id).unwrap(),
        SecondFactorStatus {
            totp: TotpState::Active,
            enabled_at: Some(NOW + 5),
            recovery_codes_remaining: COUNT,
            recovery_codes_generated_at: Some(NOW + 5),
            failed_attempts: 0,
            last_failed_at: None,
        }
    );
    assert!(db.has_second_factor(alice.id).unwrap());
    // Active: no second enrolment, and nothing left to confirm.
    assert_eq!(
        db.begin_totp(alice.id, &Secret::from_bytes([9; 20]), NOW)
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.begin_totp(alice.id, &other, NOW).unwrap(),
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
        db.begin_totp(99, &secret(), NOW),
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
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
        db.second_factor_status(alice.id)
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
    let status = db.second_factor_status(alice.id).unwrap();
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
        Enrolment::Started
    );
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO recovery_codes (user_id, code_hash, created_at) VALUES (?1, ?2, 0)",
            params![alice.id, &recovery_hash(&codes[0])[..]],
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
        db.step_up(id, alice.id, None, None, NOW + 1000).unwrap(),
        StepUpOutcome::Granted
    );
    let SessionLookup::Active(found) = db.find_session(&hash(1), &T, NOW + 2000).unwrap() else {
        panic!("the session is gone");
    };
    assert_eq!(found.stepped_up_at, Some(NOW + 1000));
    // A pending credential is not a second factor either.
    assert_eq!(
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.step_up(id, alice.id, None, None, NOW + 5000).unwrap(),
        StepUpOutcome::Granted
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
    let stepped = |db: &Database| match db.find_session(&hash(1), &T, now).unwrap() {
        SessionLookup::Active(found) => found.stepped_up_at,
        other => panic!("{other:?}"),
    };
    // No code, a wrong code: refused, nothing marked.
    assert_eq!(
        db.step_up(id, alice.id, None, None, now).unwrap(),
        StepUpOutcome::SecondFactorRequired
    );
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            Some(&totp(code_near(&secret(), now, 4))),
            None,
            now
        )
        .unwrap(),
        StepUpOutcome::Rejected(failure(1))
    );
    assert_eq!(stepped(&db), None);
    // The right code marks the session at `now`.
    let good = totp(code(&secret(), now));
    assert_eq!(
        db.step_up(id, alice.id, Some(&good), None, now).unwrap(),
        StepUpOutcome::Granted
    );
    assert_eq!(stepped(&db), Some(now));
    // The same code does not step up again; a recovery code does, once.
    assert_eq!(
        db.step_up(id, alice.id, Some(&good), None, now + 1)
            .unwrap(),
        StepUpOutcome::Rejected(failure(1))
    );
    assert_eq!(
        db.step_up(id, alice.id, Some(&recovery(&codes[0])), None, now + 2)
            .unwrap(),
        StepUpOutcome::Granted
    );
    assert_eq!(stepped(&db), Some(now + 2));
    assert_eq!(
        db.step_up(id, alice.id, Some(&recovery(&codes[0])), None, now + 3)
            .unwrap(),
        StepUpOutcome::Rejected(failure(1))
    );
    assert_eq!(stepped(&db), Some(now + 2));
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
        db.step_up(bobs, alice.id, None, None, NOW).unwrap(),
        StepUpOutcome::NoSession
    );
    assert_eq!(
        db.step_up(999, alice.id, None, None, NOW).unwrap(),
        StepUpOutcome::NoSession
    );
    assert_eq!(
        db.step_up(alices, alice.id, None, None, NOW).unwrap(),
        StepUpOutcome::Granted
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
        db.disable_totp(alice.id, Some(current), None, NOW + 9)
            .unwrap(),
        Disabling::Disabled
    );
    assert_eq!(
        db.second_factor_status(alice.id).unwrap(),
        SecondFactorStatus {
            totp: TotpState::Off,
            enabled_at: None,
            recovery_codes_remaining: 0,
            recovery_codes_generated_at: None,
            failed_attempts: 0,
            last_failed_at: None,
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
        db.second_factor_status(bob.id)
            .unwrap()
            .recovery_codes_remaining,
        COUNT
    );
    // Nothing is left to switch off a second time.
    assert_eq!(
        db.disable_totp(alice.id, None, None, NOW).unwrap(),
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.disable_totp(alice.id, Some(first), None, NOW).unwrap(),
        Disabling::Disabled
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(
        db.second_factor_status(alice.id).unwrap().totp,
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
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
        db.begin_totp(bob.id, &secret(), NOW).unwrap(),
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
            Some(&totp(code(&secret(), later))),
            None,
            later,
        )
        .unwrap();
    let _ = db.regenerate_recovery_codes(alice.id, &hashes(&recovery_set(9)), later);
    let _ = db.disable_totp(alice.id, Some(id), None, later).unwrap();
    let everything = format!("{:?}", db.audit_log().unwrap());
    let secret_text = secret().to_base32();
    let leaked: Vec<String> = codes
        .iter()
        .flat_map(|code| [code.to_text(), code.to_text().replace('-', "")])
        .chain([secret_text, "alice".to_owned()])
        .chain(hashes(&codes).iter().map(|hash| crate::migrate::hex(hash)))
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
    let status = db.second_factor_status(user.id).unwrap();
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
        db.second_factor_status(alice.id),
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
            db.step_up(id, alice.id, Some(&wrong_at(start)), None, start)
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
        db.step_up(id, alice.id, Some(&right), None, start).unwrap(),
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
        db.step_up(id, alice.id, Some(&recovery(&codes[0])), None, start + 1)
            .unwrap(),
        StepUpOutcome::Granted
    );
    assert_eq!(standing_of(&db, &alice), (0, None));
    let later = start + 2 * STEP_MS;
    assert_eq!(
        db.step_up(
            id,
            alice.id,
            Some(&totp(code(&secret(), later))),
            None,
            later
        )
        .unwrap(),
        StepUpOutcome::Granted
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
            Some(&totp(code(&secret(), much_later))),
            None,
            much_later
        )
        .unwrap(),
        StepUpOutcome::Blocked(Blocked::Locked)
    );
    assert_eq!(
        db.step_up(id, alice.id, None, None, much_later).unwrap(),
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
        db.step_up(id, alice.id, Some(&wrong_at(start)), None, start)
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
        db.disable_totp(alice.id, None, None, start).unwrap(),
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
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

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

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

fn active_session(db: &Database, token: u8, now: i64) -> crate::Session {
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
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
        db.second_factor_status(alice.id).unwrap().totp,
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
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
        db.disable_totp(alice.id, None, Some(&rotation(8)), NOW + 6)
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
        db.disable_totp(alice.id, Some(kept), Some(&rotation(7)), NOW + 9)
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
        db.begin_totp(alice.id, &secret(), NOW).unwrap(),
        Enrolment::Started
    );
    assert_eq!(
        db.disable_totp(alice.id, Some(kept), Some(&rotation(7)), NOW)
            .unwrap(),
        Disabling::Disabled
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(active_session(&db, 7, NOW).id, kept);
    // Nothing to remove: nothing rotates.
    assert_eq!(
        db.disable_totp(alice.id, Some(kept), Some(&rotation(9)), NOW)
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
        db.disable_totp(alice.id, Some(kept + 100), Some(&rotation(7)), NOW + 9)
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
        db.step_up(id, alice.id, None, Some(&rotation(7)), NOW + 1000)
            .unwrap(),
        StepUpOutcome::Granted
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
        db.step_up(id, alice.id, None, Some(&rotation(7)), start)
            .unwrap(),
        StepUpOutcome::SecondFactorRequired
    );
    assert_eq!(
        db.step_up(
            id,
            alice.id,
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
        db.second_factor_status(alice.id)
            .unwrap()
            .recovery_codes_remaining,
        COUNT
    );
}
