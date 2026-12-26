//! Tests of [`crate::accounts`] for the review of login and accounts (#307): a login that races
//! a reset or a change, the origin of a reset link, and a promotion to admin.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "test code: the numbers are small test values and times, and an overflow would be a failed test"
)]

use proptest::prelude::*;
use stuffcloud_core::account::{Email, Identifier, Login};
use stuffcloud_core::second_factor::CHALLENGE_TTL_MS;
use stuffcloud_core::session::{Role, Timeouts, UserKind};
use stuffcloud_core::token::Token;

use super::*;
use crate::{NewSession, token_hash};

const T: Timeouts = Timeouts {
    idle_ms: 1_000_000,
    absolute_ms: 10_000_000,
};

/// The stored password of every account these tests register.
const FIRST: &str = "phc-of-alice";

const COOLDOWN: i64 = 300_000;

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("login.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

fn login(name: &str) -> Login {
    Login::parse(name).unwrap()
}

/// A person with the password [`FIRST`] and an address, as a registration makes it.
fn person(db: &Database, name: &str, role: Role) -> User {
    let address = Email::parse(&format!("{name}@example.com")).unwrap();
    match db
        .register(
            &NewAccount {
                login: &login(name),
                email: Some(&address),
                role,
                password_hash: FIRST,
            },
            None,
            100,
        )
        .unwrap()
    {
        Registration::Created(user) => user,
        _ => panic!("the account was not created"),
    }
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

/// The login's write after a check of `verified`.
fn complete(
    db: &Database,
    user_id: i64,
    token: u8,
    verified: &str,
    rehash: Option<&str>,
    now: i64,
) -> PasswordLogin {
    db.complete_password_login(
        &CheckedLogin {
            session: &new_session(user_id, token),
            challenge: &hash(token.wrapping_add(50)),
            verified,
            rehash,
            is_usable: &|_passkey| true,
        },
        &T,
        now,
    )
    .unwrap()
}

fn stored(db: &Database, user_id: i64) -> Option<String> {
    db.password_hash(user_id).unwrap()
}

fn used_at(db: &Database, user_id: i64) -> Option<i64> {
    db.lock()
        .unwrap()
        .query_row(
            "SELECT last_used_at FROM credentials WHERE user_id = ?1 AND kind = 'password'",
            [user_id],
            |row| row.get(0),
        )
        .unwrap()
}

fn actions(db: &Database) -> Vec<String> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .map(|entry| entry.action)
        .collect()
}

/// An active authenticator app for the account, written directly (what the login reads).
fn second_factor(db: &Database, user_id: i64, confirmed: bool) {
    let _ = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO credentials (user_id, kind, data, created_at, confirmed_at)
             VALUES (?1, 'totp', 'secret', 1, ?2)",
            params![user_id, confirmed.then_some(1_i64)],
        )
        .unwrap();
}

#[test]
fn a_login_records_the_use_and_a_new_hash() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    assert_eq!(used_at(&db, alice.id), None);
    match complete(&db, alice.id, 1, FIRST, None, 150) {
        PasswordLogin::Session(session) => {
            assert_eq!(session.user, alice);
            assert_eq!(session.created_at, 150);
            assert_eq!(session.csrf_hash, hash(101));
        }
        _ => panic!("the login started no session"),
    }
    assert_eq!(used_at(&db, alice.id), Some(150));
    assert_eq!(stored(&db, alice.id).as_deref(), Some(FIRST));
    // A hash made with other parameters is replaced by the new one.
    assert!(matches!(
        complete(&db, alice.id, 2, FIRST, Some("rehashed"), 160),
        PasswordLogin::Session(_)
    ));
    assert_eq!(stored(&db, alice.id).as_deref(), Some("rehashed"));
    assert_eq!(used_at(&db, alice.id), Some(160));
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    // No challenge was opened.
    assert_eq!(db.challenge_owner(&hash(51), 161).unwrap(), None);
    assert_eq!(db.challenge_owner(&hash(52), 161).unwrap(), None);
}

