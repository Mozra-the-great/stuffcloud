//! Tests of [`crate::passkeys`].

use std::sync::{Arc, Barrier};

use stuffcloud_core::etag::Condition;
use stuffcloud_core::recovery::{CODE_BYTES, COUNT, RecoveryCode, set_from};
use stuffcloud_core::second_factor::{CHALLENGE_TTL_MS, SecondFactor};
use stuffcloud_core::session::{Role, SignedInWith, UserKind};
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::{Secret, code_at, step_at};

use super::*;
use crate::{
    CheckedLogin, Failure, PasswordLogin, SecondStep, SessionLookup, StepUpOutcome, TotpState,
    Used, recovery_entry, token_hash,
};

const T: Timeouts = Timeouts {
    idle_ms: 100_000_000,
    absolute_ms: 1_000_000_000,
};
const NOW: i64 = 1_763_510_400_000;
const HOST: &str = "app.example.com";
const PHC: &str = "a stored hash";

fn db() -> (tempfile::TempDir, Arc<Database>) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("passkeys.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, Arc::new(db))
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

fn person(db: &Database, login: &str) -> i64 {
    db.create_user(login, UserKind::Person, Role::User, None, 1)
        .unwrap()
        .id
}

fn with_password(db: &Database, login: &str) -> i64 {
    let id = person(db, login);
    let _ = db.set_password(id, PHC, None, 1).unwrap();
    id
}

fn new_session(user_id: i64, token: u8) -> NewSession {
    NewSession {
        user_id,
        token_hash: hash(token),
        csrf_hash: hash(token.wrapping_add(100)),
        replaces: None,
        max_per_user: None,
    }
}

fn session(db: &Database, user_id: i64, token: u8) -> i64 {
    db.create_session(&new_session(user_id, token), &T, NOW)
        .unwrap()
        .id
}

fn alive(db: &Database, token: u8) -> bool {
    matches!(
        db.find_session(&hash(token), &T, NOW).unwrap(),
        SessionLookup::Active(_)
    )
}

fn rotation(token: u8) -> Rotation {
    Rotation {
        token_hash: hash(token),
        csrf_hash: hash(token.wrapping_add(100)),
    }
}

fn id(byte: u8) -> PasskeyId {
    PasskeyId::from_bytes([byte; 16])
}

fn name(text: &str) -> PasskeyName {
    PasskeyName::parse(text).unwrap()
}

/// A passkey whose every part follows from `byte`.
fn new_passkey(user_id: i64, byte: u8) -> NewPasskey {
    NewPasskey {
        user_id,
        public_id: id(byte),
        credential_id: vec![byte; 16],
        public_key: vec![byte, 1],
        user_handle: vec![7; 64],
        rp_id: HOST.to_owned(),
        name: name("Phone"),
        sign_count: 0,
        backup_eligible: true,
        backed_up: false,
        transports: vec!["hybrid", "internal"],
    }
}

fn codes(first: u8) -> Vec<RecoveryCode> {
    let mut random = [[first; CODE_BYTES]; COUNT];
    random[1] = [first.wrapping_add(1); CODE_BYTES];
    set_from(&random).into_iter().take(2).collect()
}

fn entries(first: u8) -> Vec<RecoveryEntry> {
    codes(first)
        .iter()
        .map(|code| recovery_entry(code, [first; 16]))
        .collect()
}

/// Adds a passkey from a session of its own (token 200).
fn add(db: &Database, new: &NewPasskey) -> Passkey {
    let session = session(db, new.user_id, 200);
    let added = db
        .add_passkey(new, &entries(1), session, &rotation(201), NOW)
        .unwrap();
    assert!(db.end_session(session, NOW).unwrap());
    match added {
        PasskeyAddition::Added { passkey, .. } => *passkey,
        other => panic!("{other:?}"),
    }
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW + 5,
        actor: Some("user:1/session".to_owned()),
        dry_run,
    }
}

fn any() -> Preconditions {
    Preconditions::default()
}

fn if_match(tag: &str) -> Preconditions {
    Preconditions {
        if_match: Some(Condition::parse(&format!("\"{tag}\"")).unwrap()),
        if_none_match: None,
    }
}

fn delete(db: &Database, user_id: i64, byte: u8) -> PasskeyRemoval {
    db.delete_passkey(user_id, id(byte), &at(HOST), &any(), None, &ctx(false))
        .unwrap()
}

fn used(passkey: &Passkey, sign_count: u32) -> PasskeyUse {
    PasskeyUse {
        passkey_id: passkey.id,
        user_id: passkey.user_id,
        sign_count,
        backed_up: true,
    }
}

/// `(actor, action, kind, key)` of the audit rows since `skip`.
fn audit_since(db: &Database, skip: usize) -> Vec<(Option<String>, String, String, String)> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .skip(skip)
        .map(|row| (row.actor, row.action, row.kind, row.key))
        .collect()
}

