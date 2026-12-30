//! Tests of [`crate::required_factors`]: who lacks a factor, that it counts at once, and that nobody locks themselves out.

use stuffcloud_core::body::canonical;
use stuffcloud_core::passkey::{PasskeyId, PasskeyName};
use stuffcloud_core::recovery::{CODE_BYTES, COUNT, set_from};
use stuffcloud_core::required_factor::RequiredFor;
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, Timeouts, UserKind};
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::{Secret, code_at, step_at};

use super::*;
use crate::passkeys::second_step_on;
use crate::store::{Preconditions, PutOutcome, WriteContext, Written};
use crate::{
    ActingSession, ActingToken, Change, Confirmation, Credential, CredentialKind, Database,
    Disabling, IssuedSecret, Lost, NewPasskey, NewSession, PasskeyAddition, Rotation, Session,
    SessionLookup, TokenFields, TokenHash, TokenLookup, TokenWrite, recovery_entry, token_hash,
};

const T: Timeouts = Timeouts {
    idle_ms: 100_000_000,
    absolute_ms: 1_000_000_000,
};
const NOW: i64 = 1_763_510_400_000;

fn db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("factors.sqlite3")).unwrap();
    let _ = db.migrate().unwrap();
    (dir, db)
}

fn hash(byte: u8) -> TokenHash {
    token_hash(&Token::from_bytes([byte; 32]))
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: None,
        dry_run,
    }
}

/// What an account logs in with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Has {
    password: bool,
    app: bool,
    passkey: bool,
}

const PASSWORD_ONLY: Has = Has {
    password: true,
    app: false,
    passkey: false,
};

fn person(db: &Database, login: &str, role: Role, has: Has) -> i64 {
    let id = db
        .create_user(login, UserKind::Person, role, None, NOW)
        .unwrap()
        .id;
    if has.password {
        let _ended = db.set_password(id, "a stored hash", None, NOW).unwrap();
    }
    if has.app {
        add_app(db, id);
    }
    if has.passkey {
        add_passkey(db, id);
    }
    id
}

fn add_app(db: &Database, id: i64) {
    let secret = Secret::from_bytes(*b"12345678901234567890");
    let code = code_at(&secret, u64::try_from(step_at(NOW / 1000)).unwrap());
    let _started = db.begin_totp(id, &secret, None, NOW).unwrap();
    assert!(matches!(
        db.confirm_totp(id, &code, &[], None, None, NOW).unwrap(),
        Confirmation::Confirmed { .. }
    ));
}

fn add_passkey(db: &Database, id: i64) {
    let byte = u8::try_from(id).unwrap();
    let session = session(db, id, byte.wrapping_add(40));
    let codes: Vec<_> = set_from(&[[byte; CODE_BYTES]; COUNT])
        .iter()
        .take(1)
        .map(|code| recovery_entry(code, [byte; 16]))
        .collect();
    let new = NewPasskey {
        user_id: id,
        public_id: PasskeyId::from_bytes([byte; 16]),
        credential_id: vec![byte; 16],
        public_key: vec![byte],
        user_handle: vec![byte; 64],
        // Another app address than any login has: it asks for a second step all the same.
        rp_id: "former.example.com".to_owned(),
        name: PasskeyName::parse("Phone").unwrap(),
        sign_count: 0,
        backup_eligible: false,
        backed_up: false,
        transports: vec![],
    };
    let rotation = Rotation {
        token_hash: hash(byte.wrapping_add(80)),
        csrf_hash: hash(byte.wrapping_add(120)),
    };
    let added = db
        .add_passkey(&new, &codes, session.id, &rotation, NOW)
        .unwrap();
    assert!(matches!(added, PasskeyAddition::Added { .. }));
}

fn session(db: &Database, user_id: i64, byte: u8) -> Session {
    let new = NewSession {
        user_id,
        token_hash: hash(byte),
        csrf_hash: hash(byte.wrapping_add(100)),
        replaces: None,
        max_per_user: None,
    };
    db.create_session(&new, &T, NOW).unwrap()
}

fn found(db: &Database, byte: u8) -> Session {
    match db.find_session(&hash(byte), &T, NOW).unwrap() {
        SessionLookup::Active(session) => session,
        other => panic!("{other:?}"),
    }
}

