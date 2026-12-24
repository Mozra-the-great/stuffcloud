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

/// The due ones, each marked as an attempt that starts now, as the mailer does it.
fn begun(db: &Database, round: Round, limit: usize, now: i64) -> Vec<DueNotice> {
    let due = db.due_notices(round, limit, now).unwrap();
    for one in &due {
        assert!(db.begin_notice(one, now).unwrap());
    }
    due
}

/// The due ones as (account, kind, time, last), each delivered at once.
fn taken(db: &Database, limit: usize, now: i64) -> Vec<(i64, SignInChange, i64, bool)> {
    begun(db, Round::First, limit, now)
        .into_iter()
        .inspect(|one| {
            assert_eq!(one.failures, 0);
            db.finish_notice(one.id, None).unwrap();
        })
        .map(|one| (one.user_id, one.change.kind, one.change.at, one.last))
        .collect()
}

#[test]
fn a_new_account_has_no_change_and_no_mail() {
    let (_dir, db, alice) = database();
    assert_eq!(listed(&db, alice), []);
    assert_eq!(taken(&db, 10, NOW), []);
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
        taken(&db, 100, NOW + 11),
        [
            (alice, SignInChange::TotpOn, NOW, false),
            (bob, SignInChange::TotpOn, NOW + 11, false),
            (alice, SignInChange::TotpOn, NOW + 1, false),
            (alice, SignInChange::TotpOn, NOW + 2, true),
            (alice, SignInChange::PasskeyAdded, NOW + 10, false),
        ]
    );
    // The mailed ones are still counted, although five newer ones are there, and taking them
    // changes nothing about that.
    note(&db, alice, SignInChange::TotpOn, NOW + MAIL_WINDOW_MS - 1);
    assert_eq!(taken(&db, 100, NOW + MAIL_WINDOW_MS - 1), []);
    // An hour after the first one there is room for one, and it is again the last.
    note(&db, alice, SignInChange::TotpOn, NOW + MAIL_WINDOW_MS);
    let at = NOW + MAIL_WINDOW_MS;
    assert_eq!(
        taken(&db, 100, at),
        [(alice, SignInChange::TotpOn, at, true)]
    );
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
    assert_eq!(taken(&db, 10, NOW + 10 * MAIL_WINDOW_MS).len(), 3);
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    assert_eq!(
        taken(&db, 10, NOW),
        [(alice, SignInChange::PasskeyAdded, NOW, false)]
    );
    // One made in the very same millisecond counts.
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    assert!(taken(&db, 10, NOW).last().unwrap().3);
}

#[test]
fn each_is_taken_once_oldest_first_and_no_more_than_asked_for() {
    let (_dir, db, alice) = database();
    for (n, kind) in (0_i64..).zip(SignInChange::ALL) {
        note(&db, alice, kind, NOW + n);
    }
    assert_eq!(taken(&db, 0, NOW + 20), []);
    let first = taken(&db, 3, NOW + 20);
    let kinds: Vec<SignInChange> = first.iter().map(|one| one.1).collect();
    assert_eq!(kinds, SignInChange::ALL[..3]);
    let rest: Vec<SignInChange> = taken(&db, 100, NOW + 20).iter().map(|one| one.1).collect();
    assert_eq!(rest, SignInChange::ALL[3..]);
    assert_eq!(taken(&db, 100, NOW + 20), []);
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
    assert_eq!(taken(&db, 10, NOW), []);
}

/// #445: after a step back to an older release, one row of a newer kind stopped the mails of all accounts, and
/// the list of its own.
#[test]
fn an_unknown_kind_is_left_out_and_stops_nobody() {
    let (_dir, db, alice) = database();
    let bob = person(&db, "bob");
    // It is the oldest row, so it would have the first turn of all.
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO sign_in_changes (user_id, kind, at, mail) VALUES (?1, 'x', ?2, 1)",
            params![alice, NOW],
        )
        .unwrap();
    assert_eq!(listed(&db, alice), []);
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    note(&db, bob, SignInChange::TotpOn, NOW);
    assert_eq!(listed(&db, alice), [(SignInChange::PasskeyAdded, NOW)]);
    // It takes no place, neither among all nor among those of its account.
    for (limit, expected) in [
        (1, vec![alice]),
        (2, vec![alice, bob]),
        (9, vec![alice, bob]),
    ] {
        let due = db.due_notices(Round::First, limit, NOW).unwrap();
        assert_eq!(users(&due), expected, "{limit}");
    }
}