#[test]
fn a_login_of_an_account_with_a_second_factor_opens_a_challenge_instead() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    second_factor(&db, alice.id, true);
    assert_eq!(
        complete(&db, alice.id, 1, FIRST, Some("rehashed"), 150),
        PasswordLogin::Challenge {
            expires_at: 150 + CHALLENGE_TTL_MS,
            methods: SecondStepMethods {
                totp: true,
                passkey: false,
            },
        }
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    assert_eq!(db.challenge_owner(&hash(51), 151).unwrap(), Some(alice.id));
    // The use and the new hash are recorded all the same: the password was right.
    assert_eq!(used_at(&db, alice.id), Some(150));
    assert_eq!(stored(&db, alice.id).as_deref(), Some("rehashed"));
    // An authenticator that was never confirmed is no second factor.
    let bob = person(&db, "bob", Role::User);
    second_factor(&db, bob.id, false);
    assert!(matches!(
        complete(&db, bob.id, 2, FIRST, None, 150),
        PasswordLogin::Session(_)
    ));
    assert_eq!(db.challenge_owner(&hash(52), 151).unwrap(), None);
}

/// #43: whoever stops after the right password leaves a trace, with the password step itself and at most once
/// a minute for an account. A login without a second step has its session instead.
#[test]
fn a_right_password_before_the_second_step_leaves_a_trace() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let carol = person(&db, "carol", Role::User);
    second_factor(&db, alice.id, true);
    second_factor(&db, bob.id, true);
    let traces = |user: &User| {
        db.audit_log()
            .unwrap()
            .into_iter()
            .filter(|entry| {
                entry.action == "login.second_step_started" && entry.key == user.id.to_string()
            })
            .map(|entry| (entry.actor, entry.kind, entry.category))
            .collect::<Vec<_>>()
    };
    let at = 1_000_000;
    // A password that is no longer the right one leaves none.
    assert_eq!(
        complete(&db, alice.id, 1, "phc-of-before", None, at),
        PasswordLogin::PasswordChanged
    );
    assert_eq!(traces(&alice), []);
    for (token, now, rows) in [(2, at, 1), (3, at + 59_999, 1), (4, at + 60_000, 2)] {
        assert!(matches!(
            complete(&db, alice.id, token, FIRST, None, now),
            PasswordLogin::Challenge { .. }
        ));
        assert_eq!(traces(&alice).len(), rows, "{now}");
    }
    assert_eq!(
        traces(&alice)[0],
        (
            Some(actor(alice.id)),
            USER_KIND.to_owned(),
            "security".to_owned()
        )
    );
    // Each account has a minute of its own.
    let _challenge = complete(&db, bob.id, 5, FIRST, None, at + 60_000);
    assert_eq!(traces(&bob).len(), 1);
    assert!(matches!(
        complete(&db, carol.id, 6, FIRST, None, at),
        PasswordLogin::Session(_)
    ));
    assert_eq!(traces(&carol), []);
}

/// #43: the trace and the challenge are one write: when the challenge cannot be stored, there is neither.
#[test]
fn a_challenge_that_cannot_be_stored_leaves_no_trace() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    second_factor(&db, alice.id, true);
    let _taken = db.create_challenge(alice.id, &hash(51), 150).unwrap();
    let before = actions(&db);
    let failed = db.complete_password_login(
        &CheckedLogin {
            session: &new_session(alice.id, 1),
            challenge: &hash(51),
            verified: FIRST,
            rehash: None,
            is_usable: &|_passkey| true,
        },
        &T,
        150,
    );
    assert!(matches!(failed, Err(DbError::Sqlite(_))));
    assert_eq!(actions(&db), before);
}

