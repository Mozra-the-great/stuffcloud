//! Tests of [`crate::accounts`].

use stuffcloud_core::account::{Email, Identifier, Login};
use stuffcloud_core::session::{Role, Timeouts, UserKind};
use stuffcloud_core::token::Token;

use super::*;
use crate::auth::{session_actor, token_actor};
use crate::{BootstrapOutcome, NewSession, SessionLookup, token_hash};

const T: Timeouts = Timeouts {
    idle_ms: 1_000_000,
    absolute_ms: 10_000_000,
};

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("accounts.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

fn login(name: &str) -> Login {
    Login::parse(name).unwrap()
}

fn email(text: &str) -> Email {
    Email::parse(text).unwrap()
}

fn register(
    db: &Database,
    name: &str,
    address: &str,
    invitation: Option<&TokenHash>,
) -> Registration {
    let login = login(name);
    let email = email(address);
    db.register(
        &NewAccount {
            login: &login,
            email: Some(&email),
            role: Role::User,
            password_hash: "phc-of-alice",
        },
        invitation,
        100,
    )
    .unwrap()
}

fn created(registration: Registration) -> User {
    match registration {
        Registration::Created(user) => user,
        other => panic!("{other:?}"),
    }
}

fn actions(db: &Database) -> Vec<(Option<String>, String, String, String)> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .map(|entry| (entry.actor, entry.action, entry.kind, entry.key))
        .collect()
}

fn session(db: &Database, user_id: i64, token: u8) -> i64 {
    db.create_session(
        &NewSession {
            user_id,
            token_hash: hash(token),
            csrf_hash: hash(token.wrapping_add(100)),
            replaces: None,
            max_per_user: None,
        },
        &T,
        100,
    )
    .unwrap()
    .id
}

#[test]
fn registration_creates_an_account_with_its_password() {
    let (_dir, db) = db();
    let alice = created(register(&db, "alice", "Alice@Example.com", None));
    assert_eq!(alice.login, "alice");
    assert_eq!(alice.kind, UserKind::Person);
    assert_eq!(alice.role, Role::User);
    assert_eq!(alice.created_at, 100);
    let by_login = db
        .password_record(&Identifier::Login(login("alice")))
        .unwrap()
        .unwrap();
    assert_eq!(by_login.user, alice);
    assert_eq!(by_login.hash.as_deref(), Some("phc-of-alice"));
    let by_email = db
        .password_record(&Identifier::Email(email("ALICE@example.com")))
        .unwrap()
        .unwrap();
    assert_eq!(by_email, by_login);
    assert_eq!(
        db.password_record(&Identifier::Login(login("bob")))
            .unwrap(),
        None
    );
    assert_eq!(
        db.user_by_login(&login("alice")).unwrap(),
        Some(alice.clone())
    );
    assert_eq!(db.user_by_login(&login("bob")).unwrap(), None);
    let profile = db.profile(alice.id).unwrap().unwrap();
    assert_eq!(profile.email.as_deref(), Some("alice@example.com"));
    assert!(profile.has_password);
    assert_eq!(db.profile(alice.id + 1).unwrap(), None);
    // The audit row names the account by id only.
    let id = alice.id.to_string();
    assert_eq!(
        actions(&db),
        [(
            Some(format!("user:{id}")),
            "user.created".to_owned(),
            "user".to_owned(),
            id
        )]
    );
    for row in actions(&db) {
        assert!(!format!("{row:?}").contains("alice"));
    }
}

#[test]
fn taken_logins_and_addresses_are_refused() {
    let (_dir, db) = db();
    let _alice = created(register(&db, "alice", "alice@example.com", None));
    assert_eq!(
        register(&db, "alice", "other@example.com", None),
        Registration::LoginTaken
    );
    assert_eq!(
        register(&db, "alice2", "ALICE@example.com", None),
        Registration::EmailTaken
    );
    let login = login("carol");
    assert!(matches!(
        db.register(
            &NewAccount {
                login: &login,
                email: None,
                role: Role::Admin,
                password_hash: "x",
            },
            None,
            1,
        )
        .unwrap(),
        Registration::Created(User {
            role: Role::Admin,
            ..
        })
    ));
    let profile = db
        .profile(db.user_by_login(&login).unwrap().unwrap().id)
        .unwrap()
        .unwrap();
    assert_eq!(profile.email, None);
}

#[test]
fn accounts_without_a_password_have_none() {
    let (_dir, db) = db();
    let robot = db
        .create_user("robot", UserKind::Service, Role::Admin, None, 1)
        .unwrap();
    let record = db
        .password_record(&Identifier::Login(login("robot")))
        .unwrap()
        .unwrap();
    assert_eq!(record.user, robot);
    assert_eq!(record.hash, None);
    assert!(!db.profile(robot.id).unwrap().unwrap().has_password);
}

