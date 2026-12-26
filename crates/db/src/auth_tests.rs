//! Tests of [`crate::auth`].

use stuffcloud_core::session::{Role, SessionAge, Timeouts, UserKind};
use stuffcloud_core::token::Token;

use super::*;
use crate::{Along, AuditEntry, BUSY_TIMEOUT};

impl Database {
    /// Logout everywhere that takes nothing else along; returns how many sessions ended.
    pub(crate) fn end_user_sessions(
        &self,
        user_id: i64,
        actor: Option<&str>,
        now: i64,
    ) -> Result<usize, DbError> {
        let ended = self.sign_out_everywhere(user_id, Along::default(), (actor, None), now)?;
        assert_eq!((ended.tokens, ended.edit_links), (vec![], 0));
        Ok(ended.sessions)
    }
}

const T: Timeouts = Timeouts {
    idle_ms: 10 * TOUCH_INTERVAL_MS,
    absolute_ms: 100 * TOUCH_INTERVAL_MS,
};

type Row = (Option<String>, String, String, String);

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("auth.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

fn person(db: &Database, login: &str, role: Role) -> User {
    db.create_user(login, UserKind::Person, role, None, 1)
        .unwrap()
}

fn login(db: &Database, user: &User, token: u8, now: i64) -> Session {
    db.create_session(
        &NewSession {
            user_id: user.id,
            token_hash: hash(token),
            csrf_hash: hash(token.wrapping_add(100)),
            replaces: None,
            max_per_user: None,
        },
        &T,
        now,
    )
    .unwrap()
}

fn security(db: &Database) -> Vec<Row> {
    db.audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.category == "security")
        .map(
            |AuditEntry {
                 actor,
                 action,
                 kind,
                 key,
                 ..
             }| (actor, action, kind, key),
        )
        .collect()
}

fn row(actor: Option<&str>, action: &str, kind: &str, key: i64) -> Row {
    (
        actor.map(str::to_owned),
        action.to_owned(),
        kind.to_owned(),
        key.to_string(),
    )
}

fn active(lookup: SessionLookup) -> Session {
    match lookup {
        SessionLookup::Active(session) => session,
        other => panic!("{other:?}"),
    }
}

#[test]
fn hashes_and_actors() {
    let a = hash(1);
    assert_ne!(a, hash(2));
    assert_eq!(a, hash(1));
    // SHA-256 of 32 zero bytes.
    assert_eq!(
        crate::migrate::hex(&*token_hash(&Token::from_bytes([0; 32]))),
        "66687aadf862bd776c8fc18b8e9f8e20089714856ee233b3902a591d0d5f2925"
    );
    assert_eq!(actor(42), "user:42");
    assert_eq!(session_actor(42), "user:42/session");
    assert_eq!(token_actor(42, 7), "user:42/token:7");
    // The credential tells a session from a token, and one token from another.
    assert_ne!(session_actor(42), token_actor(42, 7));
    assert_ne!(token_actor(42, 7), token_actor(42, 8));
    assert_ne!(token_actor(42, 7), token_actor(43, 7));
    assert!(matches!(hash_from(&[0; 31]), Err(DbError::Corrupt(_))));
    assert_eq!(hash_from(&[7; 32]).unwrap(), [7; 32].into());
}

/// What a session began goes on with a new token of it, and with nothing else.
#[test]
fn a_session_goes_on_until_it_ends() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let session = login(&db, &alice, 1, 1_000);
    let holds = |session: &Session, now| db.session_goes_on(session, &T, now).unwrap();
    assert!(holds(&session, 1_000));
    // A step-up gives it a new token.
    assert!(
        db.rotate_session(session.id, &hash(2), &hash(3), 1_500)
            .unwrap()
    );
    assert!(holds(&session, 1_500));
    // It is no use of the session.
    assert!(holds(&session, 1_500 + T.idle_ms - 1));
    assert!(!holds(&session, 1_500 + T.idle_ms));
    let sql = |statement: &str| {
        let changed = db.lock().unwrap().execute(statement, []).unwrap();
        assert_eq!(changed, 1);
    };
    sql("UPDATE sessions SET last_seen_at = 9000000000000");
    assert!(holds(&session, 1_000 + T.absolute_ms - 1));
    assert!(!holds(&session, 1_000 + T.absolute_ms));
    sql("UPDATE sessions SET last_seen_at = 1000");
    // One of somebody else.
    let mut other = session.clone();
    other.user.id += 1;
    assert!(!holds(&other, 1_500));
    sql("UPDATE users SET disabled_at = 1200");
    assert!(!holds(&session, 1_500));
    sql("UPDATE users SET disabled_at = NULL");
    assert!(holds(&session, 1_500));
    // The next login has another number, also when this one was the last.
    assert!(db.end_session(session.id, 1_500).unwrap());
    let next = login(&db, &alice, 1, 1_000);
    assert!(!holds(&session, 1_500));
    assert!(holds(&next, 1_500));
}

#[test]
fn users_are_created_read_and_audited() {
    let (_dir, db) = db();
    let user = db
        .create_user("alice", UserKind::Person, Role::Admin, Some("bootstrap"), 5)
        .unwrap();
    assert_eq!(
        user,
        User {
            id: user.id,
            login: "alice".to_owned(),
            kind: UserKind::Person,
            role: Role::Admin,
            created_at: 5
        }
    );
    assert_eq!(db.user(user.id).unwrap(), Some(user.clone()));
    assert_eq!(db.user(user.id + 1).unwrap(), None);
    assert!(
        db.create_user("alice", UserKind::Service, Role::User, None, 6)
            .is_err()
    );
    assert_eq!(
        security(&db),
        vec![row(Some("bootstrap"), "user.created", USER_KIND, user.id)]
    );
    assert_eq!(db.audit_log().unwrap()[0].at, 5);
}

