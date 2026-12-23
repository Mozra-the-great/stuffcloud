//! Tests of [`crate::sign_in_changes`]: what the list keeps and which mails are due. That each change
//! records its kind is in the tests of `crate::second_factor`, `crate::passkeys` and `crate::accounts`.

use proptest::prelude::*;
use stuffcloud_core::account::Login;
use stuffcloud_core::session::Role;
use stuffcloud_core::sign_in_change::MAILS_PER_KIND;

use super::*;
use crate::{NewAccount, Registration};

const NOW: i64 = 1_800_000_000_000;

fn person(db: &Database, login: &str) -> i64 {
    match db
        .register(
            &NewAccount {
                login: &Login::parse(login).unwrap(),
                email: None,
                role: Role::User,
                password_hash: "stored-password",
            },
            None,
            NOW,
        )
        .unwrap()
    {
        Registration::Created(user) => user.id,
        other => panic!("{other:?}"),
    }
}

fn database() -> (tempfile::TempDir, Database, i64) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("changes.db")).unwrap();
    let _report = db.migrate().unwrap();
    let alice = person(&db, "alice");
    (dir, db, alice)
}

fn note(db: &Database, user_id: i64, kind: SignInChange, at: i64) {
    let mut conn = db.lock().unwrap();
    let tx = conn.transaction().unwrap();
    record(&tx, user_id, kind, at).unwrap();
    tx.commit().unwrap();
}

fn listed(db: &Database, user_id: i64) -> Vec<(SignInChange, i64)> {
    let changes = db.sign_in_changes(user_id).unwrap();
    changes.into_iter().map(|one| (one.kind, one.at)).collect()
}

/// The due ones as (account, kind, time, last).
fn taken(db: &Database, limit: usize) -> Vec<(i64, SignInChange, i64, bool)> {
    let due = db.take_due_notices(limit).unwrap();
    due.into_iter()
        .map(|one| (one.user_id, one.change.kind, one.change.at, one.last))
        .collect()
}

#[test]
fn a_new_account_has_no_change_and_no_mail() {
    let (_dir, db, alice) = database();
    assert_eq!(listed(&db, alice), []);
    assert_eq!(taken(&db, 10), []);
}

#[test]
fn the_newest_five_of_a_kind_stay_and_push_no_other_kind_out() {
    let (_dir, db, alice) = database();
    let bob = person(&db, "bob");
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    note(&db, bob, SignInChange::TotpOff, NOW);
    // An hour apart, so that no limit of the mails keeps a row.
    let times: Vec<i64> = (1..=7).map(|n| NOW + n * MAIL_WINDOW_MS).collect();
    for at in &times {
        note(&db, alice, SignInChange::TotpOff, *at);
    }
    let mut expected: Vec<(SignInChange, i64)> = times[2..]
        .iter()
        .rev()
        .map(|at| (SignInChange::TotpOff, *at))
        .collect();
    expected.push((SignInChange::PasskeyAdded, NOW));
    assert_eq!(listed(&db, alice), expected);
    assert_eq!(listed(&db, bob), [(SignInChange::TotpOff, NOW)]);
}

#[test]
fn three_mails_of_a_kind_in_an_hour_whatever_else_happens() {
    let (_dir, db, alice) = database();
    let bob = person(&db, "bob");
    for n in 0..10 {
        note(&db, alice, SignInChange::TotpOn, NOW + n);
    }
    // The flood of one kind takes nothing from another kind or another account.
    note(&db, alice, SignInChange::PasskeyAdded, NOW + 10);
    note(&db, bob, SignInChange::TotpOn, NOW + 11);
    assert_eq!(
        taken(&db, 100),
        [
            (alice, SignInChange::TotpOn, NOW, false),
            (alice, SignInChange::TotpOn, NOW + 1, false),
            (alice, SignInChange::TotpOn, NOW + 2, true),
            (alice, SignInChange::PasskeyAdded, NOW + 10, false),
            (bob, SignInChange::TotpOn, NOW + 11, false),
        ]
    );
    // The mailed ones are still counted, although five newer ones are there, and taking them
    // changes nothing about that.
    note(&db, alice, SignInChange::TotpOn, NOW + MAIL_WINDOW_MS - 1);
    assert_eq!(taken(&db, 100), []);
    // An hour after the first one there is room for one, and it is again the last.
    note(&db, alice, SignInChange::TotpOn, NOW + MAIL_WINDOW_MS);
    let at = NOW + MAIL_WINDOW_MS;
    assert_eq!(taken(&db, 100), [(alice, SignInChange::TotpOn, at, true)]);
}