#[test]
fn invitations_are_single_use_and_expire() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let invitation = match db
        .create_invitation(
            &hash(1),
            None,
            Some((admin.id, &session_actor(admin.id))),
            200,
            50,
        )
        .unwrap()
    {
        InvitationOutcome::Created(invitation) => invitation,
        InvitationOutcome::TooMany => panic!("too many"),
    };
    assert_eq!(
        invitation,
        Invitation {
            id: invitation.id,
            email: None,
            created_at: 50,
            expires_at: 200,
            created_by: Some("admin".to_owned()),
            actor: Some(session_actor(admin.id)),
        }
    );
    assert_eq!(
        db.pending_invitations(199).unwrap(),
        std::slice::from_ref(&invitation)
    );
    assert_eq!(db.pending_invitations(200).unwrap(), []);
    assert_eq!(
        register(&db, "alice", "alice@example.com", Some(&hash(9))),
        Registration::InvitationInvalid
    );
    let alice = created(register(&db, "alice", "alice@example.com", Some(&hash(1))));
    assert_eq!(db.pending_invitations(100).unwrap(), []);
    assert_eq!(
        register(&db, "bob", "bob@example.com", Some(&hash(1))),
        Registration::InvitationInvalid
    );
    let used = actions(&db)
        .into_iter()
        .find(|row| row.1 == "invitation.used")
        .unwrap();
    assert_eq!(
        used,
        (
            Some(format!("user:{}", alice.id)),
            "invitation.used".to_owned(),
            "invitation".to_owned(),
            invitation.id.to_string()
        )
    );
    // Expired: refused at its expiry, valid one millisecond before.
    let _ = db
        .create_invitation(
            &hash(2),
            None,
            Some((admin.id, &session_actor(admin.id))),
            100,
            50,
        )
        .unwrap();
    assert_eq!(
        register(&db, "bob", "bob@example.com", Some(&hash(2))),
        Registration::InvitationInvalid
    );
    let _ = db
        .create_invitation(
            &hash(3),
            None,
            Some((admin.id, &session_actor(admin.id))),
            101,
            50,
        )
        .unwrap();
    assert!(matches!(
        register(&db, "bob", "bob@example.com", Some(&hash(3))),
        Registration::Created(_)
    ));
}

#[test]
fn an_invitation_for_an_address_checks_it_before_anything_else() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let _alice = created(register(&db, "alice", "alice@example.com", None));
    let bound = email("Bob@Example.com");
    let _ = db
        .create_invitation(
            &hash(1),
            Some(&bound),
            Some((admin.id, &session_actor(admin.id))),
            1000,
            50,
        )
        .unwrap();
    assert_eq!(
        db.pending_invitations(60).unwrap()[0].email.as_deref(),
        Some("bob@example.com")
    );
    // The login is taken, but the wrong address is reported first: nothing about other
    // accounts is learnt from an invitation for someone else.
    assert_eq!(
        register(&db, "alice", "carol@example.com", Some(&hash(1))),
        Registration::InvitationForAnotherEmail
    );
    assert_eq!(
        register(&db, "alice", "bob@example.com", Some(&hash(1))),
        Registration::LoginTaken
    );
    // A refused registration does not use the invitation up.
    assert_eq!(db.pending_invitations(60).unwrap().len(), 1);
    assert!(matches!(
        register(&db, "bob", "BOB@example.com", Some(&hash(1))),
        Registration::Created(_)
    ));
}

#[test]
fn invitations_can_be_revoked_and_are_capped() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let InvitationOutcome::Created(first) = db
        .create_invitation(
            &hash(1),
            None,
            Some((admin.id, &session_actor(admin.id))),
            500,
            10,
        )
        .unwrap()
    else {
        panic!("not created");
    };
    let revoked = |db: &Database| -> Vec<(i64, String)> {
        db.audit_log()
            .unwrap()
            .into_iter()
            .filter(|entry| entry.action == "invitation.revoked")
            .map(|entry| (entry.at, entry.key))
            .collect()
    };
    assert!(
        db.revoke_invitation(first.id, Some(&session_actor(admin.id)), 20)
            .unwrap()
    );
    assert_eq!(revoked(&db), vec![(20, first.id.to_string())]);
    // Revoking it again changes nothing and leaves no second entry.
    assert!(
        !db.revoke_invitation(first.id, Some(&session_actor(admin.id)), 21)
            .unwrap()
    );
    assert_eq!(revoked(&db), vec![(20, first.id.to_string())]);
    let rows: Vec<String> = actions(&db).into_iter().map(|row| row.1).collect();
    assert!(rows.contains(&"invitation.created".to_owned()));
    for index in 0..MAX_PENDING_INVITATIONS {
        let mut bytes = [0_u8; 32];
        bytes[..8].copy_from_slice(&u64::try_from(index).unwrap().to_le_bytes());
        bytes[31] = 0xee;
        let outcome = db
            .create_invitation(
                &token_hash(&Token::from_bytes(bytes)),
                None,
                Some((admin.id, &session_actor(admin.id))),
                500,
                30,
            )
            .unwrap();
        assert!(matches!(outcome, InvitationOutcome::Created(_)), "{index}");
    }
    assert_eq!(
        db.create_invitation(
            &hash(2),
            None,
            Some((admin.id, &session_actor(admin.id))),
            500,
            40
        )
        .unwrap(),
        InvitationOutcome::TooMany
    );
    // Expired ones do not count.
    assert!(matches!(
        db.create_invitation(
            &hash(2),
            None,
            Some((admin.id, &session_actor(admin.id))),
            900,
            500
        )
        .unwrap(),
        InvitationOutcome::Created(_)
    ));
}