#[test]
fn corrupt_rows_are_errors() {
    let (_dir, db) = db();
    let user = person(&db, "a", Role::User);
    assert!(matches!(
        user_from(1, "x".to_owned(), "robot", "user", 0),
        Err(DbError::Corrupt("unknown account kind"))
    ));
    assert!(matches!(
        user_from(1, "x".to_owned(), "person", "root", 0),
        Err(DbError::Corrupt("unknown role"))
    ));
    assert!(user_from(1, "x".to_owned(), "service", "moderator", 0).is_ok());
    // A value the CHECK constraint refuses can only come from a hand-edited file.
    {
        let conn = db.lock().unwrap();
        conn.execute_batch("PRAGMA ignore_check_constraints = ON")
            .unwrap();
        let _ = conn
            .execute("UPDATE users SET role = 'root' WHERE id = ?1", [user.id])
            .unwrap();
    }
    assert!(matches!(
        db.user(user.id),
        Err(DbError::Corrupt("unknown role"))
    ));
}

#[test]
fn a_session_is_created_found_and_touched() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = login(&db, &user, 1, 1000);
    assert_eq!(session.user, user);
    assert_eq!(session.csrf_hash, hash(101));
    assert_eq!((session.created_at, session.last_seen_at), (1000, 1000));
    assert_eq!(db.session_count(user.id).unwrap(), 1);

    // Within the touch interval nothing is written.
    let early = 1000 + TOUCH_INTERVAL_MS - 1;
    assert_eq!(
        active(db.find_session(&hash(1), &T, early).unwrap()),
        session
    );
    // At the interval the use is recorded, and kept until the next interval.
    let at = 1000 + TOUCH_INTERVAL_MS;
    assert_eq!(
        active(db.find_session(&hash(1), &T, at).unwrap()).last_seen_at,
        at
    );
    assert_eq!(
        active(db.find_session(&hash(1), &T, at + 1).unwrap()).last_seen_at,
        at
    );
    assert_eq!(
        db.find_session(&hash(2), &T, at).unwrap(),
        SessionLookup::Unknown
    );
    assert_eq!(
        security(&db)[1],
        row(
            Some(&actor(user.id)),
            "session.created",
            SESSION_KIND,
            session.id
        )
    );
}

