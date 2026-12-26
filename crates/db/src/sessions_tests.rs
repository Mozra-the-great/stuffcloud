//! Tests of [`crate::sessions`].

use std::collections::BTreeSet;

use stuffcloud_core::session::Role;
use stuffcloud_core::token::Token;

use super::*;
use crate::{NewSession, SessionLookup, TOUCH_INTERVAL_MS, TokenHash, User, token_hash};

const NOW: i64 = 1_000_000_000;

const T: Timeouts = Timeouts {
    idle_ms: 10 * TOUCH_INTERVAL_MS,
    absolute_ms: 100 * TOUCH_INTERVAL_MS,
};

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("sessions.sqlite3")).unwrap();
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

fn log_in(db: &Database, user: &User, byte: u8, now: i64) -> i64 {
    let new = NewSession {
        user_id: user.id,
        token_hash: hash(byte),
        csrf_hash: hash(byte.wrapping_add(100)),
        replaces: None,
        max_per_user: None,
    };
    db.create_session(&new, &T, now).unwrap().id
}

fn ctx(actor: Option<&str>) -> WriteContext {
    WriteContext {
        now: NOW + 5,
        actor: actor.map(str::to_owned),
        dry_run: false,
    }
}

/// The last `count` rows of the audit log: actor, action, kind and key.
fn audited(db: &Database, count: usize) -> Vec<(Option<String>, String, String, String)> {
    let log = db.audit_log().unwrap();
    log.iter()
        .skip(log.len().saturating_sub(count))
        .map(|entry| {
            (
                entry.actor.clone(),
                entry.action.clone(),
                entry.kind.clone(),
                entry.key.clone(),
            )
        })
        .collect()
}

#[test]
fn the_list_has_the_valid_sessions_of_the_account_the_newest_first() {
    let (_dir, db) = db();
    let (alice, bob) = (person(&db, "alice"), person(&db, "bob"));
    assert_eq!(db.sessions_of(alice.id, &T, NOW).unwrap(), []);
    let first = log_in(&db, &alice, 1, NOW);
    let _bobs = log_in(&db, &bob, 2, NOW);
    let second = log_in(&db, &alice, 3, NOW + 7);
    let list = db.sessions_of(alice.id, &T, NOW + 7).unwrap();
    let seen: Vec<_> = list
        .iter()
        .map(|one| (one.id, one.signed_in_with, one.created_at, one.last_seen_at))
        .collect();
    let password = Some(SignedInWith::Password);
    assert_eq!(
        seen,
        [
            (second, password, NOW + 7, NOW + 7),
            (first, password, NOW, NOW)
        ]
    );
    // The names are random, of a fixed form, and those of nobody else.
    let mut names = BTreeSet::new();
    for one in list.iter().chain(&db.sessions_of(bob.id, &T, NOW).unwrap()) {
        assert_eq!(one.public_id.len(), 32);
        assert!(
            one.public_id
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        );
        assert!(names.insert(one.public_id.clone()));
    }
    // One that was used is shown so, and one that is over is not shown, also before it is deleted.
    let later = NOW + T.idle_ms - 1;
    let SessionLookup::Active(_) = db.find_session(&hash(3), &T, later).unwrap() else {
        panic!("over");
    };
    let list = db.sessions_of(alice.id, &T, later + 1).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].id, list[0].last_seen_at), (second, later));
    assert_eq!(db.session_count(alice.id).unwrap(), 2);
}

#[test]
fn a_session_keeps_its_name_when_it_gets_new_tokens() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let id = log_in(&db, &alice, 1, NOW);
    let before = db.sessions_of(alice.id, &T, NOW).unwrap();
    assert!(db.rotate_session(id, &hash(5), &hash(6), NOW + 1).unwrap());
    let after = db.sessions_of(alice.id, &T, NOW + 1).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].public_id, before[0].public_id);
}