/// The operator's invitation names nobody; the list says who made the others, and with which
/// credential, without reading the audit log (#399).
#[test]
fn the_list_says_who_made_an_invitation() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let as_token = token_actor(admin.id, 7);
    let mut made = Vec::new();
    for (byte, by) in [(1, None), (2, Some((admin.id, as_token.as_str())))] {
        match db
            .create_invitation(&hash(byte), None, by, 500, 10)
            .unwrap()
        {
            InvitationOutcome::Created(invitation) => made.push(invitation),
            InvitationOutcome::TooMany => panic!("too many"),
        }
    }
    let makers: Vec<(Option<&str>, Option<&str>)> = made
        .iter()
        .map(|one| (one.created_by.as_deref(), one.actor.as_deref()))
        .collect();
    assert_eq!(
        makers,
        [(None, None), (Some("admin"), Some(as_token.as_str()))]
    );
    assert_eq!(db.pending_invitations(20).unwrap(), made);
    assert!(db.revoke_invitation(made[0].id, None, 30).unwrap());
    let rows: Vec<(Option<String>, String)> = actions(&db)
        .into_iter()
        .filter(|row| row.2 == "invitation" && row.3 == made[0].id.to_string())
        .map(|row| (row.0, row.1))
        .collect();
    assert_eq!(
        rows,
        [
            (None, "invitation.created".to_owned()),
            (None, "invitation.revoked".to_owned())
        ]
    );
    let conn = db.lock().unwrap();
    let mut explain = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {PENDING_INVITATIONS}"))
        .unwrap();
    let plan: Vec<String> = explain
        .query_map([20, 60_020], |row| row.get(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(
        plan.contains(&"SEARCH a USING INDEX audit_log_invitation_creators (key=?)".to_owned()),
        "{plan:?}"
    );
}

#[test]
fn passwords_change_and_other_sessions_end() {
    let (_dir, db) = db();
    let alice = created(register(&db, "alice", "alice@example.com", None));
    let kept = session(&db, alice.id, 1);
    let _other = session(&db, alice.id, 2);
    assert_eq!(
        db.set_password(alice.id, "new-phc", Some(kept), 200)
            .unwrap(),
        1
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert!(matches!(
        db.find_session(&hash(1), &T, 201).unwrap(),
        SessionLookup::Active(_)
    ));
    let record = db
        .password_record(&Identifier::Login(login("alice")))
        .unwrap()
        .unwrap();
    assert_eq!(record.hash.as_deref(), Some("new-phc"));
    let tail: Vec<String> = actions(&db)
        .into_iter()
        .rev()
        .take(2)
        .map(|row| row.1)
        .collect();
    assert_eq!(
        tail,
        ["session.ended_by_password_change", "password.changed"]
    );
    // Without a session to keep, every session ends; no sessions, no audit row for them.
    assert_eq!(db.set_password(alice.id, "third", None, 300).unwrap(), 1);
    assert_eq!(db.set_password(alice.id, "fourth", None, 301).unwrap(), 0);
    assert_eq!(
        actions(&db).last().unwrap().1,
        "password.changed".to_owned()
    );
    assert!(matches!(
        db.set_password(alice.id + 7, "x", None, 1),
        Err(DbError::UnknownUser(_))
    ));
    // An account without a password gets one.
    let bob = db
        .create_user("bob", UserKind::Person, Role::User, None, 1)
        .unwrap();
    assert_eq!(db.set_password(bob.id, "bob-phc", None, 5).unwrap(), 0);
    assert!(db.profile(bob.id).unwrap().unwrap().has_password);
}

#[test]
fn reset_tokens_are_single_use_short_lived_and_end_every_session() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let alice = created(register(&db, "alice", "alice@example.com", None));
    let _s1 = session(&db, alice.id, 1);
    let _s2 = session(&db, alice.id, 2);
    assert_eq!(
        db.issue_password_reset(
            &login("alice"),
            &hash(10),
            Some((admin.id, session_actor(admin.id).as_str())),
            500,
            100
        )
        .unwrap(),
        ResetIssue::Issued(alice.clone())
    );
    // A second reset replaces the first.
    assert_eq!(
        db.issue_password_reset(&login("alice"), &hash(11), None, 600, 110)
            .unwrap(),
        ResetIssue::Issued(alice.clone())
    );
    assert_eq!(db.password_reset_target(&hash(10), 120).unwrap(), None);
    let target = db.password_reset_target(&hash(11), 599).unwrap().unwrap();
    assert_eq!(target.user, alice);
    assert_eq!(target.email.as_deref(), Some("alice@example.com"));
    assert_eq!(db.password_reset_target(&hash(11), 600).unwrap(), None);
    assert_eq!(
        db.redeem_password_reset(&hash(10), "x", false, 120)
            .unwrap(),
        None
    );
    assert_eq!(
        db.redeem_password_reset(&hash(11), "x", false, 600)
            .unwrap(),
        None
    );
    assert_eq!(
        db.redeem_password_reset(&hash(11), "reset-phc", false, 599)
            .unwrap(),
        Some(alice.clone())
    );
    assert_eq!(
        db.redeem_password_reset(&hash(11), "again", false, 599)
            .unwrap(),
        None
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    assert_eq!(
        db.password_record(&Identifier::Login(login("alice")))
            .unwrap()
            .unwrap()
            .hash
            .as_deref(),
        Some("reset-phc")
    );
    let rows = actions(&db);
    let issued: Vec<Option<String>> = rows
        .iter()
        .filter(|row| row.1 == "password.reset_issued")
        .map(|row| row.0.clone())
        .collect();
    assert_eq!(issued, [Some(format!("user:{}/session", admin.id)), None]);
    let tail: Vec<&str> = rows
        .iter()
        .rev()
        .take(2)
        .map(|row| row.1.as_str())
        .collect();
    assert_eq!(tail, ["session.ended_by_password_reset", "password.reset"]);
    assert_eq!(
        db.issue_password_reset(&login("nobody"), &hash(12), None, 900, 100)
            .unwrap(),
        ResetIssue::UnknownUser
    );
    let _robot = db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    assert_eq!(
        db.issue_password_reset(&login("robot"), &hash(12), None, 900, 100)
            .unwrap(),
        ResetIssue::ServiceAccount
    );
}

#[test]
fn only_the_command_line_issues_reset_links_for_admins() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let other = db
        .create_user("other", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    for target in ["admin", "other"] {
        assert_eq!(
            db.issue_password_reset(
                &login(target),
                &hash(20),
                Some((admin.id, "user:1/session")),
                900,
                100
            )
            .unwrap(),
            ResetIssue::AdminAccount,
            "{target}"
        );
    }
    // Nothing was stored or audited for the refused ones.
    assert_eq!(db.password_reset_target(&hash(20), 101).unwrap(), None);
    assert!(
        !actions(&db)
            .iter()
            .any(|row| row.1 == "password.reset_issued")
    );
    assert_eq!(
        db.issue_password_reset(&login("other"), &hash(21), None, 900, 100)
            .unwrap(),
        ResetIssue::Issued(other)
    );
}

#[test]
fn a_password_change_deletes_the_open_reset_token() {
    let (_dir, db) = db();
    let alice = created(register(&db, "alice", "alice@example.com", None));
    let bob = created(register(&db, "bob", "bob@example.com", None));
    for (user, token) in [("alice", 30), ("bob", 31)] {
        let _ = db
            .issue_password_reset(&login(user), &hash(token), None, 900, 100)
            .unwrap();
    }
    let _ended = db.set_password(alice.id, "changed", None, 200).unwrap();
    assert_eq!(db.password_reset_target(&hash(30), 201).unwrap(), None);
    assert_eq!(
        db.redeem_password_reset(&hash(30), "undo", false, 201)
            .unwrap(),
        None
    );
    // Another account's link is untouched.
    assert_eq!(
        db.password_reset_target(&hash(31), 201)
            .unwrap()
            .unwrap()
            .user,
        bob
    );
}

#[test]
fn expired_tokens_are_purged() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let _ = db
        .create_invitation(
            &hash(1),
            None,
            Some((admin.id, &session_actor(admin.id))),
            100,
            1,
        )
        .unwrap();
    let _ = db
        .create_invitation(
            &hash(2),
            None,
            Some((admin.id, &session_actor(admin.id))),
            101,
            1,
        )
        .unwrap();
    let _ = db
        .issue_password_reset(&login("admin"), &hash(3), None, 100, 1)
        .unwrap();
    assert_eq!(db.purge_expired_tokens(99).unwrap(), 0);
    assert_eq!(db.purge_expired_tokens(100).unwrap(), 2);
    assert_eq!(db.pending_invitations(100).unwrap().len(), 1);
    assert_eq!(db.purge_expired_tokens(101).unwrap(), 1);
}

/// #43: what was made while the clock ran ahead would work for longer by as much. More than a minute
/// ahead it is over, counts for nothing, and the purge takes it, so that it does not work again later.
#[test]
fn links_and_invitations_from_the_future_are_over() {
    let made_at = 50_000_000;
    let ends = made_at + 3_600_000;
    for (now, works) in [(made_at - 60_000, true), (made_at - 60_001, false)] {
        let (_dir, db) = db();
        let alice = created(register(&db, "alice", "alice@example.com", None));
        let by = Some((alice.id, "user:1/session"));
        let _made = db
            .create_invitation(&hash(1), None, by, ends, made_at)
            .unwrap();
        let _made = db
            .issue_password_reset(&login("alice"), &hash(2), None, ends, made_at)
            .unwrap();
        assert_eq!(
            db.pending_invitations(now).unwrap().len(),
            usize::from(works)
        );
        assert_eq!(
            db.password_reset_target(&hash(2), now).unwrap().is_some(),
            works
        );
        let live = crate::admin_accounts::live_links(&db.lock().unwrap(), now).unwrap();
        assert_eq!(live, (usize::from(works), usize::from(works)));
        let shown = db
            .export_account(
                alice.id,
                &crate::WriteContext {
                    actor: None,
                    now,
                    dry_run: true,
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(shown.invitations.len(), usize::from(works));
        assert_eq!(shown.reset_link.is_some(), works);
        if !works {
            assert_eq!(
                db.redeem_password_reset(&hash(2), "new", false, now)
                    .unwrap(),
                None
            );
            let refused = db
                .register(
                    &NewAccount {
                        login: &login("bob"),
                        email: None,
                        role: Role::User,
                        password_hash: "phc",
                    },
                    Some(&hash(1)),
                    now,
                )
                .unwrap();
            assert_eq!(refused, Registration::InvitationInvalid);
        }
        assert_eq!(
            db.purge_expired_tokens(now).unwrap(),
            if works { 0 } else { 2 }
        );
        assert_eq!(
            db.password_reset_target(&hash(2), made_at)
                .unwrap()
                .is_some(),
            works
        );
        assert_eq!(
            db.pending_invitations(made_at).unwrap().len(),
            usize::from(works)
        );
    }
}

/// #43: invitations from the future do not use up the number that may be pending.
#[test]
fn invitations_from_the_future_leave_room_for_new_ones() {
    let (_dir, db) = db();
    let _filled = db
        .lock()
        .unwrap()
        .execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
             INSERT INTO invitations (token_hash, created_at, expires_at)
             SELECT randomblob(32), 1000000, 9000000 FROM n",
            [],
        )
        .unwrap();
    let invite = |token: u8, now: i64| {
        db.create_invitation(&hash(token), None, None, 9_000_000, now)
            .unwrap()
    };
    assert_eq!(invite(1, 940_000), InvitationOutcome::TooMany);
    assert!(matches!(invite(2, 939_999), InvitationOutcome::Created(_)));
}

/// #43: the mails and links of a clock that ran ahead kept the next reset mail back until it had caught up.
#[test]
fn a_reset_from_the_future_holds_no_mail_back() {
    let ahead = 50_000_000;
    let who = Identifier::Login(login("alice"));
    // One mail: the cool-down. Three: the most of an hour. An operator's link: it is not replaced.
    for sent in [1_u8, 3, 0] {
        for (back, is_sent) in [(60_000, false), (60_001, true)] {
            let (_dir, db) = db();
            let _alice = created(register(&db, "alice", "alice@example.com", None));
            let mut last = ahead;
            for number in 0..sent {
                last = ahead + i64::from(number) * COOLDOWN;
                assert!(matches!(
                    mailed(&db, &who, 10 + number, last),
                    MailedReset::Issued { .. }
                ));
            }
            if sent == 3 {
                // Only the count of the hour is left to hold it back.
                let _gone = db
                    .lock()
                    .unwrap()
                    .execute("DELETE FROM password_resets", [])
                    .unwrap();
                let _same = db
                    .lock()
                    .unwrap()
                    .execute(
                        "UPDATE audit_log SET at = ?1 WHERE action = 'password.reset_requested'",
                        [last],
                    )
                    .unwrap();
            }
            if sent == 0 {
                let _link = db
                    .issue_password_reset(&login("alice"), &hash(9), None, last + 1_000_000, last)
                    .unwrap();
            }
            let answer = mailed(&db, &who, 1, last - back);
            assert_eq!(
                matches!(answer, MailedReset::Issued { .. }),
                is_sent,
                "{sent} {back}"
            );
        }
    }
}

#[test]
fn the_bootstrap_creates_the_first_admin_once() {
    let (_dir, db) = db();
    let name = login("root");
    let address = email("root@example.com");
    let admin = NewAccount {
        login: &name,
        email: Some(&address),
        role: Role::Admin,
        password_hash: "root-phc",
    };
    assert!(matches!(
        db.bootstrap(&[], Some(&admin), 5).unwrap(),
        BootstrapOutcome::Applied { .. }
    ));
    let record = db
        .password_record(&Identifier::Login(name.clone()))
        .unwrap()
        .unwrap();
    assert_eq!(record.user.role, Role::Admin);
    assert_eq!(record.hash.as_deref(), Some("root-phc"));
    let first = actions(&db).into_iter().next().unwrap();
    assert_eq!(first.0.as_deref(), Some(crate::store::BOOTSTRAP_ACTOR));
    assert_eq!(first.1, "user.created");
    assert_eq!(
        db.bootstrap(&[], Some(&admin), 6).unwrap(),
        BootstrapOutcome::AlreadyDone { at: 5 }
    );
    assert_eq!(
        db.lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM users", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn one_password_per_account() {
    let (_dir, db) = db();
    let alice = created(register(&db, "alice", "alice@example.com", None));
    let second = db.lock().unwrap().execute(
        "INSERT INTO credentials (user_id, kind, data, created_at) VALUES (?1, 'password', 'x', 1)",
        [alice.id],
    );
    assert!(second.is_err());
}

const COOLDOWN: i64 = 300_000;

fn mailed(db: &Database, who: &Identifier, token: u8, now: i64) -> MailedReset {
    db.issue_password_reset_for_mail(
        who,
        &hash(token),
        now.saturating_add(3_600_000),
        now,
        COOLDOWN,
    )
    .unwrap()
}

#[test]
fn a_reset_by_mail_is_issued_by_login_name_or_address_and_returns_the_stored_address() {
    let (_dir, db) = db();
    let alice = created(register(&db, "alice", "alice@example.com", None));
    let by_login = Identifier::Login(login("alice"));
    assert_eq!(
        mailed(&db, &by_login, 1, 1_000_000),
        MailedReset::Issued {
            user: alice.clone(),
            email: "alice@example.com".to_owned()
        }
    );
    // The token works once, for 60 minutes from `now`.
    let target = db
        .password_reset_target(&hash(1), 1_000_000 + 3_599_999)
        .unwrap()
        .unwrap();
    assert_eq!(target.user, alice);
    assert_eq!(
        db.password_reset_target(&hash(1), 1_000_000 + 3_600_000)
            .unwrap(),
        None
    );
    // By address, once the cool-down has passed; the older token is replaced.
    let by_address = Identifier::Email(email("alice@example.com"));
    assert_eq!(
        mailed(&db, &by_address, 2, 1_000_000 + COOLDOWN),
        MailedReset::Issued {
            user: alice,
            email: "alice@example.com".to_owned()
        }
    );
    assert_eq!(db.password_reset_target(&hash(1), 1_000_001).unwrap(), None);
    assert!(
        db.password_reset_target(&hash(2), 1_000_001 + COOLDOWN)
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_reset_by_mail_is_audited_by_id_without_an_actor() {
    let (_dir, db) = db();
    let alice = created(register(&db, "alice", "alice@example.com", None));
    let _issued = mailed(&db, &Identifier::Login(login("alice")), 1, 1_000_000);
    let rows = actions(&db);
    let last = rows.last().unwrap();
    assert_eq!(
        last,
        &(
            None,
            "password.reset_requested".to_owned(),
            "user".to_owned(),
            alice.id.to_string()
        )
    );
}

#[test]
fn the_cooldown_is_exact_and_covers_tokens_of_any_origin() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let _alice = created(register(&db, "alice", "alice@example.com", None));
    let who = Identifier::Login(login("alice"));
    assert!(matches!(
        mailed(&db, &who, 1, 1_000_000),
        MailedReset::Issued { .. }
    ));
    for at in [1_000_000, 1_000_001, 1_000_000 + COOLDOWN - 1] {
        assert_eq!(mailed(&db, &who, 2, at), MailedReset::Cooldown, "{at}");
    }
    // A refused request changed nothing: the first token still works, the second never existed.
    assert!(
        db.password_reset_target(&hash(1), 1_000_001)
            .unwrap()
            .is_some()
    );
    assert_eq!(db.password_reset_target(&hash(2), 1_000_001).unwrap(), None);
    assert_eq!(
        actions(&db)
            .iter()
            .filter(|row| row.1 == "password.reset_requested")
            .count(),
        1
    );
    assert!(matches!(
        mailed(&db, &who, 3, 1_000_000 + COOLDOWN),
        MailedReset::Issued { .. }
    ));
    // A link an admin issued counts like any other.
    assert!(matches!(
        db.issue_password_reset(
            &login("alice"),
            &hash(4),
            Some((admin.id, "user:1/session")),
            9_000_000,
            5_000_000
        )
        .unwrap(),
        ResetIssue::Issued(_)
    ));
    assert_eq!(mailed(&db, &who, 5, 5_000_000 + 1), MailedReset::Cooldown);
}

#[test]
fn a_reset_by_mail_refuses_what_has_no_business_getting_one() {
    let (_dir, db) = db();
    let _admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let _robot = db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    let _plain = db
        .create_user("plain", UserKind::Person, Role::User, None, 1)
        .unwrap();
    let _moderator = created(register(&db, "mod", "mod@example.com", None));
    for (who, expected) in [
        (Identifier::Login(login("nobody")), MailedReset::UnknownUser),
        (
            Identifier::Email(email("nobody@example.com")),
            MailedReset::UnknownUser,
        ),
        (
            Identifier::Login(login("robot")),
            MailedReset::ServiceAccount,
        ),
        (Identifier::Login(login("admin")), MailedReset::AdminAccount),
        (Identifier::Login(login("plain")), MailedReset::NoAddress),
    ] {
        assert_eq!(mailed(&db, &who, 9, 1_000_000), expected, "{who:?}");
    }
    // Nothing was stored or audited.
    assert_eq!(db.password_reset_target(&hash(9), 1_000_001).unwrap(), None);
    assert!(
        !actions(&db)
            .iter()
            .any(|row| row.1 == "password.reset_requested")
    );
}

#[test]
fn an_admin_with_an_address_gets_no_mail_either() {
    let (_dir, db) = db();
    let admin = login("boss");
    let address = email("boss@example.com");
    let _created = db
        .register(
            &NewAccount {
                login: &admin,
                email: Some(&address),
                role: Role::Admin,
                password_hash: "phc",
            },
            None,
            100,
        )
        .unwrap();
    for who in [Identifier::Login(admin), Identifier::Email(address)] {
        assert_eq!(mailed(&db, &who, 1, 1_000_000), MailedReset::AdminAccount);
    }
}

#[test]
fn an_admins_link_that_is_still_valid_is_never_replaced_by_a_mail() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let _alice = created(register(&db, "alice", "alice@example.org", None));
    let who = Identifier::Login(login("alice"));
    assert!(matches!(
        db.issue_password_reset(
            &login("alice"),
            &hash(1),
            Some((admin.id, "user:1/session")),
            9_000_000,
            1_000_000
        )
        .unwrap(),
        ResetIssue::Issued(_)
    ));
    // Long after the cool-down, but before the link expires: the link stays.
    assert_eq!(
        db.issue_password_reset_for_mail(&who, &hash(2), 12_000_000, 5_000_000, COOLDOWN)
            .unwrap(),
        MailedReset::Cooldown
    );
    assert!(
        db.password_reset_target(&hash(1), 5_000_001)
            .unwrap()
            .is_some()
    );
    assert_eq!(db.password_reset_target(&hash(2), 5_000_001).unwrap(), None);
    // Once it has expired a mail may be sent.
    assert!(matches!(
        db.issue_password_reset_for_mail(&who, &hash(3), 13_000_000, 9_000_000, COOLDOWN)
            .unwrap(),
        MailedReset::Issued { .. }
    ));
}

#[test]
fn an_account_is_mailed_at_most_three_times_an_hour() {
    let (_dir, db) = db();
    let _alice = created(register(&db, "alice", "alice@example.org", None));
    let who = Identifier::Login(login("alice"));
    let start = 10_000_000_i64;
    assert_eq!(MAX_MAILED_PER_HOUR, 3);
    for (index, token) in [1_u8, 2, 3].into_iter().enumerate() {
        let now = start + i64::try_from(index).unwrap() * COOLDOWN;
        assert!(
            matches!(mailed(&db, &who, token, now), MailedReset::Issued { .. }),
            "{index}"
        );
    }
    // A fourth request, one cool-down after the third, is refused and changes nothing.
    assert_eq!(
        mailed(&db, &who, 4, start + 3 * COOLDOWN),
        MailedReset::Cooldown
    );
    assert!(
        db.password_reset_target(&hash(3), start + 3 * COOLDOWN)
            .unwrap()
            .is_some()
    );
    assert_eq!(
        mailed(&db, &who, 4, start + 3_600_000 - 1),
        MailedReset::Cooldown
    );
    // The first of the three leaves the window exactly one hour after it was made.
    assert!(matches!(
        mailed(&db, &who, 5, start + 3_600_000),
        MailedReset::Issued { .. }
    ));
    // Another account has its own count.
    let _bob = created(register(&db, "bob", "bob@example.net", None));
    assert!(matches!(
        mailed(
            &db,
            &Identifier::Login(login("bob")),
            6,
            start + 3 * COOLDOWN
        ),
        MailedReset::Issued { .. }
    ));
}

/// A token of `owner` made by `issued_by` (its id and secret byte; the new token's secret byte is
/// `byte`), through the store.
fn token_of(
    db: &Database,
    owner: &User,
    name: &str,
    byte: u8,
    issued_by: Option<(i64, u8)>,
) -> i64 {
    let written = db
        .put_token(
            owner.id,
            name,
            &crate::TokenFields {
                scopes: stuffcloud_core::scope::Scopes::parse(["sites:read"]).unwrap(),
                expires_at: None,
                issued_by: issued_by.map(|(id, by)| crate::ActingToken { id, hash: hash(by) }),
            },
            &crate::IssuedSecret {
                hash: hash(byte),
                prefix: format!("sct_{:08x}", u32::from(byte)),
            },
            &crate::Preconditions::default(),
            &crate::WriteContext {
                now: 100,
                actor: None,
                dry_run: false,
            },
        )
        .unwrap();
    match written {
        crate::TokenWrite::Written(written) => written.current.id,
        other => panic!("{other:?}"),
    }
}

fn token_is_live(db: &Database, byte: u8) -> bool {
    matches!(
        db.find_token(&hash(byte), 150).unwrap(),
        crate::TokenLookup::Active(_)
    )
}

#[test]
fn redeeming_a_reset_revokes_every_token_of_the_account() {
    let (_dir, db) = db();
    let alice = created(register(&db, "alice", "alice@example.com", None));
    let bob = created(register(&db, "bob", "bob@example.com", None));
    let ci = token_of(&db, &alice, "ci", 1, None);
    let _own = token_of(&db, &bob, "own", 2, None);
    let minted = token_of(&db, &bob, "minted", 3, Some((ci, 1)));
    let _second = token_of(&db, &alice, "second", 4, None);
    assert_eq!(
        db.issue_password_reset(&login("alice"), &hash(10), None, 500, 100)
            .unwrap(),
        ResetIssue::Issued(alice.clone())
    );
    // A token that is no reset (unknown, or expired) revokes nothing.
    assert_eq!(
        db.redeem_password_reset(&hash(11), "x", false, 120)
            .unwrap(),
        None
    );
    assert_eq!(
        db.redeem_password_reset(&hash(10), "x", false, 500)
            .unwrap(),
        None
    );
    assert!(
        [1, 2, 3, 4]
            .into_iter()
            .all(|byte| token_is_live(&db, byte))
    );
    // A password change of a logged-in person leaves the tokens (ADR 0023 addendum): it is
    // their own, deliberate act; revoking them is a separate, explicit one.
    assert_eq!(db.set_password(bob.id, "changed", None, 120).unwrap(), 0);
    assert!(token_is_live(&db, 2) && token_is_live(&db, 3));
    // The reset does revoke them, and what they made for other accounts, and no one else's.
    assert_eq!(
        db.redeem_password_reset(&hash(10), "reset-phc", false, 130)
            .unwrap(),
        Some(alice.clone())
    );
    assert!(!token_is_live(&db, 1));
    assert!(!token_is_live(&db, 4));
    assert!(!token_is_live(&db, 3), "what alice's token made for bob");
    assert!(token_is_live(&db, 2), "bob's own token stays");
    let who = Some(format!("user:{}", alice.id));
    let revoked: Vec<(Option<String>, String)> = actions(&db)
        .into_iter()
        .filter(|row| row.1 == "token.revoked")
        .map(|row| (row.0, row.3))
        .collect();
    // By owner login and name: alice's two, then bob's `minted` (alice < bob).
    assert_eq!(revoked.len(), 3);
    assert!(revoked.iter().all(|row| row.0 == who));
    let keys: Vec<&str> = revoked.iter().map(|row| row.1.as_str()).collect();
    for id in [ci, minted] {
        assert!(keys.contains(&id.to_string().as_str()), "{id}");
    }
}

#[test]
fn invitation_and_reset_rows_name_the_credential() {
    let (_dir, db) = db();
    let admin = db
        .create_user("admin", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    let as_token = format!("user:{}/token:7", admin.id);
    let InvitationOutcome::Created(invitation) = db
        .create_invitation(&hash(1), None, Some((admin.id, &as_token)), 500, 10)
        .unwrap()
    else {
        panic!("too many")
    };
    assert!(
        db.revoke_invitation(invitation.id, Some(&as_token), 20)
            .unwrap()
    );
    let alice = created(register(&db, "alice", "alice@example.com", None));
    // The reset row names the actor the request had (#317), not a hard-wired session.
    let _ = db
        .issue_password_reset(
            &login("alice"),
            &hash(2),
            Some((admin.id, as_token.as_str())),
            500,
            30,
        )
        .unwrap();
    let rows: Vec<(Option<String>, String)> = actions(&db)
        .into_iter()
        .filter(|row| row.1.starts_with("invitation.") || row.1 == "password.reset_issued")
        .map(|row| (row.0, row.1))
        .collect();
    assert_eq!(
        rows,
        [
            (Some(as_token.clone()), "invitation.created".to_owned()),
            (Some(as_token.clone()), "invitation.revoked".to_owned()),
            (Some(as_token), "password.reset_issued".to_owned()),
        ]
    );
    assert_eq!(alice.login, "alice");
}

/// #327: a change replaces only the password it was checked against. A reset or another change
/// that committed in between stays, and the late one writes nothing at all.
#[test]
fn a_password_change_replaces_only_the_password_it_was_checked_against() {
    let (_dir, db) = db();
    let alice = created(register(&db, "alice", "alice@example.com", None));
    let kept = session(&db, alice.id, 1);
    let _other = session(&db, alice.id, 2);
    let first = db.password_hash(alice.id).unwrap().unwrap();
    assert_eq!(
        db.change_password(alice.id, &first, "second", Some(kept), 200)
            .unwrap(),
        PasswordChange::Changed { ended_sessions: 1 }
    );
    let _third = session(&db, alice.id, 3);
    let link = hash(60);
    let _issued = db
        .issue_password_reset(&login("alice"), &link, None, 9_000, 201)
        .unwrap();
    let before = actions(&db);
    // Checked against the first password, which is no longer the stored one; so is a prefix of it.
    for stale in [first.as_str(), "secon", ""] {
        assert_eq!(
            db.change_password(alice.id, stale, "late", Some(kept), 202)
                .unwrap(),
            PasswordChange::PasswordChanged,
            "{stale}"
        );
    }
    assert_eq!(
        db.password_hash(alice.id).unwrap().as_deref(),
        Some("second")
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(actions(&db), before);
    // The open reset link is still there, because the late change deleted nothing.
    assert!(db.password_reset_target(&link, 203).unwrap().is_some());
    // An account without a password has none to change.
    let bob = db
        .create_user("bob", UserKind::Person, Role::User, None, 1)
        .unwrap();
    assert_eq!(
        db.change_password(bob.id, "", "new", None, 204).unwrap(),
        PasswordChange::PasswordChanged
    );
    assert_eq!(db.password_hash(bob.id).unwrap(), None);
}

/// #327: hashes, however useless to most readers, stay out of logs and panic messages.
#[test]
fn the_debug_output_shows_no_hash() {
    let (_dir, db) = db();
    let alice = created(register(&db, "alice", "alice@example.com", None));
    let phc = "x".repeat(20);
    let record = PasswordRecord {
        user: alice.clone(),
        hash: Some(phc.clone()),
    };
    assert_eq!(
        format!("{record:?}"),
        format!("PasswordRecord {{ user: {alice:?}, .. }}")
    );
    let name = login("bob");
    let address = email("bob@example.com");
    let new = NewAccount {
        login: &name,
        email: Some(&address),
        password_hash: &phc,
        role: Role::User,
    };
    assert_eq!(
        format!("{new:?}"),
        format!("NewAccount {{ login: {name:?}, email: Some({address:?}), role: User, .. }}")
    );
    let session = NewSession {
        user_id: 7,
        token_hash: hash(1),
        csrf_hash: hash(2),
        replaces: None,
        max_per_user: None,
    };
    let checked = CheckedLogin {
        session: &session,
        challenge: &hash(3),
        verified: &phc,
        rehash: Some(&phc),
        is_usable: &|_passkey| false,
    };
    assert_eq!(format!("{checked:?}"), "CheckedLogin { user_id: 7, .. }");
}