/// A second connection that holds SQLite's write lock until it is dropped or committed.
fn hold_write_lock(dir: &tempfile::TempDir) -> Connection {
    let other = Connection::open(dir.path().join("auth.sqlite3")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    other
}

fn is_busy(error: &DbError) -> bool {
    matches!(
        error,
        DbError::Sqlite(rusqlite::Error::SqliteFailure(failure, _))
            if failure.code == rusqlite::ErrorCode::DatabaseBusy
    )
}

/// How long the connection of `db` waits for a lock, in milliseconds.
fn busy_timeout(db: &Database) -> i64 {
    db.lock()
        .unwrap()
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap()
}

/// A lookup that must not wait, whatever it finds, and the errors it noted. The timeout of the
/// connection is the usual one afterwards.
fn look_up(db: &Database, token: u8, now: i64) -> (SessionLookup, Vec<String>) {
    let mut noted = Vec::new();
    let started = std::time::Instant::now();
    let found = db
        .find_session_noting(&hash(token), &T, now, |error| noted.push(error.to_string()))
        .unwrap();
    assert!(started.elapsed() < BUSY_TIMEOUT);
    assert_eq!(busy_timeout(db), 5000);
    (found, noted)
}

const LOCKED: &str = "sqlite: database is locked";

/// #348: while another process held the write lock, a session whose last use was due to be recorded
/// waited five seconds for it, and everybody else for the connection.
#[test]
fn a_locked_database_does_not_hold_up_a_session() {
    let (dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = login(&db, &user, 1, 0);
    let _rows = db
        .lock()
        .unwrap()
        .execute("UPDATE sessions SET stepped_up_at = 7", [])
        .unwrap();
    let other = hold_write_lock(&dir);
    // It is valid all the same, with what the read found; every later lookup tries again.
    for now in [TOUCH_INTERVAL_MS, TOUCH_INTERVAL_MS + 1, T.idle_ms - 1] {
        let (found, noted) = look_up(&db, 1, now);
        let found = active(found);
        assert_eq!((found.id, found.last_seen_at), (session.id, 0));
        assert_eq!(found.stepped_up_at, Some(7), "a proof of the past stays");
        assert_eq!(noted, [LOCKED]);
    }
    // Nothing to write, nothing to note.
    assert_eq!(
        look_up(&db, 1, TOUCH_INTERVAL_MS - 1).1,
        Vec::<String>::new()
    );
    assert_eq!(look_up(&db, 2, 0), (SessionLookup::Unknown, Vec::new()));
    // A session in use ends early when no use could be recorded for the whole idle timeout.
    assert_eq!(
        look_up(&db, 1, T.idle_ms).0,
        SessionLookup::Expired(SessionAge::IdleExpired)
    );
    other.execute_batch("ROLLBACK").unwrap();
    let (found, noted) = look_up(&db, 1, T.idle_ms - 1);
    assert_eq!(active(found).last_seen_at, T.idle_ms - 1);
    assert_eq!(noted, Vec::<String>::new());
}

/// #357: a use recorded while the clock ran ahead would extend the idle timeout by as much. The next
/// lookup puts it right, once.
#[test]
fn a_last_use_from_the_future_does_not_extend_the_idle_timeout() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let _made = login(&db, &user, 1, 0);
    let ahead = 5 * TOUCH_INTERVAL_MS;
    let seen = |now: i64| active(look_up(&db, 1, now).0).last_seen_at;
    assert_eq!(seen(ahead), ahead);
    // As far ahead as the interval: left alone.
    assert_eq!(seen(ahead - TOUCH_INTERVAL_MS), ahead);
    let corrected = ahead - TOUCH_INTERVAL_MS - 1;
    assert_eq!(seen(corrected), corrected);
    assert_eq!(seen(corrected + 1), corrected, "no write at every request");
    assert_eq!(
        look_up(&db, 1, corrected + T.idle_ms).0,
        SessionLookup::Expired(SessionAge::IdleExpired)
    );
}

/// #43: a session that was made while the clock ran ahead would live longer by as much. More than a minute
/// ahead it is over, at the lookup, for a request that still runs, and also while nothing can be written.
#[test]
fn a_session_from_the_future_is_over() {
    let made_at = 5 * TOUCH_INTERVAL_MS;
    let corrected = made_at - 60_001;
    let (dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let made = login(&db, &user, 1, made_at);
    // As far ahead as the tolerance: a small correction of the clock ends nothing.
    assert!(db.session_goes_on(&made, &T, corrected + 1).unwrap());
    let kept = active(db.find_session(&hash(1), &T, corrected + 1).unwrap());
    assert_eq!(kept.id, made.id);
    assert!(!db.session_goes_on(&made, &T, corrected).unwrap());
    let over = SessionLookup::Expired(SessionAge::AbsoluteExpired);
    let other = hold_write_lock(&dir);
    assert_eq!(
        look_up(&db, 1, corrected),
        (over.clone(), vec![LOCKED.to_owned()])
    );
    other.execute_batch("ROLLBACK").unwrap();
    assert_eq!(look_up(&db, 1, corrected), (over, Vec::new()));
    assert!(security(&db).contains(&row(None, "session.expired", SESSION_KIND, made.id)));
    // It is gone, so it does not wake up when its time comes.
    assert_eq!(
        db.find_session(&hash(1), &T, made_at).unwrap(),
        SessionLookup::Unknown
    );
}

/// #43: nobody looks up a session that is not used, so the purge ends it: the periodic one those of
/// everybody, a login those of its account.
#[test]
fn a_purge_ends_the_sessions_from_the_future() {
    let made_at = 5 * TOUCH_INTERVAL_MS;
    for (now, left) in [(made_at - 60_000, 1), (made_at - 60_001, 0)] {
        let (_dir, db) = db();
        let alice = person(&db, "alice", Role::User);
        let bob = person(&db, "bob", Role::User);
        let future = login(&db, &alice, 1, made_at);
        let of_bob = login(&db, &bob, 2, made_at);
        // The login of Bob ends his own only.
        let new = login(&db, &bob, 3, now);
        let kept = if left == 1 {
            vec![of_bob.id, new.id]
        } else {
            vec![new.id]
        };
        assert_eq!(db.session_ids(bob.id).unwrap(), kept, "{now}");
        assert_eq!(db.session_count(alice.id).unwrap(), 1);
        let purged = db.purge_expired_sessions(&T, now).unwrap();
        assert_eq!(purged, 1 - left, "{now}");
        assert_eq!(db.session_count(alice.id).unwrap(), left, "{now}");
        assert_eq!(
            security(&db).contains(&row(None, "session.expired", SESSION_KIND, future.id)),
            left == 0
        );
    }
}

/// An event that somebody can repeat has one row a minute for each action, kind and key; one from the
/// future holds nothing back.
#[test]
fn a_sparse_row_comes_once_a_minute() {
    let (_dir, db) = db();
    let note = |now: i64, action: &str, kind: &str, key: &str| {
        let mut conn = db.lock().unwrap();
        let tx = db.begin(&mut conn).unwrap();
        let is_new = audit_sparsely(&tx, now, Some("user:1"), action, kind, key).unwrap();
        tx.commit().unwrap();
        is_new
    };
    let at = 10_000_000;
    assert!(note(at, "a", "user", "1"));
    assert!(!note(at, "a", "user", "1"));
    assert!(!note(at + 59_999, "a", "user", "1"));
    // Another action, kind or key has a row of its own.
    assert!(note(at, "b", "user", "1"));
    assert!(note(at, "a", "session", "1"));
    assert!(note(at, "a", "user", "2"));
    assert!(note(at + 60_000, "a", "user", "1"));
    // The clock is set back: within the tolerance the last row counts, further away it does not.
    assert!(!note(at - 60_000, "a", "user", "1"));
    assert!(note(at - 60_001, "a", "user", "1"));
    let rows = security(&db);
    let wanted = row(Some("user:1"), "a", "user", 1);
    assert_eq!(rows.iter().filter(|found| **found == wanted).count(), 3);
}

/// #348: an expired session is refused although its row cannot be deleted, each time, and the
/// first lookup that gets the lock deletes and audits it.
#[test]
fn an_expired_session_is_refused_while_the_database_is_locked() {
    let (dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let idle = login(&db, &user, 1, 0);
    let expired = |db: &Database| {
        security(db)
            .iter()
            .filter(|entry| **entry == row(None, "session.expired", SESSION_KIND, idle.id))
            .count()
    };
    let other = hold_write_lock(&dir);
    for now in [T.idle_ms, T.idle_ms + 1] {
        assert_eq!(
            look_up(&db, 1, now),
            (
                SessionLookup::Expired(SessionAge::IdleExpired),
                vec![LOCKED.to_owned()]
            )
        );
    }
    other.execute_batch("ROLLBACK").unwrap();
    assert_eq!(expired(&db), 0);
    assert_eq!(
        look_up(&db, 1, T.idle_ms + 2),
        (SessionLookup::Expired(SessionAge::IdleExpired), Vec::new())
    );
    assert_eq!(expired(&db), 1);
    assert_eq!(
        look_up(&db, 1, T.idle_ms + 2),
        (SessionLookup::Unknown, Vec::new())
    );
}

/// #348: a login or a step-up from the future counts for nothing also when it cannot be withdrawn,
/// and the first lookup that gets the lock withdraws it for good.
#[test]
fn a_proof_from_the_future_counts_for_nothing_while_the_database_is_locked() {
    for (login_at, stepped_up_at) in [(500, None), (100, Some(500))] {
        let (dir, db) = db();
        let user = person(&db, "alice", Role::User);
        let _made = login(&db, &user, 1, login_at);
        let _rows = db
            .lock()
            .unwrap()
            .execute("UPDATE sessions SET stepped_up_at = ?1", [stepped_up_at])
            .unwrap();
        let other = hold_write_lock(&dir);
        for now in [400, 499] {
            let (found, noted) = look_up(&db, 1, now);
            assert_eq!(active(found).stepped_up_at, Some(NO_PROOF));
            assert_eq!(noted, [LOCKED]);
        }
        other.execute_batch("ROLLBACK").unwrap();
        for now in [499, 501] {
            let (found, noted) = look_up(&db, 1, now);
            assert_eq!(active(found).stepped_up_at, Some(NO_PROOF));
            assert_eq!(noted, Vec::<String>::new());
        }
    }
}

/// #348: only the lookup gives a write up. A rotation that does not get the lock is an error, and
/// neither the old token nor the new one is touched by it.
#[test]
fn a_rotation_is_never_skipped() {
    let (dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = login(&db, &user, 1, 0);
    let other = hold_write_lock(&dir);
    // The lookup before it leaves the patience of the connection as it was, so the rotation waits;
    // the test does not want to.
    let _found = look_up(&db, 1, TOUCH_INTERVAL_MS);
    db.lock()
        .unwrap()
        .busy_timeout(std::time::Duration::ZERO)
        .unwrap();
    let refused = db
        .rotate_session(session.id, &hash(2), &hash(3), 5)
        .unwrap_err();
    assert!(is_busy(&refused), "{refused:?}");
    other.execute_batch("ROLLBACK").unwrap();
    assert_eq!(
        db.find_session(&hash(2), &T, 5).unwrap(),
        SessionLookup::Unknown
    );
    assert_eq!(active(db.find_session(&hash(1), &T, 5).unwrap()), session);
}

/// A write that fails for another reason is no reason to refuse a valid session either, as for the
/// use of a token (#306).
#[test]
fn a_failed_write_of_the_last_use_leaves_the_session_valid() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = login(&db, &user, 1, 0);
    db.lock()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER injected BEFORE UPDATE ON sessions
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
        )
        .unwrap();
    let (found, noted) = look_up(&db, 1, TOUCH_INTERVAL_MS);
    assert_eq!(active(found), session);
    assert_eq!(noted, ["sqlite: injected failure"]);
    assert_eq!(
        active(db.find_session(&hash(1), &T, TOUCH_INTERVAL_MS).unwrap()),
        session
    );
}

/// #348: whatever holds the hash of a live credential shows it in no debug output.
#[test]
fn debug_output_shows_no_hash() {
    let secret = TokenHash::from([171; 32]);
    let shown = "TokenHash(<redacted>)";
    assert_eq!(format!("{secret:?}"), shown);
    let acting = crate::ActingToken {
        id: 1,
        hash: secret,
    };
    assert_eq!(
        format!("{acting:?}"),
        format!("ActingToken {{ id: 1, hash: {shown} }}")
    );
    let issued = crate::IssuedSecret {
        hash: secret,
        prefix: "sct_00000000".to_owned(),
    };
    assert_eq!(
        format!("{issued:?}"),
        format!("IssuedSecret {{ hash: {shown}, prefix: \"sct_00000000\" }}")
    );
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = format!("{:?}", login(&db, &user, 1, 0));
    assert_eq!(session.matches(shown).count(), 2, "{session}");
}

#[test]
fn a_lookup_that_writes_nothing_does_not_take_the_write_lock() {
    let (dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = login(&db, &user, 1, 1000);
    let audit_before = db.audit_log().unwrap();
    // Another process (edge) holds the write lock; waiting for it must not be necessary.
    db.lock()
        .unwrap()
        .busy_timeout(std::time::Duration::ZERO)
        .unwrap();
    let other = hold_write_lock(&dir);

    // An unknown token (random cookies) and a fresh session are answered by the read alone.
    assert_eq!(
        db.find_session(&hash(2), &T, 1000).unwrap(),
        SessionLookup::Unknown
    );
    assert_eq!(
        active(
            db.find_session(&hash(1), &T, 1000 + TOUCH_INTERVAL_MS - 1)
                .unwrap()
        ),
        session
    );
    // Recording the use and deleting an expired session need the write lock.
    for now in [1000 + TOUCH_INTERVAL_MS, T.idle_ms + 1000] {
        assert_eq!(look_up(&db, 1, now).1, [LOCKED]);
    }

    other.execute_batch("COMMIT").unwrap();
    assert_eq!(db.audit_log().unwrap(), audit_before, "nothing was written");
    assert_eq!(
        active(
            db.find_session(&hash(1), &T, 1000 + TOUCH_INTERVAL_MS)
                .unwrap()
        )
        .last_seen_at,
        1000 + TOUCH_INTERVAL_MS
    );
}

#[test]
fn the_write_half_looks_the_session_up_again() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = login(&db, &user, 1, 0);
    let mut conn = db.lock().unwrap();
    // The session ended between the read and the write transaction.
    assert_eq!(
        settle_session(&mut conn, &hash(2), &T, 5).unwrap(),
        SessionLookup::Unknown
    );
    // Still there and nothing is due: the row comes back unchanged, nothing is written.
    assert_eq!(
        settle_session(&mut conn, &hash(1), &T, 5).unwrap(),
        SessionLookup::Active(session)
    );
    drop(conn);
    assert_eq!(
        security(&db).len(),
        2,
        "user.created and session.created only"
    );
}

#[test]
fn a_recently_used_session_still_expires_at_the_absolute_timeout() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = login(&db, &user, 1, 0);
    // Used a second ago, so only the absolute timeout is reached and no touch is due.
    let _rows = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE sessions SET last_seen_at = ?1",
            [T.absolute_ms - 1000],
        )
        .unwrap();
    assert_eq!(
        db.find_session(&hash(1), &T, T.absolute_ms - 1).unwrap(),
        SessionLookup::Active(Session {
            last_seen_at: T.absolute_ms - 1000,
            ..session
        })
    );
    assert_eq!(
        db.find_session(&hash(1), &T, T.absolute_ms).unwrap(),
        SessionLookup::Expired(SessionAge::AbsoluteExpired)
    );
    assert_eq!(db.session_count(user.id).unwrap(), 0);
}