#[test]
fn a_token_of_a_service_account_is_untold_until_its_mail_is_done() {
    let (_dir, db, alice) = database();
    let bob = person(&db, "bob");
    let untold = |user_id| service_token_untold(&db.lock().unwrap(), user_id).unwrap();
    for (n, kind) in (0_i64..).zip([
        SignInChange::ServiceTokenCreated,
        SignInChange::ServiceTokenChanged,
    ]) {
        let now = NOW + n;
        note(&db, alice, SignInChange::ApiTokenCreated, now);
        assert!(!untold(alice), "{kind}");
        note(&db, alice, kind, now);
        assert!(untold(alice), "{kind}");
        assert!(!untold(bob), "{kind}");
        // Bounded: a mail that is never done has to fail here, not to keep the test going (#372).
        for _ in 0..9 {
            for one in db.due_notices(Round::First, 9, now).unwrap() {
                db.finish_notice(one.id, None).unwrap();
            }
        }
        assert_eq!(db.due_notices(Round::First, 9, now).unwrap(), []);
        assert!(!untold(alice), "{kind}");
    }
}

fn users(due: &[DueNotice]) -> Vec<i64> {
    due.iter().map(|one| one.user_id).collect()
}

#[test]
fn a_mail_that_failed_waits_here_until_its_next_attempt() {
    let (_dir, db, alice) = database();
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    let take = |round, now| begun(&db, round, 10, now);
    assert_eq!(take(Round::Again, NOW), []);
    let first = take(Round::First, NOW).remove(0);
    assert_eq!((first.user_id, first.failures), (alice, 0));
    // Taken: nobody else makes the same attempt meanwhile.
    assert_eq!(take(Round::First, NOW + NOTICE_ATTEMPT_MS - 1), []);
    db.finish_notice(first.id, Some(NOW + 15_000)).unwrap();
    for round in [Round::First, Round::Again] {
        assert_eq!(take(round, NOW + 14_999), []);
    }
    assert_eq!(take(Round::First, NOW + 15_000), []);
    let again = take(Round::Again, NOW + 15_000).remove(0);
    assert_eq!(
        again,
        DueNotice {
            failures: 1,
            ..first
        }
    );
    db.finish_notice(again.id, Some(NOW + 60_000)).unwrap();
    assert_eq!(take(Round::Again, NOW + 60_000).remove(0).failures, 2);
    db.finish_notice(again.id, None).unwrap();
    for round in [Round::First, Round::Again] {
        assert_eq!(take(round, NOW + 3_000_000), []);
    }
    assert_eq!(listed(&db, alice), [(SignInChange::PasskeyAdded, NOW)]);
}

#[test]
fn an_attempt_nobody_finished_is_made_again() {
    let (_dir, db, alice) = database();
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    let first = begun(&db, Round::First, 10, NOW);
    let later = NOW + NOTICE_ATTEMPT_MS;
    assert_eq!(begun(&db, Round::First, 10, later), first);
}

