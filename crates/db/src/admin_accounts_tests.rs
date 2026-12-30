//! Tests of [`crate::admin_accounts`].

use std::collections::BTreeMap;
use std::sync::{Arc, Barrier};

use proptest::prelude::*;
use stuffcloud_core::account::Email;
use stuffcloud_core::passkey::{PasskeyId, PasskeyName};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, Timeouts};
use stuffcloud_core::token::Token;

use super::*;
use crate::{
    CheckedLogin, InvitationOutcome, IssuedSecret, MailedReset, NewAccount, NewPasskey, NewSession,
    PasskeyAddition, PasskeyRemoval, PasskeyUse, PasskeyUseOutcome, PasswordLogin, ResetIssue,
    Rotation, ServiceWrite, TokenFields, TokenHash, TokenWrite, token_hash,
};

const T: Timeouts = Timeouts {
    idle_ms: 1_000_000,
    absolute_ms: 10_000_000,
};

const NOW: i64 = 1_800_000_000_000;
const LATER: i64 = NOW + 1_000;

/// What the tests store as a password: no real hash, the database does not look inside.
const STORED: &str = "stored-password";

const ADMIN: AdminAccountSpec = AdminAccountSpec {
    role: Role::Admin,
    state: AccountState::Active,
};
const USER: AdminAccountSpec = AdminAccountSpec {
    role: Role::User,
    state: AccountState::Active,
};

const fn off(role: Role) -> AdminAccountSpec {
    AdminAccountSpec {
        role,
        state: AccountState::Disabled,
    }
}

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::tests::migrated(&dir.path().join("accounts.sqlite3"));
    (dir, db)
}

fn login(text: &str) -> Login {
    Login::parse(text).unwrap()
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

/// A person with a password and the address `<name>@example.com`.
fn person(db: &Database, name: &str, role: Role) -> User {
    let mut conn = db.lock().unwrap();
    let tx = db.begin(&mut conn).unwrap();
    let user = crate::accounts::insert_account(
        &tx,
        &NewAccount {
            login: &login(name),
            email: Some(&Email::parse(&format!("{name}@example.com")).unwrap()),
            password_hash: STORED,
            role,
        },
        None,
        NOW,
    )
    .unwrap();
    tx.commit().unwrap();
    user
}

const fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: LATER,
        actor: None,
        dry_run,
    }
}

fn put(db: &Database, name: &str, spec: AdminAccountSpec) -> PersonWrite {
    db.put_person(
        &login(name),
        spec,
        None,
        &Preconditions::default(),
        &ctx(false),
    )
    .unwrap()
}

/// What ended with a write that has to go ahead.
fn done(outcome: &PersonWrite) -> Ended {
    match outcome {
        PersonWrite::Written {
            change: Change::Updated,
            ended,
            ..
        } => *ended,
        _ => panic!("the write did not go ahead"),
    }
}

fn read(db: &Database, name: &str) -> AccountDetails {
    db.person(&login(name)).unwrap().unwrap()
}

fn new_session(user: &User, byte: u8) -> NewSession {
    NewSession {
        user_id: user.id,
        token_hash: hash(byte),
        csrf_hash: hash(byte.wrapping_add(1)),
        replaces: None,
        max_per_user: None,
    }
}

fn token(db: &Database, owner_id: i64, name: &str, byte: u8) -> TokenWrite {
    db.put_token(
        owner_id,
        name,
        &TokenFields {
            scopes: Scopes::parse(["account:read"]).unwrap(),
            expires_at: Some(NOW + 1_000_000),
            issued_by: None,
        },
        &IssuedSecret {
            hash: hash(byte),
            prefix: format!("sct_{byte:08}"),
        },
        &Preconditions::default(),
        &WriteContext {
            now: NOW,
            actor: None,
            dry_run: false,
        },
    )
    .unwrap()
}

fn count(db: &Database, sql: &str, id: i64) -> i64 {
    db.lock()
        .unwrap()
        .query_row(sql, [id], |row| row.get(0))
        .unwrap()
}

/// How many ways into an account are open.
fn ways_in(db: &Database, id: i64) -> i64 {
    [
        "SELECT COUNT(*) FROM sessions WHERE user_id = ?1",
        "SELECT COUNT(*) FROM api_tokens WHERE user_id = ?1",
        "SELECT COUNT(*) FROM second_factor_challenges WHERE user_id = ?1",
        "SELECT COUNT(*) FROM password_resets WHERE user_id = ?1",
        "SELECT COUNT(*) FROM invitations WHERE created_by = ?1",
    ]
    .iter()
    .map(|sql| count(db, sql, id))
    .sum()
}

/// The audit rows after the first `skip`: actor, action, kind, key, before, after.
fn trail(db: &Database, skip: usize) -> Vec<String> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .skip(skip)
        .map(|entry| {
            assert_eq!(entry.category, "security");
            format!(
                "{} {} {}:{} {}>{}",
                entry.actor.unwrap_or_default(),
                entry.action,
                entry.kind,
                entry.key,
                entry.before.unwrap_or_default(),
                entry.after.unwrap_or_default()
            )
        })
        .collect()
}

#[test]
fn an_account_shows_its_details() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::Admin);
    let bare = db
        .create_user("bare", UserKind::Person, Role::User, None, NOW)
        .unwrap();
    let _robot = db
        .create_user("robot", UserKind::Service, Role::Admin, None, NOW)
        .unwrap();
    assert_eq!(
        read(&db, "alice"),
        AccountDetails {
            user: alice,
            email: Some("alice@example.com".to_owned()),
            updated_at: NOW,
            disabled_at: None,
            has_password: true,
            second_factor: false,
            admin_until: None,
            factor_deadline: None,
            provider_access: None,
        }
    );
    assert_eq!(
        read(&db, "bare"),
        AccountDetails {
            user: bare,
            email: None,
            updated_at: NOW,
            disabled_at: None,
            has_password: false,
            second_factor: false,
            admin_until: None,
            factor_deadline: None,
            provider_access: None,
        }
    );
    assert_eq!(db.person(&login("robot")).unwrap(), None);
    assert_eq!(db.person(&login("nobody")).unwrap(), None);
}