#[test]
fn idle_and_absolute_expiry_delete_the_session() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let idle = login(&db, &user, 1, 0);
    let _ = active(db.find_session(&hash(1), &T, T.idle_ms - 1).unwrap());
    // The lookup above recorded a use at idle - 1.
    let idle_end = T.idle_ms - 1 + T.idle_ms;
    assert_eq!(
        db.find_session(&hash(1), &T, idle_end).unwrap(),
        SessionLookup::Expired(SessionAge::IdleExpired)
    );
    assert_eq!(
        db.find_session(&hash(1), &T, idle_end).unwrap(),
        SessionLookup::Unknown
    );

    let busy = login(&db, &user, 2, 0);
    let mut now = 0;
    while now + TOUCH_INTERVAL_MS < T.absolute_ms {
        now += TOUCH_INTERVAL_MS;
        let _ = active(db.find_session(&hash(2), &T, now).unwrap());
    }
    assert_eq!(
        db.find_session(&hash(2), &T, T.absolute_ms).unwrap(),
        SessionLookup::Expired(SessionAge::AbsoluteExpired)
    );
    let log = security(&db);
    assert!(log.contains(&row(None, "session.expired", SESSION_KIND, idle.id)));
    assert!(log.contains(&row(None, "session.expired", SESSION_KIND, busy.id)));
    assert_eq!(db.session_count(user.id).unwrap(), 0);
}