fn audit_len(db: &Database) -> usize {
    db.audit_log().unwrap().len()
}

fn actions(db: &Database, skip: usize) -> Vec<String> {
    audit_since(db, skip)
        .into_iter()
        .map(|(_, action, ..)| action)
        .collect()
}

fn remaining(db: &Database, user_id: i64) -> usize {
    db.second_factor_status(user_id, NOW)
        .unwrap()
        .recovery_codes_remaining
}

/// Usable is a passkey of the host `rp_id`, unless its public key is empty.
fn at(rp_id: &str) -> impl Fn(&Passkey) -> bool {
    move |passkey| passkey.rp_id == rp_id && !passkey.public_key.is_empty()
}

fn password_login(db: &Database, user_id: i64, rp_id: &str) -> PasswordLogin {
    db.complete_password_login(
        &CheckedLogin {
            session: &new_session(user_id, 60),
            challenge: &hash(61),
            verified: PHC,
            rehash: None,
            is_usable: &at(rp_id),
        },
        &T,
        NOW,
    )
    .unwrap()
}

fn activate_totp(db: &Database, user_id: i64) {
    let secret = Secret::from_bytes(*b"12345678901234567890");
    let _ = db.begin_totp(user_id, &secret, None, NOW).unwrap();
    let code = code_at(&secret, u64::try_from(step_at(NOW / 1000)).unwrap());
    let confirmed = db
        .confirm_totp(user_id, &code, &entries(20), None, None, NOW)
        .unwrap();
    assert!(matches!(confirmed, crate::Confirmation::Confirmed { .. }));
}

#[test]
fn a_new_passkey_is_stored_and_ends_the_other_sessions() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let keep = session(&db, alice, 1);
    let _other = session(&db, alice, 2);
    let start = audit_len(&db);
    let added = db
        .add_passkey(&new_passkey(alice, 9), &entries(1), keep, &rotation(3), NOW)
        .unwrap();
    let PasskeyAddition::Added {
        passkey,
        recovery_codes,
    } = added
    else {
        panic!("{added:?}");
    };
    let passkey = *passkey;
    assert!(recovery_codes);
    assert_eq!(
        passkey,
        Passkey {
            id: passkey.id,
            user_id: alice,
            public_id: id(9),
            credential_id: vec![9; 16],
            public_key: vec![9, 1],
            user_handle: vec![7; 64],
            rp_id: HOST.to_owned(),
            name: "Phone".to_owned(),
            sign_count: 0,
            backup_eligible: true,
            backed_up: false,
            transports: vec!["hybrid".to_owned(), "internal".to_owned()],
            created_at: NOW,
            updated_at: NOW,
            last_used_at: None,
        }
    );
    assert_eq!(db.passkeys(alice).unwrap(), std::slice::from_ref(&passkey));
    assert_eq!(db.passkey(alice, id(9)).unwrap(), Some(passkey.clone()));
    assert_eq!(db.passkey(alice, id(8)).unwrap(), None);
    assert_eq!(
        db.passkey_by_credential(&[9; 16]).unwrap(),
        Some(passkey.clone())
    );
    assert_eq!(db.passkey_by_credential(&[8; 16]).unwrap(), None);
    // The session that added it has new tokens; the others are gone.
    assert!(!alive(&db, 1) && !alive(&db, 2) && alive(&db, 3));
    assert_eq!(remaining(&db, alice), 2);
    assert_eq!(db.second_factor_status(alice, NOW).unwrap().passkeys, 1);
    let who = Some(format!("user:{alice}"));
    assert_eq!(
        audit_since(&db, start),
        [
            (
                who.clone(),
                "passkey.added".to_owned(),
                "passkey".to_owned(),
                passkey.id.to_string()
            ),
            (
                who.clone(),
                "session.ended_by_second_factor_change".to_owned(),
                "user".to_owned(),
                alice.to_string()
            ),
            (
                who,
                "session.rotated".to_owned(),
                "session".to_owned(),
                keep.to_string()
            ),
        ]
    );
}

#[test]
fn recovery_codes_come_with_the_first_second_factor_only() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let _first = add(&db, &new_passkey(alice, 1));
    let keep = session(&db, alice, 1);
    let second = db
        .add_passkey(
            &new_passkey(alice, 2),
            &entries(30),
            keep,
            &rotation(2),
            NOW,
        )
        .unwrap();
    assert!(matches!(
        second,
        PasskeyAddition::Added {
            recovery_codes: false,
            ..
        }
    ));
    // The codes of the first are the ones that work.
    let redeem = |code: &RecoveryCode, at: i64| {
        let keep = db.create_session(&new_session(alice, 90), &T, NOW).unwrap();
        let outcome = db
            .step_up(
                keep.id,
                alice,
                Some(PHC),
                Some(&SecondFactor::Recovery(code.clone())),
                None,
                at,
            )
            .unwrap();
        let _ended = db.end_session(keep.id, NOW).unwrap();
        outcome
    };
    assert_eq!(
        redeem(&codes(1)[0], NOW),
        StepUpOutcome::Granted {
            used: Some(Used::RecoveryCode { remaining: 1 })
        }
    );
    assert!(matches!(
        redeem(&codes(30)[0], NOW),
        StepUpOutcome::Rejected(_)
    ));
    // Nor does an account with an authenticator app get new ones.
    let bob = with_password(&db, "bob");
    activate_totp(&db, bob);
    let keep = session(&db, bob, 3);
    let added = db
        .add_passkey(&new_passkey(bob, 3), &entries(40), keep, &rotation(4), NOW)
        .unwrap();
    assert!(matches!(
        added,
        PasskeyAddition::Added {
            recovery_codes: false,
            ..
        }
    ));
}