#[test]
fn an_active_second_factor_is_shown_and_a_pending_one_is_not() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO credentials (user_id, kind, data, created_at) VALUES (?1, 'totp', 'x', 1)",
            [alice.id],
        )
        .unwrap();
    assert!(!read(&db, "alice").second_factor);
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE credentials SET confirmed_at = 2 WHERE kind = 'totp'",
            [],
        )
        .unwrap();
    assert!(read(&db, "alice").second_factor);
}

#[test]
fn the_entity_tag_follows_login_role_and_state() {
    let (_dir, db) = db();
    let _alice = person(&db, "alice", Role::User);
    let _bob = person(&db, "bob", Role::User);
    let first = read(&db, "alice").etag();
    assert_ne!(first, read(&db, "bob").etag());
    let _ended = done(&put(&db, "alice", off(Role::User)));
    let second = read(&db, "alice").etag();
    assert_ne!(first, second);
    let _ended = done(&put(&db, "alice", off(Role::Moderator)));
    assert_ne!(second, read(&db, "alice").etag());
    let _ended = done(&put(&db, "alice", USER));
    assert_eq!(first, read(&db, "alice").etag());
}

fn names(page: &AccountPage) -> Vec<&str> {
    page.accounts
        .iter()
        .map(|account| account.user.login.as_str())
        .collect()
}

fn query(text: &str) -> AccountQuery {
    AccountQuery::parse(Some(text)).unwrap()
}

#[test]
fn the_list_is_filtered() {
    let (_dir, db) = db();
    for (name, role) in [
        ("carol", Role::User),
        ("alice", Role::Admin),
        ("bob_x", Role::Moderator),
        ("bobax", Role::User),
    ] {
        let _user = person(&db, name, role);
    }
    let _bare = db
        .create_user("zoe", UserKind::Person, Role::User, None, NOW)
        .unwrap();
    let _robot = db
        .create_user("bob-robot", UserKind::Service, Role::User, None, NOW)
        .unwrap();
    let _ended = done(&put(&db, "carol", off(Role::User)));
    for (text, expected) in [
        ("", vec!["alice", "bob_x", "bobax", "carol", "zoe"]),
        ("role=user", vec!["bobax", "carol", "zoe"]),
        ("role=moderator", vec!["bob_x"]),
        ("state=disabled", vec!["carol"]),
        ("state=active", vec!["alice", "bob_x", "bobax", "zoe"]),
        ("role=user&state=active", vec!["bobax", "zoe"]),
        ("search=BOB", vec!["bob_x", "bobax"]),
        ("search=b_x", vec!["bob_x"]),
        ("search=%25", vec![]),
        ("search=*", vec![]),
        ("search=alice%40example", vec!["alice"]),
        (
            "search=example.com",
            vec!["alice", "bob_x", "bobax", "carol"],
        ),
        ("search=zo", vec!["zoe"]),
        ("search=o&role=user&state=disabled", vec!["carol"]),
        ("after=bob_x", vec!["bobax", "carol", "zoe"]),
        ("after=bobb", vec!["carol", "zoe"]),
        ("after=zoe", vec![]),
    ] {
        let page = db.persons(&query(text)).unwrap();
        assert_eq!(names(&page), expected, "{text}");
        assert_eq!(page.next, None, "{text}");
    }
}

#[test]
fn pages_end_exactly_where_the_accounts_do() {
    let (_dir, db) = db();
    for name in ["aaa", "bbb", "ccc", "ddd"] {
        let _user = person(&db, name, Role::User);
    }
    let first = db.persons(&query("limit=2")).unwrap();
    assert_eq!(names(&first), ["aaa", "bbb"]);
    assert_eq!(first.next.as_deref(), Some("bbb"));
    // An account that appears before the edge moves nothing over it.
    let _user = person(&db, "aab", Role::User);
    let second = db.persons(&query("limit=2&after=bbb")).unwrap();
    assert_eq!(names(&second), ["ccc", "ddd"]);
    assert_eq!(second.next, None, "exactly full, and nothing after it");
    let one = db.persons(&query("limit=1&after=ddd")).unwrap();
    assert_eq!((names(&one), one.next.as_deref()), (vec![], None));
}