/// The session as the request of a login presents it.
fn presented(session: &Session) -> PresentedSession {
    PresentedSession {
        id: session.id,
        token_hash: session.token_hash,
    }
}

/// #334: a login sent with a token that was rotated away since does not end the session, which is
/// the one of whoever holds the new token.
#[test]
fn a_login_leaves_a_session_that_was_rotated_since_alone() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let old = login(&db, &user, 1, 0);
    assert!(db.rotate_session(old.id, &hash(2), &hash(3), 1).unwrap());
    let replace = |replaced: PresentedSession, byte: u8| {
        let _new = db
            .create_session(
                &NewSession {
                    user_id: user.id,
                    token_hash: hash(byte),
                    csrf_hash: hash(byte + 1),
                    replaces: Some(replaced),
                    max_per_user: None,
                },
                &T,
                2,
            )
            .unwrap();
    };
    let replaced = || {
        security(&db)
            .iter()
            .filter(|entry| format!("{entry:?}").contains("session.replaced"))
            .count()
    };
    replace(presented(&old), 10);
    let rotated = active(db.find_session(&hash(2), &T, 3).unwrap());
    assert_eq!(rotated.id, old.id);
    assert_eq!(replaced(), 0);
    // With the token it has now, it is replaced.
    replace(presented(&rotated), 20);
    assert_eq!(
        db.find_session(&hash(2), &T, 3).unwrap(),
        SessionLookup::Unknown
    );
    assert_eq!(replaced(), 1);
}

/// #331: a login or a step-up made while the clock ran ahead is not worth anything now, and not
/// when the time comes either.
#[test]
fn a_lookup_withdraws_a_proof_from_the_future_for_good() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let made = login(&db, &user, 1, 500);
    let find = |now: i64| active(db.find_session(&hash(1), &T, now).unwrap());
    // On time to the millisecond: nothing is withdrawn, and nothing written.
    assert_eq!(find(500).stepped_up_at, None);
    assert_eq!(find(499).stepped_up_at, Some(NO_PROOF));
    let later = find(501);
    assert_eq!(later.stepped_up_at, Some(NO_PROOF));
    assert_eq!(
        (later.id, later.created_at, later.token_hash),
        (made.id, made.created_at, made.token_hash)
    );
    // A step-up counts again, and one in the future is withdrawn like the login.
    let set = |at: i64| {
        let _rows = db
            .lock()
            .unwrap()
            .execute("UPDATE sessions SET stepped_up_at = ?1", [at])
            .unwrap();
    };
    set(510);
    assert_eq!(find(510).stepped_up_at, Some(510));
    assert_eq!(find(509).stepped_up_at, Some(NO_PROOF));
    assert_eq!(find(520).stepped_up_at, Some(NO_PROOF));
}