/// #307: the login read the hash, a reset or a change committed while Argon2 ran, then the
/// login wrote. It starts nothing, and never writes a hash of the old password over the new one.
#[test]
fn a_login_that_checked_a_password_changed_since_starts_nothing() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ = db.set_password(alice.id, "changed", None, 200).unwrap();
    let before = actions(&db);
    for (token, rehash) in [(1, None), (2, Some("rehash-of-the-old-password"))] {
        assert_eq!(
            complete(&db, alice.id, token, FIRST, rehash, 210),
            PasswordLogin::PasswordChanged
        );
    }
    assert_eq!(stored(&db, alice.id).as_deref(), Some("changed"));
    assert_eq!(used_at(&db, alice.id), None);
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    assert_eq!(actions(&db), before, "nothing was written");
    // The same after a reset.
    let bob = person(&db, "bob", Role::User);
    let _ = db
        .issue_password_reset(&login("bob"), &hash(30), None, 900, 100)
        .unwrap();
    assert!(
        db.redeem_password_reset(&hash(30), "reset", false, 200)
            .unwrap()
            .is_some()
    );
    second_factor(&db, bob.id, true);
    assert_eq!(
        complete(&db, bob.id, 3, FIRST, Some("rehash"), 210),
        PasswordLogin::PasswordChanged
    );
    assert_eq!(stored(&db, bob.id).as_deref(), Some("reset"));
    assert_eq!(db.challenge_owner(&hash(53), 211).unwrap(), None);
    // With the stored hash the login works.
    assert!(matches!(
        complete(&db, alice.id, 4, "changed", None, 220),
        PasswordLogin::Session(_)
    ));
    // An account without a password matches nothing, not even an empty hash.
    let carol = db
        .create_user("carol", UserKind::Person, Role::User, None, 1)
        .unwrap();
    assert_eq!(
        complete(&db, carol.id, 5, "", None, 220),
        PasswordLogin::PasswordChanged
    );
    assert_eq!(db.session_count(carol.id).unwrap(), 0);
}

#[derive(Debug, Clone)]
enum Step {
    /// A reset or change stores a new password.
    Change,
    /// A login completes after checking one of the hashes the account ever had (picked by the
    /// number), with or without a new hash.
    Login(usize, bool),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        1 => Just(Step::Change),
        3 => (any::<usize>(), any::<bool>()).prop_map(|(pick, rehash)| Step::Login(pick, rehash)),
    ]
}

crate::tests::database_proptest! {
    #![cases(24)]

    /// #307: whatever the order of changes and logins, a login starts a session exactly when it
    /// checked the hash that is stored when it writes, and the stored hash is only ever one a
    /// change wrote or the rehash of a login that checked the stored hash.
    #[test]
    fn a_login_writes_only_for_the_password_it_checked(
        steps in proptest::collection::vec(step(), 1..24),
    ) {
        let (_dir, db) = db();
        let alice = person(&db, "alice", Role::User);
        let mut history = vec![FIRST.to_owned()];
        let mut current = FIRST.to_owned();
        let mut sessions = 0_usize;
        for (index, step) in steps.into_iter().enumerate() {
            let now = 1_000 + i64::try_from(index).unwrap();
            let token = u8::try_from(index).unwrap();
            match step {
                Step::Change => {
                    current = format!("change-{index}");
                    history.push(current.clone());
                    let _ = db.set_password(alice.id, &current, None, now).unwrap();
                    sessions = 0;
                }
                Step::Login(pick, rehash) => {
                    let verified = history[pick % history.len()].clone();
                    let new_hash = format!("rehash-{index}");
                    let outcome = complete(
                        &db,
                        alice.id,
                        token,
                        &verified,
                        rehash.then_some(new_hash.as_str()),
                        now,
                    );
                    if verified == current {
                        prop_assert!(
                            matches!(outcome, PasswordLogin::Session(_)),
                            "the login with the current password started no session"
                        );
                        sessions += 1;
                        if rehash {
                            current = new_hash;
                            history.push(current.clone());
                        }
                    } else {
                        prop_assert_eq!(outcome, PasswordLogin::PasswordChanged);
                    }
                }
            }
            prop_assert_eq!(stored(&db, alice.id), Some(current.clone()));
            prop_assert_eq!(db.session_count(alice.id).unwrap(), sessions);
        }
    }
}

// ---- where a reset link came from (#307) ----

/// A link an admin asked for through the API (one place for the call).
fn admin_link(db: &Database, target: &str, token: u8, admin: &User, now: i64) -> ResetIssue {
    db.issue_password_reset(
        &login(target),
        &hash(token),
        Some((admin.id, crate::auth::session_actor(admin.id).as_str())),
        now + 3_600_000,
        now,
    )
    .unwrap()
}

/// A link of the operator's command line.
fn operator_link(db: &Database, target: &str, token: u8, now: i64) -> ResetIssue {
    db.issue_password_reset(&login(target), &hash(token), None, now + 3_600_000, now)
        .unwrap()
}