/// The list walks the unique index of the login names from the key on: no scan of the table, no
/// sort.
#[test]
fn the_list_walks_the_index_of_the_login_names() {
    let (_dir, db) = db();
    let conn = db.lock().unwrap();
    let mut statement = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {SELECT} {LIST_CONDITION}"))
        .unwrap();
    let plan: Vec<String> = statement
        .query_map(params!["", "a", None::<String>, None::<bool>, 51], |row| {
            row.get(3)
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(plan[0].starts_with("SEARCH u USING INDEX"), "{plan:?}");
    assert!(plan[0].ends_with("(login>?)"), "{plan:?}");
    assert!(!plan.iter().any(|step| step.contains("TEMP")), "{plan:?}");
}

#[test]
fn a_write_changes_role_and_state_and_says_what_was() {
    let (_dir, db) = db();
    let _root = person(&db, "root", Role::Admin);
    let _alice = person(&db, "alice", Role::User);
    let before = read(&db, "alice");
    let outcome = db
        .put_person(
            &login("alice"),
            off(Role::Moderator),
            Some(before.user.id + 100),
            &Preconditions::default(),
            &WriteContext {
                now: LATER,
                actor: Some("user:1/session".to_owned()),
                dry_run: false,
            },
        )
        .unwrap();
    let after = read(&db, "alice");
    assert_eq!(after.disabled_at, Some(LATER));
    assert_eq!(after.updated_at, LATER);
    assert_eq!(after.spec(), off(Role::Moderator));
    assert!(after.has_password, "the password stays");
    let id = after.user.id;
    assert_eq!(
        outcome,
        PersonWrite::Written {
            change: Change::Updated,
            previous: Box::new(before),
            current: Box::new(after),
            ended: Ended::default(),
            revoked: Vec::new(),
            sites: MovedSites::default(),
            hosting: HostingMoves::default(),
            service_accounts_to_check: Vec::new(),
        }
    );
    assert_eq!(
        trail(&db, 2),
        [
            format!("user:1/session user.role_changed user:{id} user>moderator"),
            format!("user:1/session user.disabled user:{id} active>disabled"),
        ]
    );
    let _ended = done(&put(&db, "alice", USER));
    assert_eq!(read(&db, "alice").disabled_at, None);
    assert_eq!(
        trail(&db, 4),
        [
            format!(" user.role_changed user:{id} moderator>user"),
            format!(" user.enabled user:{id} disabled>active"),
        ]
    );
}

#[test]
fn one_value_changes_alone() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let _ended = done(&put(&db, "alice", off(Role::User)));
    let disabled = read(&db, "alice").disabled_at;
    let _ended = done(
        &db.put_person(
            &login("alice"),
            off(Role::Moderator),
            None,
            &Preconditions::default(),
            &WriteContext {
                now: LATER + 5,
                actor: None,
                dry_run: false,
            },
        )
        .unwrap(),
    );
    assert_eq!(
        read(&db, "alice").disabled_at,
        disabled,
        "still disabled since then"
    );
    assert_eq!(
        trail(&db, 1),
        [
            format!(" user.disabled user:{} active>disabled", alice.id),
            format!(" user.role_changed user:{} user>moderator", alice.id),
        ]
    );
}

#[test]
fn the_same_values_change_nothing_not_even_for_oneself() {
    let (_dir, db) = db();
    let root = person(&db, "root", Role::Admin);
    let before = read(&db, "root");
    let _session = db.create_session(&new_session(&root, 1), &T, NOW).unwrap();
    let rows = db.audit_log().unwrap().len();
    assert_eq!(
        db.put_person(
            &login("root"),
            ADMIN,
            Some(root.id),
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap(),
        PersonWrite::Written {
            change: Change::Unchanged,
            previous: Box::new(before.clone()),
            current: Box::new(before.clone()),
            ended: Ended::default(),
            revoked: Vec::new(),
            sites: MovedSites::default(),
            hosting: HostingMoves::default(),
            service_accounts_to_check: Vec::new(),
        }
    );
    assert_eq!(read(&db, "root"), before);
    assert_eq!(db.session_count(root.id).unwrap(), 1);
    assert_eq!(db.audit_log().unwrap().len(), rows);
}

#[test]
fn a_dry_run_reports_and_changes_nothing() {
    let (_dir, db) = db();
    let _root = person(&db, "root", Role::Admin);
    let alice = person(&db, "alice", Role::Admin);
    let _session = db.create_session(&new_session(&alice, 1), &T, NOW).unwrap();
    let before = read(&db, "alice");
    let rows = db.audit_log().unwrap().len();
    let outcome = db
        .put_person(
            &login("alice"),
            off(Role::Admin),
            None,
            &Preconditions::default(),
            &ctx(true),
        )
        .unwrap();
    assert_eq!(done(&outcome).sessions, 1);
    assert_eq!(read(&db, "alice"), before);
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert_eq!(db.audit_log().unwrap().len(), rows);
}

#[test]
fn a_write_to_nobody_or_to_a_service_account_is_refused() {
    let (_dir, db) = db();
    let _robot = db
        .create_user("robot", UserKind::Service, Role::User, None, NOW)
        .unwrap();
    assert_eq!(
        put(&db, "robot", off(Role::User)),
        PersonWrite::ServiceAccount
    );
    assert_eq!(put(&db, "nobody", USER), PersonWrite::NotFound);
    assert_eq!(db.person(&login("nobody")).unwrap(), None, "never created");
    // The database refuses it too.
    let refused = db.lock().unwrap().execute(
        "UPDATE users SET disabled_at = 1 WHERE kind = 'service'",
        [],
    );
    assert!(refused.is_err());
}

#[test]
fn preconditions_guard_the_write() {
    let (_dir, db) = db();
    let _alice = person(&db, "alice", Role::User);
    let tag = |etag: &str| Preconditions {
        if_match: Some(stuffcloud_core::etag::Condition::parse(&format!("\"{etag}\"")).unwrap()),
        ..Preconditions::default()
    };
    let current = read(&db, "alice").etag();
    let write = |preconditions: &Preconditions| {
        db.put_person(
            &login("alice"),
            off(Role::User),
            None,
            preconditions,
            &ctx(false),
        )
        .unwrap()
    };
    assert_eq!(write(&tag("stale")), PersonWrite::PreconditionFailed);
    assert_eq!(read(&db, "alice").spec(), USER);
    let _ended = done(&write(&tag(&current)));
    assert_eq!(write(&tag(&current)), PersonWrite::PreconditionFailed);
}

#[test]
fn disabling_ends_every_way_in_and_enabling_brings_none_back() {
    let (_dir, db) = db();
    let _root = person(&db, "root", Role::Admin);
    let alice = person(&db, "alice", Role::Admin);
    let bob = person(&db, "bob", Role::User);
    for (user, byte) in [(&alice, 10), (&alice, 12), (&bob, 14)] {
        let _session = db
            .create_session(&new_session(user, byte), &T, NOW)
            .unwrap();
    }
    assert!(matches!(
        token(&db, alice.id, "laptop", 20),
        TokenWrite::Written(_)
    ));
    assert!(matches!(
        token(&db, bob.id, "phone", 21),
        TokenWrite::Written(_)
    ));
    assert!(matches!(
        db.issue_password_reset(&login("alice"), &hash(30), None, NOW + 9_000, NOW),
        Ok(ResetIssue::Issued(_))
    ));
    for (creator, byte, expires) in [
        (&alice, 40, NOW + 9_000),
        (&alice, 41, LATER),
        (&bob, 42, NOW + 9_000),
    ] {
        assert!(matches!(
            db.create_invitation(
                &hash(byte),
                None,
                Some((creator.id, "user:9/session")),
                expires,
                NOW
            ),
            Ok(InvitationOutcome::Created(_))
        ));
    }
    let _expires = db.create_challenge(alice.id, &hash(50), NOW).unwrap();
    let _expires = db.create_challenge(bob.id, &hash(51), NOW).unwrap();
    assert_eq!(ways_in(&db, alice.id), 7);
    assert_eq!(ways_in(&db, bob.id), 4);

    let rows = db.audit_log().unwrap().len();
    let ended = done(&put(&db, "alice", off(Role::Admin)));
    assert_eq!(
        ended,
        Ended {
            sessions: 2,
            tokens: 1,
            invitations: 1, // the other one had expired
            reset_links: 1,
        }
    );
    assert_eq!(ways_in(&db, alice.id), 0);
    assert_eq!(ways_in(&db, bob.id), 4, "nobody else is touched");
    let id = alice.id;
    assert_eq!(
        trail(&db, rows),
        [
            format!(" user.disabled user:{id} active>disabled"),
            format!(" session.ended_by_disabling user:{id} >"),
            " token.revoked token:1 >".to_owned(),
            " invitation.revoked invitation:1 >".to_owned(),
            " invitation.revoked invitation:2 >".to_owned(),
        ]
    );
    assert_eq!(done(&put(&db, "alice", ADMIN)), Ended::default());
    assert_eq!(ways_in(&db, alice.id), 0);
}

/// #414: reset links that still work are counted: the one for the account when it becomes an admin, and those
/// an admin made for others when the role goes.
#[test]
fn reset_links_that_end_are_counted() {
    let (_dir, db) = db();
    let root = person(&db, "root", Role::Admin);
    let _alice = person(&db, "alice", Role::User);
    for name in ["bob", "carol"] {
        let _user = person(&db, name, Role::User);
    }
    let link = |name: &str, byte, by: &User, expires| {
        let by = Some((by.id, "user:1/session"));
        assert!(matches!(
            db.issue_password_reset(&login(name), &hash(byte), by, expires, NOW),
            Ok(ResetIssue::Issued(_))
        ));
    };
    link("alice", 30, &root, NOW + 9_000);
    let promoted = done(&put(&db, "alice", ADMIN));
    assert_eq!((promoted.reset_links, promoted.invitations), (1, 0));
    let alice = read(&db, "alice").user;
    link("bob", 31, &alice, LATER + 1);
    link("carol", 32, &alice, LATER);
    let demoted = done(&put(&db, "alice", USER));
    assert_eq!(demoted.reset_links, 1, "the other one had expired");
}

/// #399, #414: which service accounts an admin who goes leaves to look at.
#[test]
fn service_accounts_with_more_than_a_user_or_a_sleeping_token_are_to_check() {
    let (_dir, db) = db();
    let _root = person(&db, "root", Role::Admin);
    let _alice = person(&db, "alice", Role::Admin);
    let sql = |sql: &str| db.lock().unwrap().execute_batch(sql).unwrap();
    for (byte, (name, role, scopes, expires)) in (40..).zip([
        ("a-moderator", "moderator", "account:read", "NULL"),
        ("b-within", "user", "account:read", "NULL"),
        ("c-asleep", "user", "account:read admin:users:write", "NULL"),
        ("d-expired", "user", "admin:users:write", "1800000001000"),
        (
            "e-last-moment",
            "user",
            "admin:users:write",
            "1800000001001",
        ),
        (
            "f-unknown-scope",
            "user",
            "account:read later:write",
            "NULL",
        ),
        ("g-moderation", "user", "moderation:write", "NULL"),
    ]) {
        let user = db
            .create_user(name, UserKind::Service, Role::User, None, NOW)
            .unwrap();
        assert!(matches!(
            token(&db, user.id, "key", byte),
            TokenWrite::Written(_)
        ));
        sql(&format!(
            "UPDATE users SET role = '{role}' WHERE id = {0};
             UPDATE api_tokens SET scopes = '{scopes}', expires_at = {expires} WHERE user_id = {0};",
            user.id
        ));
    }
    let _tokenless = db
        .create_user("h-admin", UserKind::Service, Role::Admin, None, NOW)
        .unwrap();
    let to_check = |spec, dry_run| {
        let any = Preconditions::default();
        match db.put_person(&login("alice"), spec, None, &any, &ctx(dry_run)) {
            Ok(PersonWrite::Written {
                service_accounts_to_check,
                ..
            }) => service_accounts_to_check,
            _ => panic!("the write did not go ahead"),
        }
    };
    let all = [
        "a-moderator",
        "c-asleep",
        "e-last-moment",
        "f-unknown-scope",
        "g-moderation",
        "h-admin",
    ];
    assert_eq!(to_check(USER, true), all);
    assert_eq!(to_check(off(Role::Admin), false), all);
    assert_eq!(to_check(ADMIN, false), [""; 0], "nobody loses anything");
}

/// A role change and disabling in one write end each session and each token once.
#[test]
fn a_demotion_that_disables_counts_everything_once() {
    let (_dir, db) = db();
    let _root = person(&db, "root", Role::Admin);
    let alice = person(&db, "alice", Role::Admin);
    let _session = db
        .create_session(&new_session(&alice, 10), &T, NOW)
        .unwrap();
    assert!(matches!(
        token(&db, alice.id, "laptop", 20),
        TokenWrite::Written(_)
    ));
    assert_eq!(
        done(&put(&db, "alice", off(Role::User))),
        Ended {
            sessions: 1,
            tokens: 1,
            invitations: 0,
            reset_links: 0,
        }
    );
    assert_eq!(ways_in(&db, alice.id), 0);
}

#[test]
fn a_disabled_account_gets_no_way_in() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let by_login = Identifier::Login(login("alice"));
    let by_email = Identifier::Email(Email::parse("alice@example.com").unwrap());
    let _ended = done(&put(&db, "alice", off(Role::User)));

    for identifier in [&by_login, &by_email] {
        let record = db.password_record(identifier).unwrap().unwrap();
        assert_eq!(record.user.id, alice.id);
        assert!(
            record.hash.is_none(),
            "it reads like one without a password"
        );
    }
    assert!(db.password_hash(alice.id).unwrap().is_none());
    // A login whose password was checked before the account was disabled.
    let session = new_session(&alice, 10);
    let attempt = CheckedLogin {
        session: &session,
        challenge: &hash(11),
        verified: STORED,
        rehash: Some("other"),
        is_usable: &|_passkey| false,
    };
    assert!(matches!(
        db.complete_password_login(&attempt, &T, LATER),
        Ok(PasswordLogin::PasswordChanged)
    ));
    // Whatever else proves who it is.
    assert!(matches!(
        db.create_session(&session, &T, LATER),
        Err(DbError::AccountDisabled(id)) if id == alice.id
    ));
    assert_eq!(
        token(&db, alice.id, "laptop", 20),
        TokenWrite::OwnerDisabled
    );
    for requested_by in [None, Some((alice.id, "user:9/session"))] {
        assert_eq!(
            db.issue_password_reset(&login("alice"), &hash(30), requested_by, NOW + 9_000, LATER)
                .unwrap(),
            ResetIssue::Disabled
        );
    }
    assert_eq!(
        db.issue_password_reset_for_mail(&by_email, &hash(31), NOW + 9_000, LATER, 0)
            .unwrap(),
        MailedReset::Disabled
    );
    assert_eq!(ways_in(&db, alice.id), 0);

    // Enabled again, the old password works.
    let _ended = done(&put(&db, "alice", USER));
    assert!(matches!(
        db.complete_password_login(&attempt, &T, LATER),
        Ok(PasswordLogin::Session(_))
    ));
}

/// A reset link lets its issuer into the account it is for, so it ends with the issuer's role or
/// account; one of another admin stays.
#[test]
fn the_reset_links_an_admin_issued_end_with_the_admin() {
    for spec in [off(Role::Admin), USER] {
        let (_dir, db) = db();
        let root = person(&db, "root", Role::Admin);
        let alice = person(&db, "alice", Role::Admin);
        for (name, issuer, byte) in [("bob", &alice, 30), ("cleo", &root, 31)] {
            let _account = person(&db, name, Role::User);
            assert!(matches!(
                db.issue_password_reset(
                    &login(name),
                    &hash(byte),
                    Some((issuer.id, "user:9/session")),
                    NOW + 9_000,
                    NOW
                ),
                Ok(ResetIssue::Issued(_))
            ));
        }
        let _ended = done(&put(&db, "alice", spec));
        let redeemed = |byte| {
            db.redeem_password_reset(&hash(byte), "new", false, LATER)
                .unwrap()
                .is_some()
        };
        assert_eq!([redeemed(30), redeemed(31)], [false, true], "{spec:?}");
    }
}

/// The passkey of a disabled account stays, logs nobody in and changes nothing, not even its
/// counter; the operator can still remove it.
#[test]
fn a_passkey_of_a_disabled_account_logs_nobody_in() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let session = db
        .create_session(&new_session(&alice, 10), &T, NOW)
        .unwrap();
    assert!(!read(&db, "alice").second_factor);
    let id = PasskeyId::from_bytes([1; 16]);
    let added = db
        .add_passkey(
            &NewPasskey {
                user_id: alice.id,
                public_id: id,
                credential_id: vec![1; 16],
                public_key: vec![1],
                user_handle: vec![7; 64],
                rp_id: "app.example.com".to_owned(),
                name: PasskeyName::parse("Phone").unwrap(),
                sign_count: 0,
                backup_eligible: false,
                backed_up: false,
                transports: vec![],
            },
            &[],
            session.id,
            &Rotation {
                token_hash: hash(12),
                csrf_hash: hash(13),
            },
            NOW,
        )
        .unwrap();
    let PasskeyAddition::Added { passkey, .. } = added else {
        panic!("the passkey was not stored");
    };
    assert!(read(&db, "alice").second_factor, "a passkey is one");
    let log_in = |sign_count| {
        db.complete_passkey_login(
            &PasskeyUse {
                passkey_id: passkey.id,
                user_id: alice.id,
                sign_count,
                backed_up: false,
            },
            None,
            &new_session(&alice, 20),
            &T,
            LATER,
        )
        .unwrap()
    };

    let _ended = done(&put(&db, "alice", off(Role::User)));
    let rows = db.audit_log().unwrap().len();
    assert_eq!(log_in(5), PasskeyUseOutcome::Gone);
    assert_eq!(db.passkeys(alice.id).unwrap(), [*passkey.clone()]);
    assert_eq!(db.audit_log().unwrap().len(), rows);
    assert_eq!(ways_in(&db, alice.id), 0);
    // It has a password, so this is not its last way to log in, disabled or not.
    assert!(matches!(
        db.delete_passkey(
            alice.id,
            id,
            &|_passkey| false,
            &Preconditions::default(),
            None,
            &ctx(true)
        ),
        Ok(PasskeyRemoval::Deleted { .. })
    ));

    let _ended = done(&put(&db, "alice", USER));
    assert!(matches!(log_in(5), PasskeyUseOutcome::Accepted(_)));
}

