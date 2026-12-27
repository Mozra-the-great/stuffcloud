//! Tests of [`crate::caller`].

use rusqlite::params;
use stuffcloud_core::account::Login;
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
        lacked_factor: session.lacks_factor,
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
    Credential::Token {
        token: ActingToken {
            id: written.current.id,
            hash: hash(byte),
        },
        permissions: Scopes::none(),
        lacked_factor: false,
    }
}

fn ctx(dry_run: bool) -> WriteContext {
    WriteContext {
        now: NOW,
        actor: Some("user:1".to_owned()),
        dry_run,
    }
}

/// Writes a resource as `credential` at `now`.
fn write(db: &Database, credential: &Credential, now: i64, dry_run: bool) -> Result<(), DbError> {
    db.acting_as(credential.clone(), now)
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
fn assert_ended(db: &Database, credential: &Credential, now: i64, kind: CredentialKind) {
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
    write(&db, &of(&first), NOW, true).unwrap();
    assert_eq!(db.get("settings", "probe").unwrap(), None);
    write(&db, &of(&first), NOW, false).unwrap();
    assert!(db.end_session(first.id, NOW).unwrap());
    assert_ended(&db, &of(&first), NOW, CredentialKind::Session);
    // The other session of the account is not affected, and neither is a plain handle.
    write(&db, &of(&second), NOW, false).unwrap();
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
    assert_ended(&db, &of(&old), NOW, CredentialKind::Session);
    let rotated = Session {
        token_hash: hash(3),
        ..old.clone()
    };
    write(&db, &of(&rotated), NOW, false).unwrap();
    // The right token with the id of another session is no credential either.
    let other = session(&db, &alice, 2);
    let mixed = Session {
        id: other.id,
        ..rotated
    };
    assert_ended(&db, &of(&mixed), NOW, CredentialKind::Session);
}

#[test]
fn a_session_ends_at_its_absolute_timeout() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let credential = of(&session(&db, &alice, 1));
    let end = NOW + T.absolute_ms;
    write(&db, &credential, end - 1, false).unwrap();
    assert_ended(&db, &credential, end, CredentialKind::Session);
    assert_ended(&db, &credential, end + 1, CredentialKind::Session);
}

#[test]
fn a_token_writes_until_it_is_revoked_rotated_or_expired() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let first = token(&db, &alice, 1);
    write(&db, &first, NOW + 4_999, false).unwrap();
    assert_ended(&db, &first, NOW + 5_000, CredentialKind::Token);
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
    assert_ended(&db, &first, NOW, CredentialKind::Token);
    let second = token(&db, &alice, 2);
    write(&db, &second, NOW, false).unwrap();
    let _revoked = db.revoke_all_tokens(alice.id, &ctx(false)).unwrap();
    assert_ended(&db, &second, NOW, CredentialKind::Token);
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

fn robot_login() -> Login {
    Login::parse("robot").unwrap()
}

/// The service account `robot` with `role` and `scopes` of its token of secret 1.
fn robot(db: &Database, role: Role, scopes: &[&str]) -> (User, i64) {
    let _written =
        db.put_service_account(&robot_login(), role, &Preconditions::default(), &ctx(false));
    let robot = db.service_account(&robot_login()).unwrap().unwrap();
    let Credential::Token { token, .. } = token(db, &robot, 1) else {
        panic!("a token");
    };
    set_scopes(db, token.id, &scopes.join(" "));
    (robot, token.id)
}

fn set_scopes(db: &Database, token_id: i64, scopes: &str) {
    let changed = db
        .lock()
        .unwrap()
        .execute(
            "UPDATE api_tokens SET scopes = ?1 WHERE id = ?2",
            params![scopes, token_id],
        )
        .unwrap();
    assert_eq!(changed, 1);
}

/// The token of secret 1, let in with `permissions`.
fn admitted(token_id: i64, permissions: &[&str]) -> Credential {
    Credential::Token {
        token: ActingToken {
            id: token_id,
            hash: hash(1),
        },
        permissions: Scopes::parse(permissions.iter().copied()).unwrap(),
        lacked_factor: false,
    }
}