#[test]
fn login_replaces_the_presented_session_and_purges_its_expired_ones() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let other = person(&db, "bob", Role::User);
    let stale = login(&db, &other, 9, 0);
    let fresh_other = login(&db, &other, 8, T.idle_ms - 1);
    let old = login(&db, &user, 1, T.idle_ms);
    let new = db
        .create_session(
            &NewSession {
                user_id: user.id,
                token_hash: hash(2),
                csrf_hash: hash(3),
                replaces: Some(presented(&old)),
                max_per_user: None,
            },
            &T,
            T.idle_ms + 1,
        )
        .unwrap();
    assert_ne!(new.id, old.id);
    assert_eq!(
        db.find_session(&hash(1), &T, T.idle_ms + 2).unwrap(),
        SessionLookup::Unknown
    );
    let _ = active(db.find_session(&hash(8), &T, T.idle_ms + 2).unwrap());
    let log = security(&db);
    // Another account's expired session is left to the periodic purge (#307).
    assert!(!log.contains(&row(None, "session.expired", SESSION_KIND, stale.id)));
    assert!(!log.contains(&row(None, "session.expired", SESSION_KIND, fresh_other.id)));
    assert!(log.contains(&row(
        Some(&actor(user.id)),
        "session.replaced",
        SESSION_KIND,
        old.id
    )));
    // Replacing a session that no longer exists writes no row.
    let before = security(&db).len();
    let _ = db
        .create_session(
            &NewSession {
                user_id: user.id,
                token_hash: hash(4),
                csrf_hash: hash(5),
                replaces: Some(presented(&old)),
                max_per_user: None,
            },
            &T,
            T.idle_ms + 3,
        )
        .unwrap();
    assert_eq!(security(&db).len(), before + 1, "only session.created");
}

/// #307: a login purges the expired sessions of its own account only, through the account's
/// index; the other accounts' wait for the periodic purge, so a login never scans every session
/// under the write lock.
#[test]
fn a_login_purges_only_its_own_accounts_expired_sessions() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let expired = login(&db, &alice, 1, 0);
    let edge = login(&db, &alice, 2, 1);
    let others = login(&db, &bob, 3, 0);
    // Last seen at 0 is idle at `idle_ms`; last seen at 1 is not yet.
    let _ = login(&db, &alice, 4, T.idle_ms);
    let log = security(&db);
    assert!(log.contains(&row(None, "session.expired", SESSION_KIND, expired.id)));
    assert!(!log.contains(&row(None, "session.expired", SESSION_KIND, edge.id)));
    assert!(!log.contains(&row(None, "session.expired", SESSION_KIND, others.id)));
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(db.session_count(bob.id).unwrap(), 1);
    // The absolute timeout counts the same way.
    let absolute_only = Timeouts {
        idle_ms: T.absolute_ms * 2,
        absolute_ms: T.absolute_ms,
    };
    let carol = person(&db, "carol", Role::User);
    let old = db
        .create_session(
            &NewSession {
                user_id: carol.id,
                token_hash: hash(5),
                csrf_hash: hash(6),
                replaces: None,
                max_per_user: None,
            },
            &absolute_only,
            0,
        )
        .unwrap();
    let young = db
        .create_session(
            &NewSession {
                user_id: carol.id,
                token_hash: hash(7),
                csrf_hash: hash(8),
                replaces: None,
                max_per_user: None,
            },
            &absolute_only,
            1,
        )
        .unwrap();
    let _ = db
        .create_session(
            &NewSession {
                user_id: carol.id,
                token_hash: hash(9),
                csrf_hash: hash(10),
                replaces: None,
                max_per_user: None,
            },
            &absolute_only,
            T.absolute_ms,
        )
        .unwrap();
    let log = security(&db);
    assert!(log.contains(&row(None, "session.expired", SESSION_KIND, old.id)));
    assert!(!log.contains(&row(None, "session.expired", SESSION_KIND, young.id)));
    // The periodic purge takes what the logins left: bob's session, and alice's and carol's that
    // have idled since (last seen at 1). Carol's younger one begins days after this moment (#43).
    assert_eq!(db.purge_expired_sessions(&T, T.idle_ms + 1).unwrap(), 4);
    let log = security(&db);
    assert!(log.contains(&row(None, "session.expired", SESSION_KIND, others.id)));
    assert!(log.contains(&row(None, "session.expired", SESSION_KIND, edge.id)));
    assert!(log.contains(&row(None, "session.expired", SESSION_KIND, young.id)));
}

#[test]
fn purge_boundaries() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let _ = login(&db, &user, 1, 0);
    assert_eq!(db.purge_expired_sessions(&T, T.idle_ms - 1).unwrap(), 0);
    assert_eq!(db.purge_expired_sessions(&T, T.idle_ms).unwrap(), 1);
    let long = Timeouts {
        idle_ms: T.absolute_ms * 2,
        absolute_ms: T.absolute_ms,
    };
    let _ = login(&db, &user, 2, 0);
    assert_eq!(
        db.purge_expired_sessions(&long, T.absolute_ms - 1).unwrap(),
        0
    );
    assert_eq!(db.purge_expired_sessions(&long, T.absolute_ms).unwrap(), 1);
}