#[test]
fn a_reset_link_from_before_does_not_work_after_enabling() {
    let (_dir, db) = db();
    let _alice = person(&db, "alice", Role::User);
    assert!(matches!(
        db.issue_password_reset(&login("alice"), &hash(30), None, NOW + 90_000, NOW),
        Ok(ResetIssue::Issued(_))
    ));
    let _ended = done(&put(&db, "alice", off(Role::User)));
    let redeem = || {
        db.redeem_password_reset(&hash(30), "new", false, LATER)
            .unwrap()
    };
    assert_eq!(redeem(), None);
    let _ended = done(&put(&db, "alice", USER));
    assert_eq!(redeem(), None);
}

#[test]
fn the_last_usable_admin_stays() {
    let (_dir, db) = db();
    let root = person(&db, "root", Role::Admin);
    let _robot = db
        .create_user("robot", UserKind::Service, Role::Admin, None, NOW)
        .unwrap();
    let _bare = db
        .create_user("bare", UserKind::Person, Role::Admin, None, NOW)
        .unwrap();
    let _off = person(&db, "asleep", Role::Admin);
    let _ended = done(&put(&db, "asleep", off(Role::Admin)));
    let rows = db.audit_log().unwrap().len();
    for spec in [
        USER,
        off(Role::Admin),
        off(Role::User),
        AdminAccountSpec {
            role: Role::Moderator,
            state: AccountState::Active,
        },
    ] {
        assert_eq!(put(&db, "root", spec), PersonWrite::LastAdmin, "{spec:?}");
        // The rule is named before the one about one's own account, and in a dry run too.
        assert_eq!(
            db.put_person(
                &login("root"),
                spec,
                Some(root.id),
                &Preconditions::default(),
                &ctx(true)
            )
            .unwrap(),
            PersonWrite::LastAdmin
        );
    }
    assert_eq!(read(&db, "root").spec(), ADMIN);
    assert_eq!(db.audit_log().unwrap().len(), rows);
    // One that could not log in anyway may go.
    let _ended = done(&put(&db, "bare", USER));
    // With a second usable one the first may go, and then the second may not.
    let _ended = done(&put(&db, "asleep", ADMIN));
    let _ended = done(&put(&db, "root", USER));
    assert_eq!(put(&db, "asleep", off(Role::Admin)), PersonWrite::LastAdmin);
}