/// The write is refused because the token may do less, as a dry run too, and nothing changed.
fn assert_reduced(db: &Database, credential: &Credential) {
    let audit = db.audit_log().unwrap();
    for dry_run in [false, true] {
        match write(db, credential, NOW, dry_run) {
            Err(DbError::PermissionsReduced) => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(db.audit_log().unwrap(), audit);
    assert_eq!(db.get("settings", "probe").unwrap(), None);
}

/// #334: a service account sends `role: admin` for itself, is demoted while the request runs, and
/// must not get the role back.
#[test]
fn a_request_of_a_demoted_token_cannot_undo_the_demotion() {
    let (_dir, db) = db();
    let (robot, id) = robot(&db, Role::Admin, &["admin:users:write"]);
    let held = admitted(id, &["admin:users:write", "admin:users:read"]);
    let promote = |credential: &Credential, dry_run: bool| {
        db.acting_as(credential.clone(), NOW).put_service_account(
            &robot_login(),
            Role::Admin,
            &Preconditions::default(),
            &ctx(dry_run),
        )
    };
    let _unchanged = promote(&held, false).unwrap();
    let _demoted = db
        .put_service_account(
            &robot_login(),
            Role::User,
            &Preconditions::default(),
            &ctx(false),
        )
        .unwrap();
    for dry_run in [true, false] {
        assert!(matches!(
            promote(&held, dry_run),
            Err(DbError::PermissionsReduced)
        ));
    }
    assert_eq!(db.user(robot.id).unwrap().unwrap().role, Role::User);
    assert_reduced(&db, &held);
}

#[test]
fn a_token_writes_while_it_may_do_everything_the_request_was_let_in_with() {
    let (_dir, db) = db();
    let (robot, id) = robot(&db, Role::Admin, &["admin:users:write", "sites:read"]);
    let held = admitted(id, &["admin:users:write", "admin:users:read", "sites:read"]);
    write(&db, &held, NOW, true).unwrap();
    // One permission less is enough, whichever it is, and whether the write needs it or not.
    for scopes in ["admin:users:write", "admin:users:read sites:read", ""] {
        set_scopes(&db, id, scopes);
        assert_reduced(&db, &held);
    }
    // More than before is fine, and so is a request that never had what was taken.
    set_scopes(&db, id, "admin:users:write sites:write");
    write(&db, &held, NOW, true).unwrap();
    set_scopes(&db, id, "sites:read");
    write(&db, &admitted(id, &["sites:read"]), NOW, true).unwrap();
    write(&db, &admitted(id, &[]), NOW, true).unwrap();
    // A token that is gone has ended, whatever it was allowed to do.
    let _revoked = db.revoke_all_tokens(robot.id, &ctx(false)).unwrap();
    assert_ended(&db, &held, NOW, CredentialKind::Token);
}

/// #354: the handle remembers that a check refused it for a lost permission, whatever became of
/// the error; another handle, another reason or a write that goes through leave no mark.
#[test]
fn a_handle_knows_that_its_token_lost_a_permission() {
    let (_dir, db) = db();
    let (robot, id) = robot(&db, Role::Admin, &["admin:users:write"]);
    let held = admitted(id, &["admin:users:write"]);
    let attempt = |credential: &Credential| {
        let acting = db.acting_as(credential.clone(), NOW);
        assert_eq!(acting.lost(), None);
        let written = acting.set_role(robot.id, Role::Admin, None, NOW).is_ok();
        let checked = acting.check_caller().is_ok();
        assert_eq!(written, checked);
        (written, acting.lost())
    };
    assert_eq!(attempt(&held), (true, None));
    set_scopes(&db, id, "admin:users:read");
    assert_eq!(attempt(&held), (false, Some(Lost::Permissions)));
    let _revoked = db.revoke_all_tokens(robot.id, &ctx(false)).unwrap();
    assert_eq!(attempt(&held), (false, None));
    assert_eq!(db.lost(), None);
}

/// #342: the check without a write, for a request that is about to check a password.
#[test]
fn a_caller_can_be_checked_without_a_write() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let first = session(&db, &alice, 1);
    let held = of(&first);
    db.check_caller().unwrap();
    db.acting_as(held.clone(), NOW).check_caller().unwrap();
    // Rotated: the same row with another token.
    assert!(
        db.rotate_session(first.id, &hash(3), &hash(4), NOW)
            .unwrap()
    );
    assert!(matches!(
        db.acting_as(held.clone(), NOW).check_caller(),
        Err(DbError::CredentialEnded(CredentialKind::Session))
    ));
    assert_eq!(db.end_user_sessions(alice.id, None, NOW).unwrap(), 1);
    assert!(matches!(
        db.acting_as(held, NOW).check_caller(),
        Err(DbError::CredentialEnded(CredentialKind::Session))
    ));
    // The plain handle has no caller to check.
    db.check_caller().unwrap();
}

/// A session needs no list of permissions: the change of a role ends it.
#[test]
fn a_session_of_a_demoted_account_has_ended() {
    let (_dir, db) = db();
    let alice = person(&db, "alice");
    let held = of(&session(&db, &alice, 1));
    write(&db, &held, NOW, true).unwrap();
    let _change = db
        .set_role(alice.id, Role::User, Some("user:2"), NOW)
        .unwrap();
    assert_ended(&db, &held, NOW, CredentialKind::Session);
}

/// The product sources of the crate, found on the disk so that a new file is looked at too: name
/// and text up to its unit tests.
fn sources() -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut directories = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            if path.is_dir() {
                directories.push(path);
            } else if path.extension().is_some_and(|end| end == "rs")
                && !name.ends_with("_tests.rs")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                let product = text.split("\n#[cfg(test)]\n").next().unwrap().to_owned();
                found.push((name, product));
            }
        }
    }
    found
}