#[test]
fn a_credential_is_registered_once_whoever_has_it() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let bob = with_password(&db, "bob");
    let _passkey = add(&db, &new_passkey(alice, 1));
    for user in [alice, bob] {
        let keep = session(&db, user, 50);
        let again = NewPasskey {
            public_id: id(77),
            ..new_passkey(user, 1)
        };
        assert_eq!(
            db.add_passkey(&again, &entries(1), keep, &rotation(51), NOW)
                .unwrap(),
            PasskeyAddition::Exists
        );
        assert!(alive(&db, 50));
        assert!(db.end_session(keep, NOW).unwrap());
    }
    assert!(db.passkeys(bob).unwrap().is_empty(), "no passkey is left");
}

#[test]
fn an_account_has_at_most_twenty_passkeys() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    for byte in 1..=20 {
        let _passkey = add(&db, &new_passkey(alice, byte));
    }
    let keep = session(&db, alice, 50);
    assert_eq!(
        db.add_passkey(
            &new_passkey(alice, 21),
            &entries(1),
            keep,
            &rotation(51),
            NOW
        )
        .unwrap(),
        PasskeyAddition::LimitReached
    );
    assert_eq!(db.passkeys(alice).unwrap().len(), 20);
    // The limit is per account.
    let bob = with_password(&db, "bob");
    let _passkey = add(&db, &new_passkey(bob, 21));
}

#[test]
fn a_passkey_for_a_session_that_ended_is_not_stored() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let other = session(&db, alice, 1);
    assert_eq!(
        db.add_passkey(
            &new_passkey(alice, 1),
            &entries(1),
            other + 1,
            &rotation(3),
            NOW
        )
        .unwrap(),
        PasskeyAddition::NoSession
    );
    assert!(
        db.passkeys(alice).unwrap().is_empty(),
        "no passkey is stored"
    );
    assert!(alive(&db, 1));
    assert_eq!(remaining(&db, alice), 0);
}

#[test]
fn a_rename_follows_the_resource_conventions() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let bob = with_password(&db, "bob");
    let passkey = add(&db, &new_passkey(alice, 1));
    let start = audit_len(&db);
    let rename = |user: i64, text: &str, when: &Preconditions, dry: bool| {
        db.rename_passkey(user, id(1), &name(text), when, &ctx(dry))
            .unwrap()
    };
    assert_eq!(rename(bob, "x", &any(), false), PasskeyRename::Unknown);
    assert_eq!(
        rename(alice, "x", &if_match("other"), false),
        PasskeyRename::PreconditionFailed
    );
    assert_eq!(
        rename(alice, "Phone", &any(), false),
        PasskeyRename::Written {
            change: Change::Unchanged,
            previous: Box::new(passkey.clone()),
            current: Box::new(passkey.clone()),
        }
    );
    let renamed = Passkey {
        name: "Blue key".to_owned(),
        updated_at: NOW + 5,
        ..passkey.clone()
    };
    let expected = PasskeyRename::Written {
        change: Change::Updated,
        previous: Box::new(passkey.clone()),
        current: Box::new(renamed.clone()),
    };
    assert_eq!(rename(alice, "Blue key", &any(), true), expected);
    assert_eq!(audit_len(&db), start);
    assert_eq!(db.passkey(alice, id(1)).unwrap(), Some(passkey.clone()));
    assert_eq!(
        rename(alice, "Blue key", &if_match(&passkey.etag()), false),
        expected
    );
    assert_eq!(db.passkey(alice, id(1)).unwrap(), Some(renamed.clone()));
    assert_ne!(renamed.etag(), passkey.etag());
    assert_eq!(
        audit_since(&db, start),
        [(
            Some("user:1/session".to_owned()),
            "passkey.renamed".to_owned(),
            "passkey".to_owned(),
            passkey.id.to_string()
        )]
    );
}