#[test]
fn sessions_need_a_person() {
    let (_dir, db) = db();
    let robot = db
        .create_user("robot", UserKind::Service, Role::Admin, None, 1)
        .unwrap();
    let new = |user_id| NewSession {
        user_id,
        token_hash: hash(1),
        csrf_hash: hash(2),
        replaces: None,
        max_per_user: None,
    };
    assert!(matches!(
        db.create_session(&new(robot.id), &T, 2),
        Err(DbError::NoInteractiveLogin(id)) if id == robot.id
    ));
    assert!(matches!(
        db.create_session(&new(999), &T, 2),
        Err(DbError::UnknownUser(999))
    ));
    assert_eq!(db.session_count(robot.id).unwrap(), 0);
}

#[test]
fn rotation_changes_the_tokens_but_keeps_the_age() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = login(&db, &user, 1, 0);
    assert!(
        db.rotate_session(session.id, &hash(2), &hash(3), 50)
            .unwrap()
    );
    assert_eq!(
        db.find_session(&hash(1), &T, 60).unwrap(),
        SessionLookup::Unknown
    );
    let found = active(db.find_session(&hash(2), &T, 60).unwrap());
    assert_eq!(found.id, session.id);
    assert_eq!(found.created_at, 0);
    assert_eq!(found.last_seen_at, 50);
    assert_eq!(found.csrf_hash, hash(3));
    assert!(
        !db.rotate_session(session.id + 1, &hash(4), &hash(5), 70)
            .unwrap()
    );
    assert_eq!(
        security(&db).last().unwrap(),
        &row(
            Some(&actor(user.id)),
            "session.rotated",
            SESSION_KIND,
            session.id
        )
    );
}

#[test]
fn csrf_rebinding() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let session = login(&db, &user, 1, 0);
    let before = security(&db);
    assert!(db.set_session_csrf(session.id, &hash(7)).unwrap());
    assert!(!db.set_session_csrf(session.id + 1, &hash(7)).unwrap());
    assert_eq!(
        active(db.find_session(&hash(1), &T, 1).unwrap()).csrf_hash,
        hash(7)
    );
    assert_eq!(security(&db), before, "not a security event");
}

#[test]
fn logout_and_logout_everywhere() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let one = login(&db, &alice, 1, 0);
    let _two = login(&db, &alice, 2, 0);
    let _three = login(&db, &alice, 3, 0);
    let _bobs = login(&db, &bob, 4, 0);
    assert!(db.end_session(one.id, 10).unwrap());
    assert!(!db.end_session(one.id, 11).unwrap());
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(
        db.end_user_sessions(alice.id, Some(&actor(alice.id)), 12)
            .unwrap(),
        2
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    assert_eq!(db.session_count(bob.id).unwrap(), 1);
    let log = security(&db);
    assert!(log.contains(&row(
        Some(&actor(alice.id)),
        "session.ended",
        SESSION_KIND,
        one.id
    )));
    assert_eq!(
        log.last().unwrap(),
        &row(
            Some(&actor(alice.id)),
            "session.ended_all",
            USER_KIND,
            alice.id
        )
    );
    // Nothing left to end: no row.
    assert_eq!(db.end_user_sessions(alice.id, None, 13).unwrap(), 0);
    assert_eq!(security(&db), log);
}

#[test]
fn a_role_change_ends_every_session() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let _ = login(&db, &alice, 1, 0);
    let _ = login(&db, &alice, 2, 0);
    let _ = login(&db, &bob, 3, 0);
    let admin = Some("user:99");
    let audit_before = security(&db).len();
    assert_eq!(
        db.set_role(alice.id, Role::User, admin, 5).unwrap(),
        RoleChange {
            previous: Role::User,
            ended_sessions: 0
        }
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(security(&db).len(), audit_before, "unchanged role");
    assert_eq!(
        db.set_role(alice.id, Role::Admin, admin, 6).unwrap(),
        RoleChange {
            previous: Role::User,
            ended_sessions: 2
        }
    );
    assert_eq!(db.user(alice.id).unwrap().unwrap().role, Role::Admin);
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    assert_eq!(db.session_count(bob.id).unwrap(), 1);
    let log = security(&db);
    assert_eq!(
        log[audit_before..].to_vec(),
        vec![
            row(admin, "user.role_changed", USER_KIND, alice.id),
            row(admin, "session.ended_by_role_change", USER_KIND, alice.id),
        ]
    );
    // A change without sessions writes only the role row.
    assert_eq!(
        db.set_role(alice.id, Role::Moderator, admin, 7)
            .unwrap()
            .ended_sessions,
        0
    );
    assert_eq!(security(&db).len(), log.len() + 1);
    assert!(matches!(
        db.set_role(999, Role::Admin, admin, 8),
        Err(DbError::UnknownUser(999))
    ));
}