/// The functions of a source: their names, and their text up to the next function.
fn functions(source: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for line in source.lines() {
        let signature = line.split_once("fn ").filter(|(before, _)| {
            before.split_whitespace().all(|word| {
                ["pub", "const", "async", "unsafe", "extern"].contains(&word)
                    || word.starts_with("pub(")
                    || word.starts_with('"')
                    || word.ends_with(')')
            })
        });
        if let Some((_before, signature)) = signature {
            let name = signature.split(['(', '<']).next().unwrap();
            found.push((name.to_owned(), String::new()));
        }
        if let Some((_name, text)) = found.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    found
}

/// Every write of the crate opens its transaction in `Database::begin`. The others: the lookup
/// that settles a session (it *is* the authentication), the migrations, and two that only read.
#[test]
fn write_transactions_are_opened_in_one_place() {
    let sources = sources();
    for known in ["accounts.rs", "auth.rs", "store.rs", "tokens.rs"] {
        assert!(sources.iter().any(|(name, _)| name == known), "{known}");
    }
    let mut opened = Vec::new();
    for (name, source) in &sources {
        for (function, text) in functions(source) {
            for opener in [
                ".transaction(",
                ".transaction_with_behavior(",
                "unchecked_transaction(",
                "Transaction::new",
                "savepoint(",
                "\"BEGIN",
                "\"SAVEPOINT",
            ] {
                if text.contains(opener) {
                    opened.push(format!("{name} {function} {opener}"));
                }
            }
        }
    }
    opened.sort();
    assert_eq!(
        opened,
        [
            "auth.rs find_session_noting .transaction_with_behavior(",
            "auth.rs settle_session .transaction_with_behavior(",
            "caller.rs begin .transaction_with_behavior(",
            "migrate.rs migrate .transaction(",
            "secrets.rs get_with_secrets .transaction_with_behavior(",
        ]
    );
    // The one of the look-up of a session and the one of a resource with its secrets only read.
    for (file, immediate) in [("auth.rs", 1), ("secrets.rs", 0)] {
        let (_, source) = sources.iter().find(|(name, _)| name == file).unwrap();
        assert_eq!(
            source.matches("TransactionBehavior::Immediate").count(),
            immediate,
            "{file}"
        );
    }
}

#[test]
fn the_functions_of_a_source_are_told_apart() {
    let source = "fn a() {\n    x\n}\npub(super) fn b<T>() {}\n    unsafe fn c() {}\n\
        pub(in crate::d) const fn d() {}\nextern \"C\" fn e() {}\npub async fn f() {}\n\
        // no fn g()\nlet h = |x: fn ()| x;\npub(crate) fn i() {}\n";
    let found = functions(source);
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["a", "b", "c", "d", "e", "f", "i"]);
    assert_eq!(found[0].1, "fn a() {\n    x\n}\n");
}

/// A signature (without white space) up to its return type: the `->` after the closing parenthesis of
/// the parameters, not one of a closure among the parameters or the generics (#367). A signature that
/// returns nothing is kept whole, with its `where`.
fn without_return_type(signature: &str) -> &str {
    signature
        .match_indices("->")
        .map(|(at, _)| signature.get(..at).unwrap())
        .find(|before| {
            // Not inside brackets; the arrows before it close none.
            let brackets = before.replace("->", "");
            [('(', ')'), ('<', '>')].iter().all(|(open, close)| {
                brackets.matches(*open).count() == brackets.matches(*close).count()
            })
        })
        .unwrap_or(signature)
}

/// Whether a signature (without white space) has a parameter that is a connection: borrowed, `&mut`,
/// with a lifetime or behind a guard, but not a function that is given one.
fn takes_connection(signature: &str) -> bool {
    let parameters = without_return_type(signature);
    parameters.match_indices("Connection").any(|(at, _)| {
        let before = parameters.get(..at).unwrap();
        !before.ends_with("FnOnce(&mut") && !before.ends_with("FnOnce(&")
    })
}