#[test]
fn a_clock_that_was_set_back_silences_nothing() {
    let (_dir, db, alice) = database();
    for _ in 0..3 {
        note(
            &db,
            alice,
            SignInChange::PasskeyAdded,
            NOW + 10 * MAIL_WINDOW_MS,
        );
    }
    assert_eq!(taken(&db, 10).len(), 3);
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    assert_eq!(
        taken(&db, 10),
        [(alice, SignInChange::PasskeyAdded, NOW, false)]
    );
    // One made in the very same millisecond counts.
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    assert!(taken(&db, 10).last().unwrap().3);
}

#[test]
fn each_is_taken_once_oldest_first_and_no_more_than_asked_for() {
    let (_dir, db, alice) = database();
    for (n, kind) in (0_i64..).zip(SignInChange::ALL) {
        note(&db, alice, kind, NOW + n);
    }
    assert_eq!(taken(&db, 0), []);
    let first = taken(&db, 3);
    let kinds: Vec<SignInChange> = first.iter().map(|one| one.1).collect();
    assert_eq!(kinds, SignInChange::ALL[..3]);
    let rest: Vec<SignInChange> = taken(&db, 100).iter().map(|one| one.1).collect();
    assert_eq!(rest, SignInChange::ALL[3..]);
    assert_eq!(taken(&db, 100), []);
    // The owner still sees them.
    assert_eq!(listed(&db, alice).len(), SignInChange::ALL.len());
}

#[test]
fn a_change_that_is_rolled_back_leaves_nothing() {
    let (_dir, db, alice) = database();
    {
        let mut conn = db.lock().unwrap();
        let tx = conn.transaction().unwrap();
        record(&tx, alice, SignInChange::PasswordReset, NOW).unwrap();
    }
    assert_eq!(listed(&db, alice), []);
    assert_eq!(taken(&db, 10), []);
}

#[test]
fn an_unknown_kind_is_a_damaged_database() {
    let (_dir, db, alice) = database();
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO sign_in_changes (user_id, kind, at, mail) VALUES (?1, 'x', 1, 1)",
            [alice],
        )
        .unwrap();
    let error = db.sign_in_changes(alice).unwrap_err().to_string();
    assert!(error.contains("a sign-in change has an unknown kind"));
    assert!(matches!(db.take_due_notices(1), Err(DbError::Corrupt(_))));
}

proptest! {
    /// Whatever one account does, in whatever order: each kind has at most three mails in any hour, the
    /// first change of a kind in an hour is always mailed, the newest five of a kind are listed, and
    /// the rows of an account stay few.
    #[test]
    fn no_order_of_changes_swallows_a_mail_or_floods_the_owner(
        steps in proptest::collection::vec((0_usize..8, 0_i64..=MAIL_WINDOW_MS / 2), 1..60),
    ) {
        let (_dir, db, alice) = database();
        let mut now = NOW;
        let mut made: Vec<(SignInChange, i64)> = Vec::new();
        let mut mailed: Vec<(SignInChange, i64)> = Vec::new();
        for (kind, wait) in steps {
            now = now.saturating_add(wait);
            let since = now.saturating_sub(MAIL_WINDOW_MS);
            let kind = SignInChange::ALL[kind];
            let recent = |list: &[(SignInChange, i64)]| {
                list.iter()
                    .filter(|(one, at)| *one == kind && *at > since)
                    .count()
            };
            let (before, sent) = (recent(&made), recent(&mailed));
            note(&db, alice, kind, now);
            made.push((kind, now));
            let due = taken(&db, 10);
            prop_assert!(due.len() <= 1);
            prop_assert_eq!(due.len() == 1, sent < 3);
            prop_assert!(before > 0 || due.len() == 1);
            if let Some((_, one, at, last)) = due.first() {
                prop_assert_eq!((*one, *at), (kind, now));
                prop_assert_eq!(*last, sent == 2);
                mailed.push((kind, now));
            }
            let list = listed(&db, alice);
            for kind in SignInChange::ALL {
                let of = |list: &[(SignInChange, i64)]| -> Vec<i64> {
                    list.iter().filter(|one| one.0 == kind).map(|one| one.1).collect()
                };
                let newest: Vec<i64> = of(&made).into_iter().rev().take(5).collect();
                let shown = of(&list);
                prop_assert!(shown.starts_with(&newest));
                prop_assert!(shown.len() <= usize::try_from(KEPT_PER_KIND + MAILS_PER_KIND).unwrap());
            }
        }
    }
}
