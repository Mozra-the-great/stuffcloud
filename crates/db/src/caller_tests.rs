//! Tests of [`crate::caller`].

use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, Timeouts, UserKind};
use stuffcloud_core::token::Token;

use super::*;
use crate::store::{Preconditions, WriteContext};
use crate::{IssuedSecret, NewSession, Session, TokenFields, TokenWrite, User, token_hash};

const T: Timeouts = Timeouts {
    idle_ms: 1_000,
    absolute_ms: 10_000,
};

const NOW: i64 = 1_800_000_000_000;

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("caller.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

fn person(db: &Database, login: &str) -> User {
    db.create_user(login, UserKind::Person, Role::Admin, None, 1)
        .unwrap()
}

fn session(db: &Database, user: &User, byte: u8) -> Session {
    db.create_session(
        &NewSession {
            user_id: user.id,
            token_hash: hash(byte),
            csrf_hash: hash(byte.wrapping_add(100)),
            replaces: None,
            max_per_user: None,
        },
        &T,
        NOW,
    )
    .unwrap()
}

fn of(session: &Session) -> Credential {
    Credential::Session(ActingSession {
        id: session.id,
        token_hash: session.token_hash,
        expires_at: NOW + T.absolute_ms,
    })
}

/// A token of `user` that expires at `NOW + 5_000`, with the secret of `byte`.
fn token(db: &Database, user: &User, byte: u8) -> Credential {
    let written = db
        .put_token(
            user.id,
            &format!("token-{byte}"),
            &TokenFields {
                scopes: Scopes::none(),
                expires_at: Some(NOW + 5_000),
                issued_by: None,
            },
            &IssuedSecret {
                hash: hash(byte),
                prefix: "sct_00000000".to_owned(),
            },
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap();
    let TokenWrite::Written(written) = written else {
        panic!("{written:?}");
    };
    Credential::Token(ActingToken {
        id: written.current.id,
        hash: hash(byte),
    })
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: Some("user:1".to_owned()),
        dry_run,
    }
}

/// Writes a resource as `credential` at `now`.
fn write(db: &Database, credential: Credential, now: i64, dry_run: bool) -> Result<(), DbError> {
    db.acting_as(credential, now)
        .put(
            "settings",
            "probe",
            "{}",
            &Preconditions::default(),
            &ctx(dry_run),
        )
        .map(|_outcome| ())
}

/// The write is refused for `kind`, as a dry run too, and nothing changed.
fn assert_ended(db: &Database, credential: Credential, now: i64, kind: CredentialKind) {
    let audit = db.audit_log().unwrap();
    let stored = db.get("settings", "probe").unwrap();
    for dry_run in [false, true] {
        match write(db, credential, now, dry_run) {
            Err(DbError::CredentialEnded(found)) => assert_eq!(found, kind),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(db.audit_log().unwrap(), audit);
    assert_eq!(db.get("settings", "probe").unwrap(), stored);
}

#[test]
fn a_session_writes_until_it_ends() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let first = session(&db, &alice, 1);
    let second = session(&db, &alice, 2);
    write(&db, of(&first), NOW, true).unwrap();
    assert_eq!(db.get("settings", "probe").unwrap(), None);
    write(&db, of(&first), NOW, false).unwrap();
    assert!(db.end_session(first.id, NOW).unwrap());
    assert_ended(&db, of(&first), NOW, CredentialKind::Session);
    // The other session of the account is not affected, and neither is a plain handle.
    write(&db, of(&second), NOW, false).unwrap();
    let _outcome = db
        .put(
            "settings",
            "probe",
            "{}",
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap();
}

#[test]
fn a_session_is_bound_to_the_token_the_request_presented() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let old = session(&db, &alice, 1);
    assert!(db.rotate_session(old.id, &hash(3), &hash(4), NOW).unwrap());
    assert_ended(&db, of(&old), NOW, CredentialKind::Session);
    let rotated = Session {
        token_hash: hash(3),
        ..old.clone()
    };
    write(&db, of(&rotated), NOW, false).unwrap();
    // The right token with the id of another session is no credential either.
    let other = session(&db, &alice, 2);
    let mixed = Session {
        id: other.id,
        ..rotated
    };
    assert_ended(&db, of(&mixed), NOW, CredentialKind::Session);
}

#[test]
fn a_session_ends_at_its_absolute_timeout() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let credential = of(&session(&db, &alice, 1));
    let end = NOW + T.absolute_ms;
    write(&db, credential, end - 1, false).unwrap();
    assert_ended(&db, credential, end, CredentialKind::Session);
    assert_ended(&db, credential, end + 1, CredentialKind::Session);
}

#[test]
fn a_token_writes_until_it_is_revoked_rotated_or_expired() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let first = token(&db, &alice, 1);
    write(&db, first, NOW + 4_999, false).unwrap();
    assert_ended(&db, first, NOW + 5_000, CredentialKind::Token);
    // Rewritten with another secret: the old one is no credential.
    let _rotated = db
        .rotate_token(
            alice.id,
            "token-1",
            &IssuedSecret {
                hash: hash(9),
                prefix: "sct_00000000".to_owned(),
            },
            None,
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap();
    assert_ended(&db, first, NOW, CredentialKind::Token);
    let second = token(&db, &alice, 2);
    write(&db, second, NOW, false).unwrap();
    let _revoked = db.revoke_all_tokens(alice.id, &ctx(false)).unwrap();
    assert_ended(&db, second, NOW, CredentialKind::Token);
}

/// The handle shares the connection: what it writes is there for the plain one, and a write that
/// is no resource (a session's own CSRF token) is checked too.
#[test]
fn the_handle_is_the_same_database_and_checks_every_kind_of_write() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let session = session(&db, &alice, 1);
    let acting = db.acting_as(of(&session), NOW);
    assert!(acting.set_session_csrf(session.id, &hash(7)).unwrap());
    let _ended = acting
        .set_password(alice.id, "phc", Some(session.id), NOW)
        .unwrap();
    assert_eq!(db.password_hash(alice.id).unwrap().as_deref(), Some("phc"));
    assert!(acting.end_session(session.id, NOW).unwrap());
    assert!(matches!(
        acting.set_session_csrf(session.id, &hash(8)),
        Err(DbError::CredentialEnded(CredentialKind::Session))
    ));
    assert!(matches!(
        acting.end_user_sessions(alice.id, Some("user:1"), NOW),
        Err(DbError::CredentialEnded(CredentialKind::Session))
    ));
    // Reads stay possible.
    assert_eq!(
        acting.password_hash(alice.id).unwrap().as_deref(),
        Some("phc")
    );
}

/// Every write of the crate opens its transaction in `Database::begin`. The two others: the lookup
/// that settles a session (it *is* the authentication) and the migrations.
#[test]
fn write_transactions_are_opened_in_one_place() {
    for (name, source, allowed) in [
        ("accounts", include_str!("accounts.rs"), 0),
        ("auth", include_str!("auth.rs"), 1),
        ("caller", include_str!("caller.rs"), 1),
        ("second_factor", include_str!("second_factor.rs"), 0),
        ("store", include_str!("store.rs"), 0),
        ("tokens", include_str!("tokens.rs"), 0),
    ] {
        assert_eq!(
            source.matches("TransactionBehavior::Immediate").count(),
            allowed,
            "{name}"
        );
        // No write outside a transaction, and none in a deferred one opened another way.
        assert!(!source.contains("lock()?.execute"), "{name}");
        assert!(!source.contains("conn.transaction()"), "{name}");
    }
}