#[test]
fn a_removed_passkey_takes_sessions_challenges_and_the_last_recovery_codes() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let bob = with_password(&db, "bob");
    let first = add(&db, &new_passkey(alice, 1));
    let _second = add(&db, &new_passkey(alice, 2));
    let keep = session(&db, alice, 1);
    let _other = session(&db, alice, 2);
    let _ = db.create_challenge(alice, &hash(70), NOW).unwrap();
    let start = audit_len(&db);
    assert_eq!(delete(&db, bob, 1), PasskeyRemoval::Unknown);
    let remove = |when: &Preconditions, session: i64, dry: bool| {
        db.delete_passkey(
            alice,
            id(1),
            &at(HOST),
            when,
            Some((session, rotation(3))),
            &ctx(dry),
        )
        .unwrap()
    };
    assert_eq!(
        remove(&if_match("other"), keep, false),
        PasskeyRemoval::PreconditionFailed
    );
    assert_eq!(remove(&any(), 999, false), PasskeyRemoval::NoSession);
    let gone = PasskeyRemoval::Deleted {
        previous: Box::new(first.clone()),
    };
    assert_eq!(remove(&any(), keep, true), gone);
    assert!(alive(&db, 1) && alive(&db, 2));
    assert_eq!(audit_len(&db), start);
    assert_eq!(db.passkeys(alice).unwrap().len(), 2);
    assert_eq!(remove(&if_match(&first.etag()), keep, false), gone);
    assert!(!alive(&db, 1) && !alive(&db, 2) && alive(&db, 3));
    assert_eq!(db.challenge_owner(&hash(70), NOW).unwrap(), None);
    assert_eq!(
        actions(&db, start),
        [
            "passkey.removed",
            "session.ended_by_second_factor_change",
            "session.rotated"
        ]
    );
    // One passkey is left, so the recovery codes stay; they go with it.
    assert_eq!(remaining(&db, alice), 2);
    assert!(matches!(
        delete(&db, alice, 2),
        PasskeyRemoval::Deleted { .. }
    ));
    assert_eq!(remaining(&db, alice), 0);
    assert!(!alive(&db, 3));
    assert!(!db.has_second_factor(alice).unwrap());
}

#[test]
fn the_authenticator_app_keeps_the_recovery_codes_and_so_does_a_passkey() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    activate_totp(&db, alice);
    let _passkey = add(&db, &new_passkey(alice, 1));
    assert!(matches!(
        delete(&db, alice, 1),
        PasskeyRemoval::Deleted { .. }
    ));
    assert_eq!(remaining(&db, alice), 2);
    let _passkey = add(&db, &new_passkey(alice, 1));
    let _off = db.disable_totp(alice, &|_| true, None, None, NOW).unwrap();
    assert_eq!(remaining(&db, alice), 2);
    assert!(db.has_second_factor(alice).unwrap());
    assert_eq!(
        db.second_factor_status(alice, NOW).unwrap().totp,
        TotpState::Off
    );
    // A new set replaces them, also without the app.
    assert!(
        db.regenerate_recovery_codes(alice, &entries(50)[..1], NOW)
            .unwrap()
    );
    assert_eq!(remaining(&db, alice), 1);
}

#[test]
fn the_last_way_to_log_in_is_not_removed() {
    let (_dir, db) = db();
    // No password: only the passkeys of the current relying party count.
    let alice = person(&db, "alice");
    let _here = add(&db, &new_passkey(alice, 1));
    let elsewhere = NewPasskey {
        rp_id: "old.example.com".to_owned(),
        ..new_passkey(alice, 2)
    };
    let _elsewhere = add(&db, &elsewhere);
    assert_eq!(delete(&db, alice, 1), PasskeyRemoval::LastLogin);
    // Nor does one count whose signatures cannot be checked.
    let _broken = add(
        &db,
        &NewPasskey {
            public_key: Vec::new(),
            ..new_passkey(alice, 4)
        },
    );
    assert_eq!(delete(&db, alice, 1), PasskeyRemoval::LastLogin);
    assert!(matches!(
        delete(&db, alice, 4),
        PasskeyRemoval::Deleted { .. }
    ));
    let start = audit_len(&db);
    // Also when the address has no passkeys at all.
    assert_eq!(
        db.delete_passkey(alice, id(1), &|_| false, &any(), None, &ctx(false))
            .unwrap(),
        PasskeyRemoval::LastLogin
    );
    assert_eq!(audit_len(&db), start);
    assert_eq!(db.passkeys(alice).unwrap().len(), 2);
    // The one that does not work here can go.
    assert!(matches!(
        delete(&db, alice, 2),
        PasskeyRemoval::Deleted { .. }
    ));
    let _third = add(&db, &new_passkey(alice, 3));
    assert!(matches!(
        delete(&db, alice, 1),
        PasskeyRemoval::Deleted { .. }
    ));
    assert_eq!(delete(&db, alice, 3), PasskeyRemoval::LastLogin);
    // With a password the last passkey can go, whatever the address is.
    let _ = db.set_password(alice, PHC, None, NOW).unwrap();
    assert!(matches!(
        db.delete_passkey(alice, id(3), &|_| false, &any(), None, &ctx(false))
            .unwrap(),
        PasskeyRemoval::Deleted { .. }
    ));
}