/// A link the owner asked for by e-mail.
fn own_link(db: &Database, target: &str, token: u8, now: i64) -> MailedReset {
    db.issue_password_reset_for_mail(
        &Identifier::Login(login(target)),
        &hash(token),
        now + 3_600_000,
        now,
        COOLDOWN,
    )
    .unwrap()
}

fn origin_of(db: &Database, user_id: i64) -> Option<String> {
    db.lock()
        .unwrap()
        .query_row(
            "SELECT origin FROM password_resets WHERE user_id = ?1",
            [user_id],
            |row| row.get(0),
        )
        .optional()
        .unwrap()
}

#[test]
fn origins_have_stored_names_and_only_the_operator_reaches_an_admin() {
    for (origin, name) in [
        (ResetOrigin::Operator, "operator"),
        (ResetOrigin::Admin, "admin"),
        (ResetOrigin::SelfService, "self"),
    ] {
        assert_eq!(origin.as_str(), name);
        assert_eq!(ResetOrigin::parse(name).unwrap(), origin);
        assert!(origin.reaches(false), "{name}");
        assert_eq!(
            origin.reaches(true),
            origin == ResetOrigin::Operator,
            "{name}"
        );
    }
    for unknown in ["", "Operator", "cli", "self "] {
        assert!(matches!(
            ResetOrigin::parse(unknown),
            Err(DbError::Corrupt("unknown reset link origin"))
        ));
    }
}

#[test]
fn a_reset_link_records_its_origin() {
    let (_dir, db) = db();
    let admin = person(&db, "admin", Role::Admin);
    let alice = person(&db, "alice", Role::User);
    assert_eq!(origin_of(&db, alice.id), None);
    assert!(matches!(
        admin_link(&db, "alice", 1, &admin, 1_000),
        ResetIssue::Issued(_)
    ));
    assert_eq!(origin_of(&db, alice.id).as_deref(), Some("admin"));
    // Each new link replaces the row, its origin included.
    assert!(matches!(
        operator_link(&db, "alice", 2, 2_000),
        ResetIssue::Issued(_)
    ));
    assert_eq!(origin_of(&db, alice.id).as_deref(), Some("operator"));
    assert!(matches!(
        admin_link(&db, "alice", 3, &admin, 3_000),
        ResetIssue::Issued(_)
    ));
    assert_eq!(origin_of(&db, alice.id).as_deref(), Some("admin"));
    // Once the admin's link has expired, the owner may ask for one.
    let later = 3_000 + 3_600_000;
    assert!(matches!(
        own_link(&db, "alice", 4, later),
        MailedReset::Issued { .. }
    ));
    assert_eq!(origin_of(&db, alice.id).as_deref(), Some("self"));
    assert!(matches!(
        operator_link(&db, "alice", 5, later + 1),
        ResetIssue::Issued(_)
    ));
    assert_eq!(origin_of(&db, alice.id).as_deref(), Some("operator"));
    // The table refuses a name it does not know.
    assert!(
        db.lock()
            .unwrap()
            .execute(
                "UPDATE password_resets SET origin = 'cli' WHERE user_id = ?1",
                [alice.id],
            )
            .is_err()
    );
}

/// #307: the operator's link has no `created_by` either, so a request by anybody who names the
/// login replaced it once the cool-down was over. It is kept like an admin's.
#[test]
fn an_operators_link_is_never_voided_by_a_request() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    assert!(matches!(
        operator_link(&db, "alice", 1, 1_000_000),
        ResetIssue::Issued(_)
    ));
    // Long after the cool-down, but before the link expires: the link stays.
    assert_eq!(
        own_link(&db, "alice", 2, 1_000_000 + 10 * COOLDOWN),
        MailedReset::Cooldown
    );
    assert!(
        db.password_reset_target(&hash(1), 1_000_000 + 10 * COOLDOWN)
            .unwrap()
            .is_some()
    );
    assert_eq!(
        db.password_reset_target(&hash(2), 1_000_000 + 10 * COOLDOWN)
            .unwrap(),
        None
    );
    // The last millisecond it is valid it still stands; from its expiry on a request is mailed.
    let expiry = 1_000_000 + 3_600_000;
    assert_eq!(own_link(&db, "alice", 3, expiry - 1), MailedReset::Cooldown);
    assert!(matches!(
        own_link(&db, "alice", 4, expiry),
        MailedReset::Issued { .. }
    ));
    // The owner's own link is replaced by the owner's next request after the cool-down.
    assert!(matches!(
        own_link(&db, "alice", 5, expiry + COOLDOWN),
        MailedReset::Issued { .. }
    ));
    assert_eq!(
        db.password_reset_target(&hash(4), expiry + COOLDOWN)
            .unwrap(),
        None
    );
    assert_eq!(origin_of(&db, alice.id).as_deref(), Some("self"));
}