#[test]
fn nobody_changes_their_own_account() {
    let (_dir, db) = db();
    let root = person(&db, "root", Role::Admin);
    let _other = person(&db, "other", Role::Admin);
    for spec in [USER, off(Role::Admin)] {
        assert_eq!(
            db.put_person(
                &login("root"),
                spec,
                Some(root.id),
                &Preconditions::default(),
                &ctx(false)
            )
            .unwrap(),
            PersonWrite::OwnAccount
        );
    }
    assert_eq!(read(&db, "root").spec(), ADMIN);
}

/// Two admins who demote or disable each other at the same moment, over two connections as in two
/// processes: exactly one write goes through.
#[test]
fn admins_who_remove_each_other_at_once_leave_one() {
    for round in 0..8 {
        let (dir, db) = db();
        let _one = person(&db, "one", Role::Admin);
        let _two = person(&db, "two", Role::Admin);
        let start = Arc::new(Barrier::new(2));
        let handles: Vec<_> = ["one", "two"]
            .into_iter()
            .map(|name| {
                let start = Arc::clone(&start);
                let own = Database::open(&dir.path().join("accounts.sqlite3")).unwrap();
                std::thread::spawn(move || {
                    let _leader = start.wait();
                    put(
                        &own,
                        name,
                        if round % 2 == 0 {
                            USER
                        } else {
                            off(Role::Admin)
                        },
                    )
                })
            })
            .collect();
        let refused = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .filter(|outcome| *outcome == PersonWrite::LastAdmin)
            .count();
        assert_eq!(refused, 1);
        assert!(another_usable_admin(&db.lock().unwrap(), 0).unwrap());
    }
}