#[test]
fn parallel_removals_leave_one_passkey() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    for byte in 1..=8 {
        let _passkey = add(&db, &new_passkey(alice, byte));
    }
    let start = Arc::new(Barrier::new(8));
    let threads: Vec<_> = (1..=8)
        .map(|byte| {
            let (db, start) = (Arc::clone(&db), Arc::clone(&start));
            std::thread::spawn(move || {
                let _leader = start.wait();
                delete(&db, alice, byte)
            })
        })
        .collect();
    let refused = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .filter(|outcome| *outcome == PasskeyRemoval::LastLogin)
        .count();
    assert_eq!(refused, 1);
    assert_eq!(db.passkeys(alice).unwrap().len(), 1);
}

#[test]
fn a_login_starts_a_session_and_records_the_use() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let passkey = add(&db, &new_passkey(alice, 1));
    let start = audit_len(&db);
    let outcome = db
        .complete_passkey_login(
            &used(&passkey, 4),
            None,
            &new_session(alice, 5),
            &T,
            NOW + 9,
        )
        .unwrap();
    let PasskeyUseOutcome::Accepted(session) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(session.user.id, alice);
    assert!(alive(&db, 5));
    let list = db.sessions_of(alice, &T, NOW + 9).unwrap();
    assert_eq!(list[0].signed_in_with, Some(SignedInWith::Passkey));
    let after = db.passkey(alice, id(1)).unwrap().unwrap();
    assert_eq!(
        after,
        Passkey {
            sign_count: 4,
            backed_up: true,
            last_used_at: Some(NOW + 9),
            ..passkey.clone()
        }
    );
    // A use is no change of the resource.
    assert_eq!(after.etag(), passkey.etag());
    assert_eq!(
        audit_since(&db, start)[0],
        (
            Some(format!("user:{alice}")),
            "passkey.login".to_owned(),
            "passkey".to_owned(),
            passkey.id.to_string()
        )
    );
    assert_eq!(actions(&db, start), ["passkey.login", "session.created"]);
}

#[test]
fn a_counter_that_does_not_grow_logs_nobody_in() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let passkey = add(&db, &new_passkey(alice, 1));
    for (sent, accepted) in [
        (0, true),
        (0, true),
        (5, true),
        (5, false),
        (4, false),
        (0, false),
        (6, true),
        (u32::MAX, true),
        (u32::MAX, false),
    ] {
        let start = audit_len(&db);
        let outcome = db
            .complete_passkey_login(&used(&passkey, sent), None, &new_session(alice, 5), &T, NOW)
            .unwrap();
        if let PasskeyUseOutcome::Accepted(session) = outcome {
            assert!(accepted, "{sent}");
            assert!(db.end_session(session.id, NOW).unwrap());
        } else {
            assert!(!accepted, "{sent}");
            assert_eq!(outcome, PasskeyUseOutcome::CounterRegressed);
            assert_eq!(
                audit_since(&db, start),
                [(
                    Some(format!("user:{alice}")),
                    PASSKEY_COUNTER_REGRESSED.to_owned(),
                    "passkey".to_owned(),
                    passkey.id.to_string()
                )]
            );
            assert!(!alive(&db, 5));
        }
    }
    assert_eq!(
        db.passkey(alice, id(1)).unwrap().unwrap().sign_count,
        u32::MAX
    );
}

/// ADR 0041: a counter that went back as the second step has its row and counts against the password step
/// in the same transaction; the step stays open until the fifth.
#[test]
fn a_counter_that_went_back_counts_against_the_password_step() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let passkey = add(&db, &new_passkey(alice, 1));
    let attempt = |sent| {
        db.complete_passkey_login(
            &used(&passkey, sent),
            Some(&hash(41)),
            &new_session(alice, 5),
            &T,
            NOW,
        )
        .unwrap()
    };
    let _ = db.create_challenge(alice, &hash(41), NOW).unwrap();
    assert!(matches!(attempt(7), PasskeyUseOutcome::Accepted(_)));
    assert_eq!(attempt(8), PasskeyUseOutcome::ChallengeOver, "used up");
    let _ = db.create_challenge(alice, &hash(41), NOW).unwrap();
    for _ in 0..5 {
        let start = audit_len(&db);
        assert_eq!(attempt(7), PasskeyUseOutcome::CounterRegressed);
        assert_eq!(
            actions(&db, start),
            [
                PASSKEY_COUNTER_REGRESSED,
                crate::LOGIN_SECOND_FACTOR_PASSKEY_FAILED
            ]
        );
    }
    let start = audit_len(&db);
    assert_eq!(attempt(8), PasskeyUseOutcome::ChallengeOver, "the fifth");
    assert_eq!(audit_len(&db), start);
}