#[test]
fn a_connection_is_found_in_every_form() {
    for signature in [
        "fna(conn:&Connection)->()",
        "fna(conn:&mutConnection,x:u8)",
        "fna<'c>(conn:&'cmutConnection)",
        "fna(conn:MutexGuard<'_,Connection>)",
        "fna(conn:&rusqlite::Connection)",
        "fna(run:implFnOnce(&mutConnection),conn:&mutConnection)",
        // #367: the arrow of a closure is not the one of the function.
        "fna(run:implFn()->u8,conn:&Connection)",
        "fna(run:implFn(u8)->Vec<u8>,conn:&mutConnection)->u8",
        "pub(crate)fna<T,F:Fn(&T)->Option<T>>(run:F,conn:&'_mutConnection)->Result<T,E>",
        "fna(run:implFn()->Connection)",
        "fna<C>(conn:C)whereC:Borrow<Connection>,",
    ] {
        assert!(takes_connection(signature), "{signature}");
    }
    for signature in [
        "fna(conn:&Transaction<'_>)",
        "fna(path:&Path)->Connection",
        "fna(run:implFnOnce(&mutConnection)->u8)",
        "fna(run:implFn()->u8)->Connection",
        "fna(run:implFn()->u8,then:implFnOnce(&Connection)->u8)->&'staticConnection",
        "pub(crate)fna<F:Fn()->u8>(run:F,list:[u8;2])->MutexGuard<'_,Connection>",
    ] {
        assert!(!takes_connection(signature), "{signature}");
    }
}

/// What a write looks like in the source: the calls of `rusqlite` that write and the helper that
/// writes the audit log, and SQL, which could also run through a call that reads.
const WRITES: [&str; 9] = [
    "execute(",
    "execute_batch(",
    "audit(",
    ".insert(",
    "pragma_update",
    "INSERT ",
    "REPLACE ",
    "UPDATE ",
    "DELETE ",
];

fn writes(text: &str) -> bool {
    WRITES.iter().any(|write| text.contains(write))
}

#[test]
fn a_write_is_found_in_every_form() {
    for text in [
        "conn.execute(sql, [])?;",
        "statement.execute([])?;",
        "conn.execute_batch(sql)?;",
        "audit(&conn, now)?;",
        // `Statement::insert`, `pragma_update` and `REPLACE INTO` were missing (#367).
        "let id = statement.insert([1])?;",
        "conn.pragma_update(None, \"user_version\", 1)?;",
        "conn.pragma_update_and_check(None, \"journal_mode\", \"WAL\", read)?;",
        "conn.query_row(\"REPLACE INTO t VALUES (1) RETURNING id\", [], read)?;",
        "conn.query_row(\"INSERT OR REPLACE INTO t VALUES (1) RETURNING id\", [], read)?;",
        "conn.query_row(\"UPDATE t SET a = 1 RETURNING id\", [], read)?;",
        "conn.query_row(\"DELETE FROM t RETURNING id\", [], read)?;",
    ] {
        assert!(writes(text), "{text}");
    }
    for text in [
        "conn.query_row(\"SELECT 1\", [], read)?;",
        "conn.pragma_query_value(None, \"user_version\", read)?;",
        "statement.query_map([], read)?;",
        "text.replace('a', \"b\")",
    ] {
        assert!(!writes(text), "{text}");
    }
}

/// The functions that write without `Database::begin`, and why none of them is a write of a caller.
const UNCHECKED_WRITES: [(&str, &str); 3] = [
    (
        "auth.rs settle_session",
        "the lookup of a session is the authentication itself: there is no caller yet",
    ),
    (
        "migrate.rs migrate",
        "the schema is brought up to date before anybody can ask for anything",
    ),
    (
        "tokens.rs find_token_noting",
        "the last use of a token, noted while it is authenticated",
    ),
];

/// A function that gets at the connection and writes goes through `Database::begin`, but for
/// [`UNCHECKED_WRITES`]. A helper that writes takes a `Transaction`, so the compiler keeps the plain
/// connection away from it; that no helper writes on a `Connection`, shared or `&mut` (#354), is
/// checked here too.
#[test]
fn a_function_that_locks_and_writes_begins_a_checked_transaction() {
    let mut unchecked = Vec::new();
    let mut checked = 0;
    for (name, source) in &sources() {
        for (function, text) in functions(source) {
            let compact: String = text.split_whitespace().collect();
            let locks = compact.contains(".lock()")
                || compact
                    .split_once('{')
                    .is_some_and(|(signature, _)| takes_connection(signature));
            if text.contains("self.begin(") {
                checked += 1;
            } else if locks && writes(&text) {
                unchecked.push(format!("{name} {function}"));
            }
        }
    }
    unchecked.sort();
    assert_eq!(unchecked, UNCHECKED_WRITES.map(|(function, _why)| function));
    assert!(checked >= 25, "{checked}");
}