fn acting(session: &Session) -> Credential {
    Credential::Session(ActingSession {
        id: session.id,
        token_hash: session.token_hash,
        expires_at: NOW + T.absolute_ms,
        held: session.hold,
    })
}

fn put(db: &Database, required_for: RequiredFor, dry_run: bool) -> PutOutcome {
    let body = canonical(&RequiredFactor {
        required_for,
        ..RequiredFactor::default()
    });
    db.put(
        "settings",
        RequiredFactor::GROUP,
        &body,
        &Preconditions::default(),
        &ctx(dry_run),
    )
    .unwrap()
}

fn written(outcome: PutOutcome) -> Written {
    let PutOutcome::Written(written) = outcome else {
        panic!("nothing was written");
    };
    written
}

/// Stores a body that the app would not have written.
fn store_raw(db: &Database, body: &str) {
    let conn = db.lock().unwrap();
    let _rows = conn
        .execute(
            "INSERT INTO resources (kind, key, body, etag, created_at, updated_at)
             VALUES ('settings', 'second-factor', ?1, 'x', 1, 1)
             ON CONFLICT (kind, key) DO UPDATE SET body = ?1",
            [body],
        )
        .unwrap();
}

fn lacks(db: &Database, id: i64) -> bool {
    lacks_factor(&db.lock().unwrap(), id).unwrap()
}

/// The SQL and the rule of core with the ways to log in are the same rule, for every combination. So is the rule of the
/// login ([`second_step_on`]): whoever is let go on is asked for a second step when only the password is given.
#[test]
fn the_query_is_the_rule() {
    let (_dir, db) = db();
    let mut people = Vec::new();
    for role in Role::ALL {
        for bits in 0..8_u8 {
            let has = Has {
                password: bits & 1 != 0,
                app: bits & 2 != 0,
                passkey: bits & 4 != 0,
            };
            let id = person(&db, &format!("p{}", people.len()), role, has);
            people.push((id, role, has));
        }
    }
    let robot = db
        .create_user("robot", UserKind::Service, Role::Admin, None, NOW)
        .unwrap()
        .id;
    for rule in RequiredFor::ALL {
        let demand = written(put(&db, rule, false)).factor_demand.unwrap();
        let (mut to_set_up, mut without_password) = (0, 0);
        for (id, role, has) in &people {
            let asked = rule.applies_to(*role);
            let none = !has.app && !has.passkey;
            let expected = asked && none && has.password;
            assert_eq!(lacks(&db, *id), expected, "{rule:?} {role:?} {has:?}");
            let login_asks = second_step_on(&db.lock().unwrap(), *id).unwrap();
            assert_eq!(
                lacks(&db, *id),
                asked && has.password && !login_asks,
                "the login: {rule:?} {role:?} {has:?}"
            );
            assert_eq!(
                needs_factor(&db.lock().unwrap(), *id).unwrap(),
                asked && has.password,
                "{rule:?} {role:?} {has:?}"
            );
            to_set_up += u32::from(expected);
            without_password += u32::from(asked && none && !has.password);
        }
        assert_eq!(
            demand,
            FactorDemand {
                to_set_up,
                without_password,
                locked: 0
            }
        );
        assert!(!lacks(&db, robot), "a service account is no person");
        assert!(!needs_factor(&db.lock().unwrap(), robot).unwrap());
    }
    assert!(!lacks(&db, 9999));
    assert!(!needs_factor(&db.lock().unwrap(), 9999).unwrap());
}

/// An app that nobody confirmed is no factor, and used up recovery codes take none away.
#[test]
fn what_counts_as_a_factor() {
    let (_dir, db) = db();
    let _ = written(put(&db, RequiredFor::Everybody, false));
    let id = person(&db, "alice", Role::User, PASSWORD_ONLY);
    let secret = Secret::from_bytes(*b"12345678901234567890");
    let _started = db.begin_totp(id, &secret, None, NOW).unwrap();
    assert!(lacks(&db, id), "pending");
    // `add_app` confirms without recovery codes: none are left.
    add_app(&db, id);
    assert!(!lacks(&db, id));
    assert!(matches!(
        db.disable_totp(id, &|_| true, None, None, NOW).unwrap(),
        Disabling::Disabled
    ));
    assert!(lacks(&db, id), "the last one went");
    add_passkey(&db, id);
    assert!(!lacks(&db, id));
    assert!(db.reset_second_factor(id, NOW).unwrap());
    assert!(lacks(&db, id), "reset by the operator");
}