#[test]
fn a_removed_passkey_logs_nobody_in() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let bob = with_password(&db, "bob");
    let passkey = add(&db, &new_passkey(alice, 1));
    // The passkey of another account is as good as none.
    let foreign = PasskeyUse {
        user_id: bob,
        ..used(&passkey, 0)
    };
    assert_eq!(
        db.complete_passkey_login(&foreign, None, &new_session(bob, 5), &T, NOW)
            .unwrap(),
        PasskeyUseOutcome::Gone
    );
    assert!(matches!(
        delete(&db, alice, 1),
        PasskeyRemoval::Deleted { .. }
    ));
    let start = audit_len(&db);
    assert_eq!(
        db.complete_passkey_login(&used(&passkey, 0), None, &new_session(alice, 5), &T, NOW)
            .unwrap(),
        PasskeyUseOutcome::Gone
    );
    let keep = session(&db, alice, 6);
    assert_eq!(
        db.step_up_with_passkey(keep, &used(&passkey, 0), &rotation(7), NOW)
            .unwrap(),
        PasskeyUseOutcome::Gone
    );
    assert_eq!(actions(&db, start), ["session.created"]);
}

#[test]
fn the_second_step_uses_up_its_challenge() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let bob = with_password(&db, "bob");
    let passkey = add(&db, &new_passkey(alice, 1));
    let login = |challenge: u8, at: i64| {
        db.complete_passkey_login(
            &used(&passkey, 0),
            Some(&hash(challenge)),
            &new_session(alice, challenge),
            &T,
            at,
        )
        .unwrap()
    };
    let _ = db.create_challenge(bob, &hash(40), NOW).unwrap();
    let _ = db.create_challenge(alice, &hash(41), NOW).unwrap();
    let start = audit_len(&db);
    // Unknown, of another account, and a moment too late.
    assert_eq!(login(42, NOW), PasskeyUseOutcome::ChallengeOver);
    assert_eq!(login(40, NOW), PasskeyUseOutcome::ChallengeOver);
    assert_eq!(
        login(41, NOW + CHALLENGE_TTL_MS),
        PasskeyUseOutcome::ChallengeOver
    );
    // Opened while the clock ran ahead (#43).
    assert_eq!(login(41, NOW - 60_001), PasskeyUseOutcome::ChallengeOver);
    assert_eq!(audit_len(&db), start);
    let _ = db.create_challenge(alice, &hash(43), NOW).unwrap();
    assert!(matches!(
        login(43, NOW - 60_000),
        PasskeyUseOutcome::Accepted(_)
    ));
    assert!(matches!(
        login(41, NOW + CHALLENGE_TTL_MS - 1),
        PasskeyUseOutcome::Accepted(_)
    ));
    assert_eq!(login(41, NOW), PasskeyUseOutcome::ChallengeOver);
    assert_eq!(db.challenge_owner(&hash(40), NOW).unwrap(), Some(bob));
}

#[test]
fn a_step_up_marks_the_session_and_gives_it_new_tokens() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let bob = with_password(&db, "bob");
    let passkey = add(&db, &new_passkey(alice, 1));
    let keep = session(&db, alice, 1);
    let foreign = session(&db, bob, 2);
    let start = audit_len(&db);
    for gone in [foreign, 999] {
        assert_eq!(
            db.step_up_with_passkey(gone, &used(&passkey, 3), &rotation(3), NOW + 7)
                .unwrap(),
            PasskeyUseOutcome::NoSession
        );
    }
    assert_eq!(audit_len(&db), start);
    assert_eq!(
        db.step_up_with_passkey(keep, &used(&passkey, 3), &rotation(3), NOW + 7)
            .unwrap(),
        PasskeyUseOutcome::Accepted(())
    );
    assert!(!alive(&db, 1));
    let SessionLookup::Active(session) = db.find_session(&hash(3), &T, NOW + 7).unwrap() else {
        panic!("the session has its new token");
    };
    assert_eq!(session.stepped_up_at, Some(NOW + 7));
    assert_eq!(actions(&db, start), ["passkey.step_up", "session.rotated"]);
    // A regressed counter is recorded and changes nothing about the session.
    assert_eq!(
        db.step_up_with_passkey(keep, &used(&passkey, 3), &rotation(4), NOW + 8)
            .unwrap(),
        PasskeyUseOutcome::CounterRegressed
    );
    assert!(alive(&db, 3));
    assert_eq!(
        actions(&db, start)[2..],
        [PASSKEY_COUNTER_REGRESSED.to_owned()]
    );
}

#[test]
fn a_passkey_asks_for_the_second_step_of_a_password_login() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let methods = |rp_id: &str| {
        let outcome = password_login(&db, alice, rp_id);
        let _ = db.set_password(alice, PHC, None, NOW).unwrap();
        match outcome {
            PasswordLogin::Challenge { methods, .. } => Some((methods.totp, methods.passkey)),
            PasswordLogin::Session(_) => None,
            PasswordLogin::PasswordChanged => panic!("the password is the same"),
            PasswordLogin::FactorOverdue => panic!("nobody asks for a factor"),
        }
    };
    assert_eq!(methods(HOST), None);
    let _passkey = add(&db, &new_passkey(alice, 1));
    assert_eq!(methods(HOST), Some((false, true)));
    // After a change of the address the step stays, and the passkey cannot be used for it.
    assert_eq!(methods("new.example.com"), Some((false, false)));
    activate_totp(&db, alice);
    assert_eq!(methods(HOST), Some((true, true)));
}