#[test]
fn audit_rows_hold_no_personal_data() {
    let (_dir, db) = db();
    let user = db
        .create_user("alice.secret", UserKind::Person, Role::User, None, 1)
        .unwrap();
    let session = login(&db, &user, 1, 2);
    assert!(
        db.rotate_session(session.id, &hash(2), &hash(3), 3)
            .unwrap()
    );
    assert!(db.end_session(session.id, 4).unwrap());
    let tokens = [1_u8, 2, 3, 101].map(|byte| Token::from_bytes([byte; 32]).to_hex());
    let hashes = [1_u8, 2, 3, 101].map(|byte| crate::migrate::hex(&*hash(byte)));
    let log = db.audit_log().unwrap();
    assert_eq!(log.len(), 4);
    for entry in log {
        let text = format!("{entry:?}");
        assert!(!text.contains("alice"), "{text}");
        for secret in tokens.iter().chain(&hashes) {
            assert!(!text.contains(secret.as_str()), "{text}");
        }
        assert_eq!(entry.category, "security");
    }
}

#[test]
fn security_events_are_audited_with_ids_only() {
    let (_dir, db) = db();
    let user = person(&db, "alice.secret", Role::User);
    let who = actor(user.id);
    db.record_security_event(
        Some(&who),
        ACCESS_DENIED,
        "admin:settings",
        "write:insufficient_role",
        5,
    )
    .unwrap();
    db.record_security_event(None, LOGIN_REFUSED, USER_KIND, "7", 6)
        .unwrap();
    let log: Vec<AuditEntry> = db
        .audit_log()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action.contains("denied") || entry.action.contains("refused"))
        .collect();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].at, 5);
    assert_eq!(log[0].actor.as_deref(), Some(who.as_str()));
    assert_eq!(log[0].action, "access.denied");
    assert_eq!(log[0].kind, "admin:settings");
    assert_eq!(log[0].key, "write:insufficient_role");
    assert_eq!(log[0].category, "security");
    assert_eq!(log[1].at, 6);
    assert_eq!(log[1].actor, None);
    assert_eq!(log[1].action, "login.refused");
    assert_eq!(log[1].kind, "user");
    assert_eq!(log[1].key, "7");
    assert_eq!(log[1].category, "security");
    for entry in &log {
        assert!(!format!("{entry:?}").contains("alice"));
    }
}

#[test]
fn deleting_a_user_deletes_the_sessions() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let _ = login(&db, &user, 1, 0);
    let _ = db
        .lock()
        .unwrap()
        .execute("DELETE FROM users WHERE id = ?1", [user.id])
        .unwrap();
    assert_eq!(db.session_count(user.id).unwrap(), 0);
}

#[test]
fn stored_hashes_have_32_bytes() {
    let (_dir, db) = db();
    let user = person(&db, "alice", Role::User);
    let short = db.lock().unwrap().execute(
        "INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at)
         VALUES (x'00', x'00', ?1, 0, 0)",
        [user.id],
    );
    assert!(short.is_err());
}

#[test]
fn the_oldest_sessions_beyond_the_cap_end() {
    let (_dir, db) = db();
    let alice = person(&db, "alice", Role::User);
    let bob = person(&db, "bob", Role::User);
    let capped = |user: &User, token: u8, now: i64, max: usize| {
        db.create_session(
            &NewSession {
                user_id: user.id,
                token_hash: hash(token),
                csrf_hash: hash(token.wrapping_add(100)),
                replaces: None,
                max_per_user: Some(max),
            },
            &T,
            now,
        )
        .unwrap()
    };
    let first = capped(&alice, 1, 10, 2);
    let second = capped(&alice, 2, 20, 2);
    let other = capped(&bob, 3, 25, 2);
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    let ids = |user: &User| {
        let mut ids = db.session_ids(user.id).unwrap();
        ids.sort_unstable();
        ids
    };
    assert_eq!(ids(&alice), [first.id, second.id]);
    let third = capped(&alice, 4, 30, 2);
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(ids(&alice), [second.id, third.id]);
    assert_eq!(ids(&bob), [other.id]);
    assert_eq!(db.session_count(bob.id).unwrap(), 1);
    assert_eq!(
        db.find_session(&hash(1), &T, 31).unwrap(),
        SessionLookup::Unknown
    );
    assert_eq!(
        active(db.find_session(&hash(2), &T, 31).unwrap()).id,
        second.id
    );
    assert_eq!(
        active(db.find_session(&hash(4), &T, 31).unwrap()).id,
        third.id
    );
    let evicted: Vec<Row> = security(&db)
        .into_iter()
        .filter(|row| row.1 == "session.evicted")
        .collect();
    assert_eq!(
        evicted,
        [row(
            Some(&actor(alice.id)),
            "session.evicted",
            "session",
            first.id
        )]
    );
    // A cap of one keeps only the new session; the same instant orders by id.
    let fourth = capped(&alice, 5, 30, 1);
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert_eq!(
        active(db.find_session(&hash(5), &T, 31).unwrap()).id,
        fourth.id
    );
    // #342: the clock is set back. The sessions of the future are the older ones all the same, and
    // the login that has just answered keeps its session, with a cap of two and of one.
    let _future = login(&db, &alice, 8, 5000);
    let behind = capped(&alice, 9, 35, 2);
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
    assert_eq!(
        active(db.find_session(&hash(9), &T, 36).unwrap()).id,
        behind.id
    );
    assert_eq!(
        db.find_session(&hash(5), &T, 36).unwrap(),
        SessionLookup::Unknown
    );
    let only = capped(&alice, 10, 36, 1);
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert_eq!(
        active(db.find_session(&hash(10), &T, 37).unwrap()).id,
        only.id
    );
    // Without a cap nothing is evicted.
    let _ = login(&db, &alice, 6, 40);
    let _ = login(&db, &alice, 7, 40);
    assert_eq!(db.session_count(alice.id).unwrap(), 3);
}