/// The SQL of "a usable admin" and the rule in core are the same rule.
#[test]
fn the_query_for_another_admin_is_the_rule() {
    for role in Role::ALL {
        for state in AccountState::ALL {
            for has_password in [false, true] {
                let (_dir, db) = db();
                let user = if has_password {
                    person(&db, "alice", role)
                } else {
                    db.create_user("alice", UserKind::Person, role, None, NOW)
                        .unwrap()
                };
                if state == AccountState::Disabled {
                    let _rows = db
                        .lock()
                        .unwrap()
                        .execute("UPDATE users SET disabled_at = 1", [])
                        .unwrap();
                }
                let conn = db.lock().unwrap();
                assert_eq!(
                    another_usable_admin(&conn, 0).unwrap(),
                    AdminAccountSpec { role, state }.is_usable_admin(has_password),
                    "{role:?} {state:?} {has_password}"
                );
                assert!(!another_usable_admin(&conn, user.id).unwrap());
            }
        }
    }
}

#[test]
fn a_service_account_role_is_audited_with_both_values() {
    let (_dir, db) = db();
    let robot = login("robot");
    for role in [Role::User, Role::Moderator] {
        assert!(matches!(
            db.put_service_account(&robot, role, &Preconditions::default(), &ctx(false)),
            Ok(ServiceWrite::Written { .. })
        ));
    }
    assert_eq!(
        trail(&db, 1),
        [" user.role_changed user:1 user>moderator".to_owned()]
    );
}

#[derive(Debug, Clone)]
enum Step {
    Put {
        target: usize,
        spec: AdminAccountSpec,
        sender: Option<usize>,
        dry_run: bool,
    },
    LogIn(usize),
    Token(usize),
    ResetLink(usize),
    Invite(usize),
    Challenge(usize),
}

const PEOPLE: [&str; 4] = ["anna", "ben", "cleo", "dan"];

fn step() -> impl Strategy<Value = Step> {
    let who = 0..PEOPLE.len();
    prop_oneof![
        4 => (
            who.clone(),
            0..3_usize,
            any::<bool>(),
            proptest::option::of(who.clone()),
            proptest::bool::weighted(0.2),
        )
            .prop_map(|(target, role, active, sender, dry_run)| Step::Put {
                target,
                spec: AdminAccountSpec {
                    role: Role::ALL[role],
                    state: if active { AccountState::Active } else { AccountState::Disabled },
                },
                sender,
                dry_run,
            }),
        1 => who.clone().prop_map(Step::LogIn),
        1 => who.clone().prop_map(Step::Token),
        1 => who.clone().prop_map(Step::ResetLink),
        1 => who.clone().prop_map(Step::Invite),
        1 => who.prop_map(Step::Challenge),
    ]
}