#[test]
fn an_account_with_passkeys_only_can_use_its_recovery_codes() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let _passkey = add(&db, &new_passkey(alice, 1));
    let _ = db.create_challenge(alice, &hash(41), NOW).unwrap();
    let step = |factor: &SecondFactor| {
        db.complete_second_step(&hash(41), factor, &new_session(alice, 5), &T, NOW)
            .unwrap()
    };
    let start = audit_len(&db);
    let nothing_counted = Failure {
        failures: 0,
        alert: None,
    };
    let wrong_code = SecondFactor::parse("123456").unwrap();
    let wrong_recovery = SecondFactor::Recovery(codes(90)[0].clone());
    assert_eq!(step(&wrong_code), SecondStep::Rejected(nothing_counted));
    assert_eq!(step(&wrong_recovery), SecondStep::Rejected(nothing_counted));
    assert_eq!(
        actions(&db, start),
        [crate::LOGIN_SECOND_FACTOR_FAILED; 2].map(str::to_owned)
    );
    assert!(matches!(
        step(&SecondFactor::Recovery(codes(1)[0].clone())),
        SecondStep::LoggedIn {
            used: Used::RecoveryCode { remaining: 1 },
            ..
        }
    ));
    // The step-up asks for the second factor too, and takes a recovery code.
    let keep = session(&db, alice, 6);
    let step_up = |factor: Option<&SecondFactor>| {
        db.step_up(keep, alice, Some(PHC), factor, None, NOW)
            .unwrap()
    };
    assert_eq!(step_up(None), StepUpOutcome::SecondFactorRequired);
    assert_eq!(
        step_up(Some(&wrong_code)),
        StepUpOutcome::Rejected(nothing_counted)
    );
    assert_eq!(
        step_up(Some(&SecondFactor::Recovery(codes(1)[1].clone()))),
        StepUpOutcome::Granted {
            used: Some(Used::RecoveryCode { remaining: 0 })
        }
    );
}

#[test]
fn five_wrong_codes_end_the_challenge_of_an_account_with_passkeys_only() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let _passkey = add(&db, &new_passkey(alice, 1));
    let _ = db.create_challenge(alice, &hash(41), NOW).unwrap();
    let wrong = SecondFactor::parse("123456").unwrap();
    for _attempt in 0..5 {
        assert_eq!(db.challenge_owner(&hash(41), NOW).unwrap(), Some(alice));
        let _outcome = db
            .complete_second_step(&hash(41), &wrong, &new_session(alice, 5), &T, NOW)
            .unwrap();
    }
    assert_eq!(db.challenge_owner(&hash(41), NOW).unwrap(), None);
}

#[test]
fn a_right_passkey_ends_the_wrong_codes_in_a_row() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    activate_totp(&db, alice);
    let passkey = add(&db, &new_passkey(alice, 1));
    let keep = session(&db, alice, 1);
    let wrong = SecondFactor::Recovery(codes(90)[0].clone());
    let failed = || db.second_factor_status(alice, NOW).unwrap().failed_attempts;
    let _rejected = db
        .step_up(keep, alice, Some(PHC), Some(&wrong), None, NOW)
        .unwrap();
    assert_eq!(failed(), 1);
    let _accepted = db
        .step_up_with_passkey(keep, &used(&passkey, 0), &rotation(2), NOW)
        .unwrap();
    assert_eq!(failed(), 0);
}

#[test]
fn the_operators_reset_takes_every_second_factor() {
    let (_dir, db) = db();
    for (login, totp, passkeys, expected) in [
        ("none", false, 0_u8, vec![]),
        ("app", true, 0, vec!["totp.reset_by_operator"]),
        ("keys", false, 2, vec!["passkeys.reset_by_operator"]),
        (
            "both",
            true,
            1,
            vec!["totp.reset_by_operator", "passkeys.reset_by_operator"],
        ),
    ] {
        let user = with_password(&db, login);
        if totp {
            activate_totp(&db, user);
        }
        for number in 0..passkeys {
            let byte = u8::try_from(user).unwrap() * 10 + number;
            let _passkey = add(&db, &new_passkey(user, byte));
        }
        let _session = session(&db, user, 1);
        let _ = db.create_challenge(user, &hash(41), NOW).unwrap();
        let start = audit_len(&db);
        let changed = !expected.is_empty();
        assert_eq!(db.reset_second_factor(user, NOW).unwrap(), changed);
        assert!(!db.has_second_factor(user).unwrap());
        assert_eq!(remaining(&db, user), 0);
        assert_eq!(alive(&db, 1), !changed, "{login}");
        assert_eq!(
            db.challenge_owner(&hash(41), NOW).unwrap().is_none(),
            changed
        );
        let rows = audit_since(&db, start);
        let named: Vec<&str> = rows
            .iter()
            .map(|(_, action, ..)| action.as_str())
            .filter(|action| action.ends_with("by_operator"))
            .collect();
        assert_eq!(named, expected, "{login}");
        if changed {
            assert_eq!(rows[0].0, None);
            assert_eq!(rows[0].3, user.to_string());
        } else {
            let _ended = db.end_user_sessions(user, None, NOW).unwrap();
            let _ = db.set_password(user, PHC, None, NOW).unwrap();
        }
    }
}

