//! Tests of [`crate::second_factor`].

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
        db.confirm_totp(user.id, &code(&secret(), NOW), &hashes(codes), None, NOW)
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
        }
    );
    assert!(!db.has_second_factor(alice.id).unwrap());
    // Nothing to confirm, switch off, regenerate or log in with.
    assert_eq!(
        db.confirm_totp(alice.id, &code(&secret(), NOW), &[], None, NOW)
            .unwrap(),
        Confirmation::NothingPending
    );
    assert!(!db.disable_totp(alice.id, None, NOW).unwrap());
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
        db.confirm_totp(alice.id, &code(&secret(), NOW), &[], None, NOW)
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
        db.confirm_totp(alice.id, &code(&secret(), NOW), &[], None, NOW)
            .unwrap(),
        Confirmation::WrongCode
    );
    assert_eq!(
        db.confirm_totp(alice.id, &code(&other, NOW), &[], None, NOW)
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
        ChallengeOutcome::Rejected { user_id: alice.id }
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
    let rejected = ChallengeOutcome::Rejected { user_id: alice.id };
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
            rejected,
            "{replay}"
        );
    }
    // A code of an earlier step than the accepted one is refused too, though inside the window.
    let earlier = code_near(&secret(), later, -1);
    let _ = db.create_challenge(alice.id, &hash(12), later).unwrap();
    assert_eq!(
        db.complete_challenge(&hash(12), &totp(earlier), later)
            .unwrap(),
        rejected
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
        rejected,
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
        ChallengeOutcome::Rejected { user_id: alice.id }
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
        ChallengeOutcome::Rejected { user_id: alice.id }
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
        ChallengeOutcome::Rejected { user_id: bob.id }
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
        assert_eq!(
            db.complete_challenge(&token, &recovery(code), NOW).unwrap(),
            ChallengeOutcome::Rejected { user_id: alice.id }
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
    let rejected = ChallengeOutcome::Rejected { user_id: alice.id };
    // Four wrong ones, then the right one still works.
    let _ = db.create_challenge(alice.id, &hash(10), now).unwrap();
    for _ in 0..4 {
        assert_eq!(
            db.complete_challenge(&hash(10), &wrong, now).unwrap(),
            rejected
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
    for _ in 0..5 {
        assert_eq!(
            db.complete_challenge(&hash(11), &wrong, later).unwrap(),
            rejected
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
        db.step_up(id, alice.id, None, NOW + 1000).unwrap(),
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
        db.step_up(id, alice.id, None, NOW + 5000).unwrap(),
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
        db.step_up(id, alice.id, None, now).unwrap(),
        StepUpOutcome::SecondFactorRequired
    );
    assert_eq!(
        db.step_up(id, alice.id, Some(&totp(code_near(&secret(), now, 4))), now)
            .unwrap(),
        StepUpOutcome::Rejected
    );
    assert_eq!(stepped(&db), None);
    // The right code marks the session at `now`.
    let good = totp(code(&secret(), now));
    assert_eq!(
        db.step_up(id, alice.id, Some(&good), now).unwrap(),
        StepUpOutcome::Granted
    );
    assert_eq!(stepped(&db), Some(now));
    // The same code does not step up again; a recovery code does, once.
    assert_eq!(
        db.step_up(id, alice.id, Some(&good), now + 1).unwrap(),
        StepUpOutcome::Rejected
    );
    assert_eq!(
        db.step_up(id, alice.id, Some(&recovery(&codes[0])), now + 2)
            .unwrap(),
        StepUpOutcome::Granted
    );
    assert_eq!(stepped(&db), Some(now + 2));
    assert_eq!(
        db.step_up(id, alice.id, Some(&recovery(&codes[0])), now + 3)
            .unwrap(),
        StepUpOutcome::Rejected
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
        db.step_up(bobs, alice.id, None, NOW).unwrap(),
        StepUpOutcome::NoSession
    );
    assert_eq!(
        db.step_up(999, alice.id, None, NOW).unwrap(),
        StepUpOutcome::NoSession
    );
    assert_eq!(
        db.step_up(alices, alice.id, None, NOW).unwrap(),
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
    assert!(db.disable_totp(alice.id, Some(current), NOW + 9).unwrap());
    assert_eq!(
        db.second_factor_status(alice.id).unwrap(),
        SecondFactorStatus {
            totp: TotpState::Off,
            enabled_at: None,
            recovery_codes_remaining: 0,
            recovery_codes_generated_at: None,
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
    assert!(!db.disable_totp(alice.id, None, NOW).unwrap());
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
    assert!(db.disable_totp(alice.id, Some(first), NOW).unwrap());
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
        db.confirm_totp(bob.id, &code(&secret(), NOW), &[], None, NOW),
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
        .step_up(id, alice.id, Some(&totp(code(&secret(), later))), later)
        .unwrap();
    let _ = db.regenerate_recovery_codes(alice.id, &hashes(&recovery_set(9)), later);
    let _ = db.disable_totp(alice.id, Some(id), later).unwrap();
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