crate::tests::database_proptest! {
    #![cases(48)]

    /// Whatever admins, the operator and the people themselves do, in any order: a usable admin is
    /// left, nobody changes the own account, a disabled account has no way in, and a write that is
    /// refused or a dry run changes nothing.
    #[test]
    fn no_order_of_writes_breaks_the_rules(steps in proptest::collection::vec(step(), 1..24)) {
        let (_dir, db) = db();
        let people: Vec<User> = PEOPLE
            .iter()
            .enumerate()
            .map(|(index, name)| {
                person(&db, name, if index == 0 { Role::Admin } else { Role::User })
            })
            .collect();
        let mut model: BTreeMap<usize, AdminAccountSpec> =
            (0..people.len()).map(|index| (index, if index == 0 { ADMIN } else { USER })).collect();
        for (index, step) in steps.into_iter().enumerate() {
            let byte = u8::try_from(index).unwrap().wrapping_mul(4);
            match step {
                Step::Put { target, spec, sender, dry_run } => {
                    let usable = |model: &BTreeMap<usize, AdminAccountSpec>| {
                        model.values().filter(|spec| **spec == ADMIN).count()
                    };
                    let mut wanted = model.clone();
                    let _old = wanted.insert(target, spec);
                    let outcome = db
                        .put_person(
                            &login(PEOPLE[target]),
                            spec,
                            sender.map(|sender| people[sender].id),
                            &Preconditions::default(),
                            &ctx(dry_run),
                        )
                        .unwrap();
                    if model[&target] == spec {
                        let unchanged =
                            matches!(outcome, PersonWrite::Written { change: Change::Unchanged, .. });
                        prop_assert!(unchanged);
                    } else if usable(&wanted) == 0 {
                        prop_assert!(outcome == PersonWrite::LastAdmin);
                    } else if sender == Some(target) {
                        prop_assert!(outcome == PersonWrite::OwnAccount);
                    } else {
                        let _ended = done(&outcome);
                        if !dry_run {
                            model = wanted;
                        }
                    }
                }
                Step::LogIn(who) => {
                    let started = db.create_session(&new_session(&people[who], byte), &T, LATER);
                    prop_assert_eq!(started.is_ok(), model[&who].state == AccountState::Active);
                }
                Step::Token(who) => {
                    let written = token(&db, people[who].id, "laptop", byte.wrapping_add(2));
                    prop_assert_eq!(
                        written == TokenWrite::OwnerDisabled,
                        model[&who].state == AccountState::Disabled
                    );
                }
                Step::ResetLink(who) => {
                    let issued = db
                        .issue_password_reset(&login(PEOPLE[who]), &hash(byte.wrapping_add(3)), None, LATER * 2, LATER)
                        .unwrap();
                    prop_assert_eq!(
                        issued == ResetIssue::Disabled,
                        model[&who].state == AccountState::Disabled
                    );
                }
                // These two need a session or a checked password, which a disabled account lacks.
                Step::Invite(who) if model[&who].state == AccountState::Active => {
                    let _outcome = db
                        .create_invitation(&hash(byte), None, Some((people[who].id, "user:9/session")), LATER * 2, LATER)
                        .unwrap();
                }
                Step::Challenge(who) if model[&who].state == AccountState::Active => {
                    let _expires = db.create_challenge(people[who].id, &hash(byte), LATER).unwrap();
                }
                Step::Invite(_) | Step::Challenge(_) => {}
            }
            for (who, spec) in &model {
                prop_assert_eq!(read(&db, PEOPLE[*who]).spec(), *spec);
                if spec.state == AccountState::Disabled {
                    prop_assert_eq!(ways_in(&db, people[*who].id), 0);
                }
            }
            prop_assert!(another_usable_admin(&db.lock().unwrap(), 0).unwrap());
        }
    }

    /// Walking the pages gives every matching account once, in order, whatever the page size.
    #[test]
    fn the_pages_together_are_the_list(
        logins in proptest::collection::btree_set("[a-c][a-c._-]{0,3}[a-c]{2}", 0..12),
        search in "[a-c._%*-]{0,2}",
        limit in 1_u16..6,
    ) {
        let (_dir, db) = db();
        for name in &logins {
            let _user = db.create_user(name, UserKind::Person, Role::User, None, NOW).unwrap();
        }
        let mut found = Vec::new();
        let mut query = AccountQuery { limit, ..AccountQuery::default() };
        query.set("search", &search).unwrap();
        loop {
            let page = db.persons(&query).unwrap();
            prop_assert!(page.accounts.len() <= usize::from(limit));
            found.extend(names(&page).into_iter().map(str::to_owned));
            match page.next {
                Some(next) => query.after = Some(next),
                None => break,
            }
        }
        let expected: Vec<String> =
            logins.into_iter().filter(|name| name.contains(&search)).collect();
        prop_assert_eq!(found, expected);
    }
}

// ----- An account that was an admin (#388) -----

const MODERATOR: AdminAccountSpec = AdminAccountSpec {
    role: Role::Moderator,
    state: AccountState::Active,
};

fn put_at(db: &Database, name: &str, spec: AdminAccountSpec, now: i64) {
    let outcome = db
        .put_person(
            &login(name),
            spec,
            None,
            &Preconditions::default(),
            &WriteContext {
                now,
                actor: None,
                dry_run: false,
            },
        )
        .unwrap();
    let _ended = done(&outcome);
}