#[test]
fn a_password_change_and_a_role_change_leave_the_passkeys() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let _passkey = add(&db, &new_passkey(alice, 1));
    let _ = db.set_password(alice, "another hash", None, NOW).unwrap();
    let _ = db.set_role(alice, Role::Admin, None, NOW).unwrap();
    let _ = db.end_user_sessions(alice, None, NOW).unwrap();
    assert_eq!(db.passkeys(alice).unwrap().len(), 1);
    assert_eq!(remaining(&db, alice), 2);
}

#[test]
fn the_debug_output_leaves_the_keys_out() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let new = new_passkey(alice, 1);
    assert_eq!(
        format!("{new:?}"),
        format!("NewPasskey {{ user_id: {alice}, name: PasskeyName(\"Phone\"), .. }}")
    );
    let passkey = add(&db, &new);
    assert_eq!(
        format!("{passkey:?}"),
        format!(
            "Passkey {{ id: {}, user_id: {alice}, name: \"Phone\", .. }}",
            passkey.id
        )
    );
}

#[test]
fn a_stored_id_that_is_none_is_reported() {
    let (dir, db) = db();
    let alice = with_password(&db, "alice");
    let _passkey = add(&db, &new_passkey(alice, 1));
    let _rows = Connection::open(dir.path().join("passkeys.sqlite3"))
        .unwrap()
        .execute("UPDATE passkeys SET public_id = ?1", ["X".repeat(32)])
        .unwrap();
    assert!(matches!(
        db.passkeys(alice),
        Err(DbError::Corrupt("a stored passkey id is not valid"))
    ));
}

/// #415: a passkey of another address keeps the second step on. The last factor that can pass it stays while
/// no recovery code is left.
#[test]
fn the_last_factor_that_passes_the_second_step_stays() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let _here = add(&db, &new_passkey(alice, 1));
    let elsewhere = NewPasskey {
        rp_id: "old.example.com".to_owned(),
        ..new_passkey(alice, 2)
    };
    let _elsewhere = add(&db, &elsewhere);
    let use_codes = || {
        let conn = db.lock().unwrap();
        let _rows = conn.execute("UPDATE recovery_codes SET used_at = 1", []);
    };
    use_codes();
    let rows = audit_len(&db);
    assert_eq!(delete(&db, alice, 1), PasskeyRemoval::LastSecondFactor);
    assert_eq!(db.passkeys(alice).unwrap().len(), 2);
    // With an app it goes, and then the app stays.
    activate_totp(&db, alice);
    use_codes();
    assert!(audit_len(&db) > rows);
    assert!(matches!(
        delete(&db, alice, 1),
        PasskeyRemoval::Deleted { .. }
    ));
    let turn_off = |rp_id| db.disable_totp(alice, &at(rp_id), None, None, NOW).unwrap();
    assert_eq!(turn_off(HOST), crate::Disabling::LastSecondFactor);
    assert_eq!(
        db.second_factor_status(alice, NOW).unwrap().totp,
        TotpState::Active
    );
    // One code is enough, and so is a passkey that works.
    assert!(
        db.regenerate_recovery_codes(alice, &entries(50)[..1], NOW)
            .unwrap()
    );
    assert_eq!(turn_off(HOST), crate::Disabling::Disabled);
    use_codes();
    // The one that is of no use here can always go, and it takes the second step with it.
    assert!(matches!(
        delete(&db, alice, 2),
        PasskeyRemoval::Deleted { .. }
    ));
    assert!(!db.has_second_factor(alice).unwrap());
}

#[test]
fn an_enrolment_nobody_confirmed_is_no_factor() {
    let (_dir, db) = db();
    let alice = with_password(&db, "alice");
    let _passkey = add(&db, &new_passkey(alice, 1));
    {
        let conn = db.lock().unwrap();
        let _rows = conn.execute("UPDATE recovery_codes SET used_at = 1", []);
    }
    let secret = Secret::from_bytes(*b"12345678901234567890");
    let _ = db.begin_totp(alice, &secret, None, NOW).unwrap();
    // Its end takes nothing away, even when the passkey is of no use.
    assert_eq!(
        db.disable_totp(alice, &|_| false, None, None, NOW).unwrap(),
        crate::Disabling::Disabled
    );
}