#[test]
fn a_group_that_nobody_can_read_asks_everybody() {
    let (_dir, db) = db();
    let id = person(&db, "alice", Role::User, PASSWORD_ONLY);
    assert!(!lacks(&db, id), "never written");
    for broken in [
        "",
        "not json",
        "{}",
        "[]",
        "null",
        r#"{"required_for":null}"#,
        r#"{"required_for":0}"#,
        r#"{"required_for":"Nobody"}"#,
        r#"{"required_for":["nobody"]}"#,
    ] {
        store_raw(&db, broken);
        assert!(lacks(&db, id), "{broken}");
    }
    store_raw(&db, r#"{"required_for":"administrators"}"#);
    assert!(!lacks(&db, id));
    store_raw(&db, r#"{"required_for":"nobody"}"#);
    assert!(!lacks(&db, id));
}

/// The lookup of a session or a token says it as stored now, with one query.
#[test]
fn a_lookup_says_it_at_once() {
    let (_dir, db) = db();
    let id = person(&db, "alice", Role::User, PASSWORD_ONLY);
    let begun = session(&db, id, 1);
    assert!(!begun.hold.lacks_factor());
    let (_token, token_hash) = token(&db, id, 2);
    let of_token = || match db.find_token(&token_hash, NOW).unwrap() {
        TokenLookup::Active(token) => token.owner_lacks_factor,
        other => panic!("{other:?}"),
    };
    assert!(!found(&db, 1).hold.lacks_factor());
    assert!(!of_token());
    let _ = written(put(&db, RequiredFor::Everybody, false));
    assert!(found(&db, 1).hold.lacks_factor());
    assert!(of_token());
    assert!(
        session(&db, id, 3).hold.lacks_factor(),
        "a login after the setting"
    );
    let _ = written(put(&db, RequiredFor::Administrators, false));
    assert!(!found(&db, 1).hold.lacks_factor());
    assert!(!of_token());
    let _changed = db.set_role(id, Role::Admin, None, NOW).unwrap();
    assert!(session(&db, id, 4).hold.lacks_factor(), "the new role");
    add_app(&db, id);
    assert!(!session(&db, id, 5).hold.lacks_factor());
}

/// A token of `id`, with the hash of its secret.
fn token(db: &Database, id: i64, byte: u8) -> (ActingToken, TokenHash) {
    let made = db
        .put_token(
            id,
            "ci",
            &TokenFields {
                scopes: Scopes::parse(["sites:write"]).unwrap(),
                expires_at: None,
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
    let TokenWrite::Written(made) = made else {
        panic!("{made:?}");
    };
    let lacks = lacks_factor(&db.lock().unwrap(), id).unwrap();
    assert_eq!(made.current.owner_lacks_factor, lacks);
    let acting = ActingToken {
        id: made.current.id,
        hash: hash(byte),
    };
    (acting, hash(byte))
}

/// A write that was let in before the setting (or the reset) changes nothing after it, as a dry run too.
#[test]
fn a_write_under_way_is_refused_when_the_account_lacks_one_by_then() {
    let (_dir, db) = db();
    let id = person(&db, "alice", Role::User, PASSWORD_ONLY);
    let begun = session(&db, id, 1);
    let (token, _hash) = token(&db, id, 2);
    let by_token = |lacked_factor| Credential::Token {
        token,
        permissions: Scopes::parse(["sites:write"]).unwrap(),
        lacked_factor,
    };
    let attempt = |credential: Credential, dry_run: bool| {
        let handle = db.acting_as(credential, NOW);
        assert_eq!(handle.lost(), None);
        let result = handle.put("test", "x", "{}", &Preconditions::default(), &ctx(dry_run));
        assert_eq!(handle.check_caller().is_ok(), result.is_ok());
        (result, handle.lost())
    };
    for credential in [acting(&begun), by_token(false)] {
        assert!(attempt(credential, true).0.is_ok());
    }
    let _ = written(put(&db, RequiredFor::Everybody, false));
    for (credential, kind) in [
        (acting(&begun), CredentialKind::Session),
        (by_token(false), CredentialKind::Token),
    ] {
        for dry_run in [true, false] {
            let (result, lost) = attempt(credential.clone(), dry_run);
            assert!(
                matches!(result, Err(DbError::SecondFactorMissing(told)) if told == kind),
                "{kind:?}"
            );
            assert_eq!(lost, Some(Lost::SecondFactor));
        }
    }
    assert_eq!(db.get("test", "x").unwrap(), None);
    // One that lacked it already came in through a route that is open for that.
    for credential in [acting(&found(&db, 1)), by_token(true)] {
        let (result, lost) = attempt(credential, false);
        assert!(result.is_ok());
        assert_eq!(lost, None);
    }
}

/// Whoever turns it on without a factor of their own is refused, also as a dry run; the operator is not.
#[test]
fn nobody_locks_themselves_out() {
    let (_dir, db) = db();
    let id = person(&db, "alice", Role::Admin, PASSWORD_ONLY);
    let other = person(&db, "bob", Role::User, PASSWORD_ONLY);
    let alice = db.acting_as(acting(&session(&db, id, 1)), NOW);
    let before = db.audit_log().unwrap();
    for rule in [RequiredFor::Administrators, RequiredFor::Everybody] {
        for dry_run in [true, false] {
            assert_eq!(put(&alice, rule, dry_run), PutOutcome::OwnFactorMissing);
        }
    }
    assert_eq!(db.get("settings", "second-factor").unwrap(), None);
    assert_eq!(db.audit_log().unwrap(), before);
    // It asks nothing of them: no reason to refuse.
    assert_eq!(
        written(put(&alice, RequiredFor::Nobody, true)).factor_demand,
        Some(FactorDemand {
            to_set_up: 0,
            without_password: 0,
            locked: 0
        })
    );
    // A person whom the rule does not concern.
    let bob = db.acting_as(acting(&session(&db, other, 2)), NOW);
    let _ = written(put(&bob, RequiredFor::Administrators, true));

    add_app(&db, id);
    let alice = db.acting_as(acting(&session(&db, id, 3)), NOW);
    let dry = written(put(&alice, RequiredFor::Everybody, true));
    let demand = Some(FactorDemand {
        to_set_up: 1,
        without_password: 0,
        locked: 0,
    });
    assert_eq!((dry.change, dry.factor_demand), (Change::Created, demand));
    assert!(!lacks(&db, other), "a dry run");
    let real = written(put(&alice, RequiredFor::Everybody, false));
    assert_eq!((real.change, real.factor_demand), (Change::Created, demand));
    assert!(lacks(&db, other));

    // The operator on the host is no person who could be locked out.
    assert!(db.reset_second_factor(id, NOW).unwrap());
    let _ = written(put(&db, RequiredFor::Everybody, false));
    assert!(lacks(&db, id));
}

#[test]
fn another_resource_says_nothing_about_factors() {
    let (_dir, db) = db();
    let _id = person(&db, "alice", Role::Admin, PASSWORD_ONLY);
    let _ = written(put(&db, RequiredFor::Everybody, false));
    for (kind, key) in [("settings", "tools"), ("test", "second-factor")] {
        let outcome = db
            .put(kind, key, "{}", &Preconditions::default(), &ctx(false))
            .unwrap();
        assert_eq!(written(outcome).factor_demand, None, "{kind} {key}");
    }
}

/// These run with every request and every write, so none of their parts reads a whole table.
#[test]
fn every_part_of_the_lookups_uses_an_index() {
    let (_dir, db) = db();
    let conn = db.lock().unwrap();
    for (from, condition) in [
        ("users u", "u.id = 1"),
        (
            "sessions s JOIN users u ON u.id = s.user_id",
            "s.token_hash = x'00'",
        ),
        (
            "api_tokens t JOIN users u ON u.id = t.user_id",
            "t.token_hash = x'00'",
        ),
    ] {
        let mut statement = conn
            .prepare(&format!(
                "EXPLAIN QUERY PLAN SELECT {} FROM {from} WHERE {condition}",
                hold_column!()
            ))
            .unwrap();
        let plan: Vec<String> = statement
            .query_map([], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for table in [
            "SEARCH r ",
            "SEARCH w ",
            "SEARCH t ",
            "SEARCH k ",
            "SEARCH f ",
        ] {
            assert!(
                plan.iter().any(|step| step.starts_with(table)),
                "{table}: {plan:?}"
            );
        }
        assert!(
            !plan
                .iter()
                .any(|step| step.starts_with("SCAN ") && step != "SCAN CONSTANT ROW"),
            "{plan:?}"
        );
    }
}