/// #307: a link issued while the account was a user must not reach it once it is an admin.
#[test]
fn a_promotion_to_admin_deletes_every_link_but_the_operators() {
    let (_dir, db) = db();
    let admin = person(&db, "admin", Role::Admin);
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let carol = person(&db, "carol", Role::User);
    let dave = person(&db, "dave", Role::User);
    let _ = admin_link(&db, "alice", 1, &admin, 1_000);
    let _ = operator_link(&db, "bob", 2, 1_000);
    let _ = own_link(&db, "carol", 3, 1_000);
    let _ = admin_link(&db, "dave", 4, &admin, 1_000);
    for user in [&alice, &bob, &carol] {
        let _ = db
            .set_role(user.id, Role::Admin, Some("user:1"), 2_000)
            .unwrap();
    }
    assert_eq!(origin_of(&db, alice.id), None);
    assert_eq!(origin_of(&db, carol.id), None);
    for token in [1, 3] {
        assert_eq!(db.password_reset_target(&hash(token), 2_001).unwrap(), None);
        assert_eq!(
            db.redeem_password_reset(&hash(token), "taken-over", false, 2_001)
                .unwrap(),
            None
        );
    }
    assert_eq!(stored(&db, alice.id).as_deref(), Some(FIRST));
    assert_eq!(stored(&db, carol.id).as_deref(), Some(FIRST));
    // The operator's link reaches an admin account.
    assert_eq!(origin_of(&db, bob.id).as_deref(), Some("operator"));
    assert!(
        db.redeem_password_reset(&hash(2), "by-the-operator", false, 2_001)
            .unwrap()
            .is_some()
    );
    // A promotion to moderator is no promotion to admin: the link stays.
    let _ = db
        .set_role(dave.id, Role::Moderator, Some("user:1"), 2_000)
        .unwrap();
    assert_eq!(origin_of(&db, dave.id).as_deref(), Some("admin"));
    assert!(db.password_reset_target(&hash(4), 2_001).unwrap().is_some());
}

/// #307, the second line: a link whose account is an admin by now, however it became one, is
/// redeemed only when the operator issued it.
#[test]
fn only_the_operators_link_is_redeemed_for_an_admin_account() {
    let (_dir, db) = db();
    let admin = person(&db, "admin", Role::Admin);
    let alice = person(&db, "alice", Role::User);
    let carol = person(&db, "carol", Role::User);
    let bob = person(&db, "bob", Role::User);
    let _ = admin_link(&db, "alice", 1, &admin, 1_000);
    let _ = own_link(&db, "carol", 2, 1_000);
    let _ = operator_link(&db, "bob", 3, 1_000);
    // The role is written behind the store's back, so the links stay.
    let _ = db
        .lock()
        .unwrap()
        .execute("UPDATE users SET role = 'admin' WHERE login <> 'admin'", [])
        .unwrap();
    for (token, user) in [(1, &alice), (2, &carol)] {
        assert_eq!(db.password_reset_target(&hash(token), 1_001).unwrap(), None);
        assert_eq!(
            db.redeem_password_reset(&hash(token), "taken-over", false, 1_001)
                .unwrap(),
            None
        );
        assert_eq!(stored(&db, user.id).as_deref(), Some(FIRST));
        assert!(origin_of(&db, user.id).is_some(), "nothing was deleted");
    }
    assert_eq!(
        db.password_reset_target(&hash(3), 1_001)
            .unwrap()
            .unwrap()
            .user
            .id,
        bob.id
    );
    // Back to a user, the admin's link works again.
    let _ = db
        .lock()
        .unwrap()
        .execute("UPDATE users SET role = 'user' WHERE id = ?1", [alice.id])
        .unwrap();
    assert_eq!(
        db.redeem_password_reset(&hash(1), "reset", false, 1_001)
            .unwrap()
            .map(|user| user.id),
        Some(alice.id)
    );
}