/// The answers to an admin and to a mail request that ask for a link, at `now`.
fn asked(db: &Database, name: &str, now: i64) -> (ResetIssue, MailedReset) {
    let expires_at = now.saturating_add(9);
    let by_admin = db
        .issue_password_reset(
            &login(name),
            &hash(90),
            Some((1, "user:1/session")),
            expires_at,
            now,
        )
        .unwrap();
    let by_mail = db
        .issue_password_reset_for_mail(
            &Identifier::Login(login(name)),
            &hash(91),
            expires_at,
            now,
            0,
        )
        .unwrap();
    (by_admin, by_mail)
}

/// The mark comes with every way out of the role, stays through every other change and goes only
/// with a promotion (then the role itself protects the account) or by the operator.
#[test]
fn an_account_that_was_an_admin_stays_marked() {
    let (_dir, db) = db();
    let _root = person(&db, "root", Role::Admin);
    let _alice = person(&db, "alice", Role::User);
    let mark = |db: &Database| read(db, "alice").admin_until;
    for (at, spec, expected) in [
        (1, MODERATOR, None),
        (2, USER, None),
        (3, ADMIN, None),
        (4, off(Role::Admin), None),
        (5, off(Role::User), Some(5)),
        (6, USER, Some(5)),
        (7, MODERATOR, Some(5)),
        (8, USER, Some(5)),
        (9, ADMIN, None),
        (10, MODERATOR, Some(10)),
    ] {
        put_at(&db, "alice", spec, at);
        assert_eq!(mark(&db), expected, "{at}");
    }
    assert_eq!(
        asked(&db, "alice", LATER),
        (ResetIssue::FormerAdmin, MailedReset::AdminAccount)
    );
    // The operator's link works, for the marked account as for an admin.
    let user = read(&db, "alice").user;
    assert_eq!(
        db.issue_password_reset(&login("alice"), &hash(92), None, LATER + 9, LATER)
            .unwrap(),
        ResetIssue::Issued(user.clone())
    );
    assert_eq!(
        db.redeem_password_reset(&hash(92), "another-stored-password", false, LATER)
            .unwrap(),
        Some(user)
    );
    assert_eq!(
        mark(&db),
        Some(10),
        "a new password says nothing about the past"
    );
}

/// A link that is there although the account is marked (a row of an older build) opens nothing.
#[test]
fn a_link_that_is_not_the_operators_does_not_reach_a_marked_account() {
    let (_dir, db) = db();
    let root = person(&db, "root", Role::Admin);
    let alice = person(&db, "alice", Role::User);
    let _issued = db
        .issue_password_reset(&login("alice"), &hash(93), Some((root.id, "a")), LATER, NOW)
        .unwrap();
    assert!(db.password_reset_target(&hash(93), NOW).unwrap().is_some());
    let _rows = db
        .lock()
        .unwrap()
        .execute("UPDATE users SET admin_until = 1 WHERE id = ?1", [alice.id])
        .unwrap();
    assert_eq!(db.password_reset_target(&hash(93), NOW).unwrap(), None);
    assert_eq!(
        db.redeem_password_reset(&hash(93), "x", false, NOW)
            .unwrap(),
        None
    );
}

#[test]
fn the_operator_takes_the_mark_away() {
    let (_dir, db) = db();
    let _root = person(&db, "root", Role::Admin);
    let alice = person(&db, "alice", Role::Admin);
    let _robot = db
        .create_user("robot", UserKind::Service, Role::User, None, NOW)
        .unwrap();
    put_at(&db, "alice", USER, NOW);
    let rows = db.audit_log().unwrap().len();
    let allow =
        |name: &str, dry_run: bool| db.allow_reset_links(&login(name), &ctx(dry_run)).unwrap();
    let (change, account) = allow("alice", true).unwrap();
    assert_eq!((change, account.admin_until), (Change::Updated, None));
    assert_eq!(read(&db, "alice").admin_until, Some(NOW), "a dry run");
    assert_eq!(db.audit_log().unwrap().len(), rows);
    let (change, account) = allow("alice", false).unwrap();
    assert_eq!(change, Change::Updated);
    assert_eq!(account, read(&db, "alice"));
    assert_eq!((account.admin_until, account.updated_at), (None, LATER));
    let audited = [format!(" user.reset_allowed user:{} >", alice.id)];
    assert_eq!(trail(&db, rows), audited);
    let (change, account) = allow("alice", false).unwrap();
    assert_eq!((change, account.updated_at), (Change::Unchanged, LATER));
    assert_eq!(trail(&db, rows), audited, "nothing to tell");
    assert!(allow("robot", false).is_none() && allow("nobody", false).is_none());
    assert!(matches!(
        asked(&db, "alice", LATER).0,
        ResetIssue::Issued(_)
    ));
}

/// Only an admin invites, so the invitations of an admin go with the role, whatever made them; those
/// of others stay. The same for a service account.
#[test]
fn a_lower_role_takes_the_invitations_along() {
    let (_dir, db) = db();
    let root = person(&db, "root", Role::Admin);
    let alice = person(&db, "alice", Role::Admin);
    let service = db
        .create_user("robot", UserKind::Service, Role::Admin, None, NOW)
        .unwrap();
    for (byte, by, actor) in [
        (60, root.id, "user:1/session"),
        (61, alice.id, "user:2/session"),
        (62, alice.id, "user:2/token:9"),
        (63, service.id, "user:3/token:8"),
    ] {
        let _id = db
            .create_invitation(&hash(byte), None, Some((by, actor)), LATER + 9, NOW)
            .unwrap();
    }
    let ended = done(&put(&db, "alice", MODERATOR));
    assert_eq!(ended.invitations, 2);
    let role = |role| {
        let _written = db
            .put_service_account(
                &login("robot"),
                role,
                &Preconditions::default(),
                &ctx(false),
            )
            .unwrap();
        count(
            &db,
            "SELECT COUNT(*) FROM invitations WHERE created_by = ?1",
            service.id,
        )
    };
    assert_eq!(role(Role::Admin), 1, "the same role");
    assert_eq!(role(Role::User), 0);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM invitations WHERE id > ?1", 0),
        1,
        "the one of root"
    );
}