#[test]
fn only_a_session_of_the_account_ends_by_its_name() {
    let (_dir, db) = db();
    let (alice, bob) = (person(&db, "alice"), person(&db, "bob"));
    let own = log_in(&db, &alice, 1, NOW);
    let other = log_in(&db, &alice, 2, NOW);
    let theirs = log_in(&db, &bob, 3, NOW);
    let name = |user: &User, id| {
        let list = db.sessions_of(user.id, &T, NOW).unwrap();
        list.into_iter().find(|one| one.id == id).unwrap().public_id
    };
    let (own_name, other_name, their_name) =
        (name(&alice, own), name(&alice, other), name(&bob, theirs));
    let end = |name: &str| {
        db.end_session_of(alice.id, name, Some(own), Some("user:1/session"), NOW + 1)
            .unwrap()
    };
    let rows = db.audit_log().unwrap().len();
    let shouted = other_name.to_uppercase();
    let number = other.to_string();
    for wrong in [
        their_name.as_str(),
        "00000000000000000000000000000000",
        &number,
        "%",
        "",
        other_name.get(..31).unwrap(),
        &format!("{other_name} "),
    ] {
        assert_eq!(end(wrong), None, "{wrong:?}");
    }
    if shouted != other_name {
        assert_eq!(end(&shouted), None);
    }
    assert_eq!(db.audit_log().unwrap().len(), rows);
    assert_eq!(db.session_ids(alice.id).unwrap(), [own, other]);
    assert_eq!(end(&other_name), Some(other));
    assert_eq!(end(&other_name), None);
    assert_eq!(end(&own_name), Some(own));
    let row = |action: &str, id: i64| {
        let actor = Some("user:1/session".to_owned());
        (
            actor,
            action.to_owned(),
            "session".to_owned(),
            id.to_string(),
        )
    };
    assert_eq!(
        audited(&db, 2),
        [
            row("session.ended_remotely", other),
            row("session.ended", own)
        ]
    );
    assert_eq!(db.session_count(alice.id).unwrap(), 0);
    assert_eq!(db.session_ids(bob.id).unwrap(), [theirs]);
}

#[test]
fn all_sessions_of_a_person_end_and_the_account_stays() {
    let (_dir, db) = db();
    let (alice, bob) = (person(&db, "alice"), person(&db, "bob"));
    let _robot = db
        .create_user("robot", UserKind::Service, Role::User, None, 1)
        .unwrap();
    for (user, byte) in [(&alice, 1), (&bob, 2), (&bob, 3)] {
        let _id = log_in(&db, user, byte, NOW);
    }
    let out = |login: &str, own| {
        let login = Login::parse(login).unwrap();
        db.sign_out_person(&login, own, Along::default(), &ctx(Some("user:1/session")))
            .unwrap()
    };
    let done = |sessions| PersonSignOut::Done {
        user_id: bob.id,
        ended: SignedOut {
            sessions,
            tokens: vec![],
            edit_links: 0,
        },
    };
    let rows = db.audit_log().unwrap().len();
    assert_eq!(out("nobody", Some(alice.id)), PersonSignOut::NotFound);
    assert_eq!(out("robot", Some(alice.id)), PersonSignOut::ServiceAccount);
    assert_eq!(out("alice", Some(alice.id)), PersonSignOut::OwnAccount);
    assert_eq!(db.audit_log().unwrap().len(), rows);
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    assert_eq!(out("bob", Some(alice.id)), done(2));
    let row = (
        Some("user:1/session".to_owned()),
        "session.ended_all".to_owned(),
        "user".to_owned(),
        bob.id.to_string(),
    );
    assert_eq!(audited(&db, 1), [row]);
    assert_eq!(db.session_count(bob.id).unwrap(), 0);
    assert_eq!(db.session_count(alice.id).unwrap(), 1);
    // Nothing is left to end; the person logs in again, and the operator may end anybody's.
    assert_eq!(out("bob", None), done(0));
    let _again = log_in(&db, &bob, 4, NOW + 6);
    assert_eq!(out("bob", None), done(1));
}

#[test]
fn a_way_of_a_newer_release_is_an_error_and_none_is_none() {
    assert_eq!(way_from(None).unwrap(), None);
    for way in SignedInWith::ALL {
        assert_eq!(way_from(Some(way.as_str().to_owned())).unwrap(), Some(way));
    }
    assert!(matches!(
        way_from(Some("magic".to_owned())),
        Err(DbError::Corrupt("unknown way of a login"))
    ));
}