/// #430: a mail waits for its place unmarked, however long that takes, and only one of those that read the
/// change makes the attempt.
#[test]
fn a_change_is_marked_when_its_attempt_starts() {
    let (_dir, db, alice) = database();
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    let read = |round, now| db.due_notices(round, 10, now).unwrap();
    let first = read(Round::First, NOW).remove(0);
    let start = NOW + NOTICE_ATTEMPT_MS + 1;
    assert_eq!(read(Round::First, start), [first]);
    assert!(db.begin_notice(&first, start).unwrap());
    assert_eq!(read(Round::First, start), []);
    for now in [start, start + NOTICE_ATTEMPT_MS - 1] {
        assert!(!db.begin_notice(&first, now).unwrap(), "{now}");
    }
    // Somebody who read it before that attempt failed does not make the next one as a first one.
    db.finish_notice(first.id, Some(start + 5)).unwrap();
    assert!(!db.begin_notice(&first, start + 5).unwrap());
    let again = read(Round::Again, start + 5).remove(0);
    assert!(!db.begin_notice(&again, start + 4).unwrap());
    assert!(db.begin_notice(&again, start + 5).unwrap());
    db.finish_notice(again.id, None).unwrap();
    assert!(
        !db.begin_notice(&again, start + NOTICE_ATTEMPT_MS + 5)
            .unwrap()
    );
}

#[test]
fn a_change_is_mailed_for_an_hour() {
    let (_dir, db, alice) = database();
    note(&db, alice, SignInChange::PasskeyAdded, NOW);
    note(&db, alice, SignInChange::TotpOff, NOW + 1);
    let now = NOW + NOTICE_MAX_AGE_MS;
    let old = db.due_notices(Round::First, 1, now - 1).unwrap().remove(0);
    assert_eq!(db.expire_notices(now - 1).unwrap(), 0);
    assert!(!db.begin_notice(&old, now).unwrap());
    assert_eq!(
        taken(&db, 10, now),
        [(alice, SignInChange::TotpOff, NOW + 1, false)]
    );
    // It is over for good, whatever the clock says later, and it is counted once.
    assert_eq!(db.expire_notices(now).unwrap(), 1);
    assert_eq!(db.expire_notices(now + 1).unwrap(), 0);
    assert_eq!(taken(&db, 10, NOW), []);
    // Also those that wait for a retry or whose attempt nobody finished.
    note(&db, alice, SignInChange::TotpOn, NOW);
    note(&db, alice, SignInChange::PasswordReset, NOW);
    let due = begun(&db, Round::First, 2, NOW);
    db.finish_notice(due[0].id, Some(i64::MAX)).unwrap();
    assert_eq!(db.expire_notices(now).unwrap(), 2);
    assert_eq!(taken(&db, 10, NOW + NOTICE_ATTEMPT_MS), []);
}

/// #415: an account with many changes does not delay the one of somebody else, neither a first attempt
/// nor a retry.
#[test]
fn the_accounts_take_turns() {
    let (_dir, db, alice) = database();
    let (bob, carol) = (person(&db, "bob"), person(&db, "carol"));
    for kind in SignInChange::ALL {
        note(&db, alice, kind, NOW);
    }
    note(&db, bob, SignInChange::TotpOn, NOW);
    note(&db, bob, SignInChange::TotpOff, NOW);
    note(&db, carol, SignInChange::TotpOn, NOW);
    let due = begun(&db, Round::First, 4, NOW);
    assert_eq!(users(&due), [alice, bob, carol, alice]);
    for one in &due {
        db.finish_notice(one.id, Some(NOW + 5)).unwrap();
    }
    let rest = begun(&db, Round::First, 3, NOW + 5);
    assert_eq!(users(&rest), [alice, bob, alice]);
    let again = begun(&db, Round::Again, 3, NOW + 5);
    assert_eq!(users(&again), [alice, bob, carol]);
}

crate::tests::database_proptest! {
    #![cases(64)]

    /// Whatever one account does, in whatever order: each kind has at most three mails in any hour, the
    /// first change of a kind in an hour is always mailed, the newest five of a kind are listed, and
    /// the rows of an account stay few.
    #[test]
    fn no_order_of_changes_swallows_a_mail_or_floods_the_owner(
        steps in proptest::collection::vec((0_usize..SignInChange::ALL.len(), 0_i64..=MAIL_WINDOW_MS / 2), 1..60),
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
            let due = taken(&db, 10, now);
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
